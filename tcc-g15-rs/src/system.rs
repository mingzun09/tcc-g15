//! Windows accessibility text scaling.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

/// Windows Settings → Accessibility → Text size (100–225%).
/// Returns 1.0 when the value is missing (the Windows default).
pub fn text_scale() -> f32 {
    if let Ok(value) = std::env::var("TCC_G15_TEXT_SCALE") {
        if let Ok(scale) = value.parse::<f32>() {
            return scale.clamp(0.8, 2.5);
        }
    }
    let mut value: u32 = 100;
    let mut size = std::mem::size_of::<u32>() as u32;
    let subkey = windows::core::w!("Software\\Microsoft\\Accessibility");
    let name = windows::core::w!("TextScaleFactor");
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            subkey,
            name,
            RRF_RT_REG_DWORD,
            None,
            Some(&mut value as *mut u32 as *mut std::ffi::c_void),
            Some(&mut size),
        )
    };
    if status == ERROR_SUCCESS {
        (value as f32 / 100.0).clamp(1.0, 2.25)
    } else {
        1.0
    }
}
