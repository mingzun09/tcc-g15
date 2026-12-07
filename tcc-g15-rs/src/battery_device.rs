//! Read-only Windows battery-class queries. No battery/EC settings are written.
//!
//! BATTERY_INFORMATION.CycleCount uses zero when the miniport does not support
//! cycle counts. Zero alone therefore cannot confirm a genuine zero count.

#[derive(Debug)]
pub(super) struct DeviceCycles {
    pub instance_id: String,
    pub cycle_count: Option<u32>,
}

pub(super) fn reported_cycle_count(raw: u32) -> Option<u32> {
    match raw {
        0 | 0xFFFF | u32::MAX => None,
        value => Some(value),
    }
}

#[cfg(windows)]
mod native {
    use super::DeviceCycles;
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::ptr::{null, null_mut};

    type Handle = *mut c_void;
    const INVALID_HANDLE: Handle = -1isize as Handle;
    const BATTERY_GUID: Guid = Guid {
        data1: 0x72631e54,
        data2: 0x78a4,
        data3: 0x11d0,
        data4: [0xbc, 0xf7, 0x00, 0xaa, 0x00, 0xb7, 0xb3, 0x2a],
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Guid {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }

    #[repr(C)]
    struct InterfaceData {
        size: u32,
        class_guid: Guid,
        flags: u32,
        reserved: usize,
    }

    #[repr(C)]
    struct DeviceData {
        size: u32,
        class_guid: Guid,
        dev_inst: u32,
        reserved: usize,
    }

    #[link(name = "setupapi")]
    unsafe extern "system" {
        fn SetupDiGetClassDevsW(
            guid: *const Guid,
            enumerator: *const u16,
            window: Handle,
            flags: u32,
        ) -> Handle;
        fn SetupDiEnumDeviceInterfaces(
            set: Handle,
            device: *const DeviceData,
            guid: *const Guid,
            index: u32,
            interface: *mut InterfaceData,
        ) -> i32;
        fn SetupDiGetDeviceInterfaceDetailW(
            set: Handle,
            interface: *const InterfaceData,
            detail: *mut c_void,
            size: u32,
            needed: *mut u32,
            device: *mut DeviceData,
        ) -> i32;
        fn SetupDiGetDeviceInstanceIdW(
            set: Handle,
            device: *const DeviceData,
            buffer: *mut u16,
            size: u32,
            needed: *mut u32,
        ) -> i32;
        fn SetupDiDestroyDeviceInfoList(set: Handle) -> i32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateFileW(
            path: *const u16,
            access: u32,
            share: u32,
            security: *const c_void,
            disposition: u32,
            flags: u32,
            template: Handle,
        ) -> Handle;
        fn DeviceIoControl(
            handle: Handle,
            code: u32,
            input: *const c_void,
            input_len: u32,
            output: *mut c_void,
            output_len: u32,
            returned: *mut u32,
            overlapped: *mut c_void,
        ) -> i32;
        fn CloseHandle(handle: Handle) -> i32;
    }

    struct DeviceSet(Handle);
    impl Drop for DeviceSet {
        fn drop(&mut self) {
            // SAFETY: this wrapper owns a valid SetupAPI device information set.
            unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }

    struct BatteryHandle(Handle);
    impl Drop for BatteryHandle {
        fn drop(&mut self) {
            // SAFETY: this wrapper owns the handle returned by CreateFileW.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn read_cycles(handle: Handle) -> Option<u32> {
        let timeout = 0u32;
        let mut tag = 0u32;
        let mut returned = 0u32;
        // SAFETY: buffers have the exact documented sizes; these two IOCTLs
        // only query a battery tag and BatteryInformation, respectively.
        unsafe {
            if DeviceIoControl(
                handle,
                0x0029_4040,
                (&timeout as *const u32).cast(),
                4,
                (&mut tag as *mut u32).cast(),
                4,
                &mut returned,
                null_mut(),
            ) == 0
                || returned != 4
                || tag == 0
            {
                return None;
            }
            // BATTERY_QUERY_INFORMATION: tag, BatteryInformation (= 0), at-rate.
            let query = [tag, 0u32, 0u32];
            // BATTERY_INFORMATION is 36 bytes; CycleCount is the final ULONG.
            let mut information = [0u32; 9];
            if DeviceIoControl(
                handle,
                0x0029_4044,
                query.as_ptr().cast(),
                12,
                information.as_mut_ptr().cast(),
                36,
                &mut returned,
                null_mut(),
            ) == 0
                || returned != 36
            {
                return None;
            }
            Some(information[8])
        }
    }

    pub(super) fn query() -> Vec<DeviceCycles> {
        let mut result = Vec::new();
        // SAFETY: the GUID is valid, all pointers reference live buffers, and
        // the returned handles are closed by their owning wrappers.
        unsafe {
            let set = SetupDiGetClassDevsW(&BATTERY_GUID, null(), null_mut(), 0x12);
            if set == INVALID_HANDLE || set.is_null() {
                return result;
            }
            let set = DeviceSet(set);
            for index in 0..256 {
                let mut interface = InterfaceData {
                    size: size_of::<InterfaceData>() as u32,
                    class_guid: BATTERY_GUID,
                    flags: 0,
                    reserved: 0,
                };
                if SetupDiEnumDeviceInterfaces(set.0, null(), &BATTERY_GUID, index, &mut interface)
                    == 0
                {
                    break;
                }
                let mut device = DeviceData {
                    size: size_of::<DeviceData>() as u32,
                    class_guid: BATTERY_GUID,
                    dev_inst: 0,
                    reserved: 0,
                };
                let mut needed = 0u32;
                SetupDiGetDeviceInterfaceDetailW(
                    set.0,
                    &interface,
                    null_mut(),
                    0,
                    &mut needed,
                    &mut device,
                );
                if !(6..=65536).contains(&needed) {
                    continue;
                }
                // u64 backing storage guarantees the DWORD header is aligned.
                let mut detail = vec![0u64; (needed as usize).div_ceil(8)];
                let header = detail.as_mut_ptr().cast::<u32>();
                *header = if size_of::<usize>() == 8 { 8 } else { 6 };
                if SetupDiGetDeviceInterfaceDetailW(
                    set.0,
                    &interface,
                    header.cast(),
                    needed,
                    &mut needed,
                    &mut device,
                ) == 0
                {
                    continue;
                }
                let path = header.add(1).cast::<u16>();
                let path_len = (detail.len() * 8 - 4) / 2;
                if !std::slice::from_raw_parts(path, path_len).contains(&0) {
                    continue;
                }
                let mut instance = [0u16; 512];
                if SetupDiGetDeviceInstanceIdW(
                    set.0,
                    &device,
                    instance.as_mut_ptr(),
                    instance.len() as u32,
                    &mut needed,
                ) == 0
                {
                    continue;
                }
                let len = instance
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(instance.len());
                let instance_id = String::from_utf16_lossy(&instance[..len]);
                // GENERIC_READ, shared read/write, OPEN_EXISTING. Never request
                // write access and never use IOCTL_BATTERY_SET_INFORMATION.
                let handle = CreateFileW(path, 0x8000_0000, 3, null(), 3, 0, null_mut());
                if handle == INVALID_HANDLE || handle.is_null() {
                    continue;
                }
                let handle = BatteryHandle(handle);
                result.push(DeviceCycles {
                    instance_id,
                    cycle_count: read_cycles(handle.0),
                });
            }
        }
        result
    }
}

pub(super) fn query() -> Vec<DeviceCycles> {
    #[cfg(windows)]
    {
        native::query()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_zero_is_unsupported_and_sentinels_are_not_counts() {
        for value in [0, 0xFFFF, u32::MAX] {
            assert_eq!(reported_cycle_count(value), None);
        }
        assert_eq!(reported_cycle_count(42), Some(42));
    }

    #[test]
    #[ignore = "read-only hardware probe; requires a Windows battery device"]
    fn inspect_native_cycle_reports() {
        println!("{:#?}", query());
    }
}
