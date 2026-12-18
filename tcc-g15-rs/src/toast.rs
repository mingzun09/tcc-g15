//! Windows toast notifications.
//!
//! Unpackaged desktop apps need an AppUserModelID that Windows can resolve.
//! We register it under HKCU and use the same id on the Start Menu shortcuts
//! created by the installer. If toast activation still fails (for example on
//! older Windows builds) the caller gets an error instead of a crash.

use std::mem::ManuallyDrop;
use std::path::PathBuf;

use windows::Data::Xml::Dom::XmlDocument;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0, PropVariantClear,
};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoUninitialize, IPersistFile,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, REG_DWORD, REG_SZ, RegCloseKey, RegCreateKeyW, RegSetValueExW,
};
use windows::Win32::System::Variant::VT_BSTR;
use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
use windows::core::{BSTR, HSTRING, Interface, PCWSTR};

pub const AUMID: &str = "TCC.G15.Rust";
const DISPLAY_NAME: &str = "TCC G15 Rust";

/// Register the AUMID used by `ToastNotificationManager`.
pub fn init() {
    let subkey = HSTRING::from(format!("Software\\Classes\\AppUserModelId\\{AUMID}"));
    let mut key = HKEY::default();
    let status = unsafe { RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(subkey.as_ptr()), &mut key) };
    if status != ERROR_SUCCESS {
        return;
    }
    let _ = set_string(key, "DisplayName", DISPLAY_NAME);
    if let Ok(exe) = std::env::current_exe() {
        let _ = set_string(key, "IconUri", &exe.to_string_lossy());
    }
    let _ = set_dword(key, "ShowInSettings", 1);
    unsafe {
        let _ = RegCloseKey(key);
    }
    ensure_shortcut();
}

fn ensure_shortcut() {
    let Some(appdata) = std::env::var_os("APPDATA") else {
        return;
    };
    let shortcut =
        PathBuf::from(appdata).join("Microsoft\\Windows\\Start Menu\\Programs\\TCC G15 Rust.lnk");
    let Some(parent) = shortcut.parent() else {
        return;
    };
    if std::fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let exe_wide: Vec<u16> = exe
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let shortcut_wide: Vec<u16> = shortcut
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let description = windows::core::HSTRING::from("TCC G15 Rust");
    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    unsafe {
        let _com = ComGuard(CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok());
        let Ok(link): Result<IShellLinkW, _> =
            CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
        else {
            return;
        };
        let _ = link.SetPath(PCWSTR(exe_wide.as_ptr()));
        let _ = link.SetDescription(PCWSTR(description.as_ptr()));
        let _ = link.SetIconLocation(PCWSTR(exe_wide.as_ptr()), 0);
        let Ok(store) = link.cast::<IPropertyStore>() else {
            return;
        };
        let mut inner = PROPVARIANT_0_0::default();
        inner.vt = VT_BSTR;
        inner.Anonymous = PROPVARIANT_0_0_0 {
            bstrVal: ManuallyDrop::new(BSTR::from(AUMID)),
        };
        let mut value = PROPVARIANT {
            Anonymous: PROPVARIANT_0 {
                Anonymous: ManuallyDrop::new(inner),
            },
        };
        let _ = store.SetValue(&PKEY_AppUserModel_ID, &value);
        let _ = PropVariantClear(&mut value);
        let _ = store.Commit();
        let Ok(persist) = link.cast::<IPersistFile>() else {
            return;
        };
        let _ = persist.Save(PCWSTR(shortcut_wide.as_ptr()), true);
    }
}

fn set_string(key: HKEY, name: &str, value: &str) {
    let name = HSTRING::from(name);
    let utf16: Vec<u16> = value.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes: Vec<u8> = utf16.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    unsafe {
        let _ = RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_SZ, Some(&bytes));
    }
}

fn set_dword(key: HKEY, name: &str, value: u32) {
    let name = HSTRING::from(name);
    let bytes = value.to_le_bytes();
    unsafe {
        let _ = RegSetValueExW(key, PCWSTR(name.as_ptr()), None, REG_DWORD, Some(&bytes));
    }
}

/// Show a Windows toast. Returns a readable error if the toast backend rejects
/// the notification, so the caller can keep working without notifications.
pub fn show(title: &str, body: &str) -> Result<(), String> {
    let xml = format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual></toast>",
        escape(title),
        escape(body)
    );
    let document = XmlDocument::new().map_err(|error| error.to_string())?;
    document
        .LoadXml(&HSTRING::from(xml))
        .map_err(|error| error.to_string())?;
    let notification =
        ToastNotification::CreateToastNotification(&document).map_err(|error| error.to_string())?;
    let notifier = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))
        .map_err(|error| error.to_string())?;
    notifier
        .Show(&notification)
        .map_err(|error| error.to_string())
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

#[cfg(test)]
mod tests {
    use super::escape;

    #[test]
    fn escapes_xml() {
        assert_eq!(escape("G & <mode>"), "G &amp; &lt;mode&gt;");
    }
}
