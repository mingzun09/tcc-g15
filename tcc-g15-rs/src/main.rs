#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM,
};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Shell::{
    IsUserAnAdmin, SetCurrentProcessExplicitAppUserModelID, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetWindowTextW, GetWindowThreadProcessId, SW_RESTORE, SW_SHOW, SW_SHOWNORMAL,
    SetForegroundWindow, ShowWindow,
};
use windows::core::{BOOL, PCWSTR};

use tcc_g15_rs::app::App;
use tcc_g15_rs::autostart;
use tcc_g15_rs::config::Config;
use tcc_g15_rs::i18n::{I18n, Language};
use tcc_g15_rs::system;

struct SingleInstanceGuard(HANDLE);

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
}

fn acquire_single_instance(demo: bool) -> Option<SingleInstanceGuard> {
    let name = wide(if demo {
        "Local\\TCC_G15_RS_Preview_SingleInstance"
    } else {
        "Local\\TCC_G15_RS_SingleInstance"
    });
    unsafe {
        let Ok(handle) = CreateMutexW(None, false, PCWSTR(name.as_ptr())) else {
            return Some(SingleInstanceGuard(HANDLE::default()));
        };
        if GetLastError() == ERROR_ALREADY_EXISTS {
            let _ = CloseHandle(handle);
            focus_existing_window();
            return None;
        }
        Some(SingleInstanceGuard(handle))
    }
}

unsafe extern "system" fn enum_existing_window(hwnd: HWND, current_pid: LPARAM) -> BOOL {
    let mut pid = 0u32;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == 0 || pid == current_pid.0 as u32 {
        return BOOL(1);
    }
    let mut buffer = [0u16; 256];
    let len = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    if len <= 0 {
        return BOOL(1);
    }
    let title = String::from_utf16_lossy(&buffer[..len as usize]);
    if title.starts_with("Dell G15 Thermal Control") || title.starts_with("Dell G15 散热控制") {
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetForegroundWindow(hwnd);
        }
        return BOOL(0);
    }
    BOOL(1)
}

fn focus_existing_window() {
    let pid = std::process::id();
    unsafe {
        let _ = EnumWindows(Some(enum_existing_window), LPARAM(pid as isize));
    }
}

fn main() -> eframe::Result<()> {
    let demo = std::env::var_os("TCC_G15_DEMO").is_some();
    if !is_admin() && !demo {
        relaunch_elevated();
        return Ok(());
    }

    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|arg| arg == "--enable-autostart") {
        if let Ok(exe) = std::env::current_exe() {
            let _ = autostart::enable(&exe);
        }
        return Ok(());
    }
    if args.iter().any(|arg| arg == "--disable-autostart") {
        let _ = autostart::disable();
        return Ok(());
    }
    let start_minimized = args.iter().any(|arg| arg == "--minimized");

    let Some(_instance_guard) = acquire_single_instance(demo) else {
        return Ok(());
    };

    // Match the installer and Toast shortcuts before creating any native window.
    let app_id = wide(if demo {
        "TCC.G15.Rust.Preview"
    } else {
        tcc_g15_rs::toast::AUMID
    });
    if let Err(error) = unsafe { SetCurrentProcessExplicitAppUserModelID(PCWSTR(app_id.as_ptr())) }
    {
        eprintln!("Could not set the taskbar AppUserModelID: {error}");
    }

    let mut config = Config::load();
    if let Some(language) = language_from_args() {
        config.language = language;
    }
    let i18n = I18n::new(config.language);
    let title = i18n.tr("Dell G15 Thermal Control", "Dell G15 散热控制");
    let text_scale = system::text_scale();

    // eframe/winit own the native icon handles for the lifetime of the window.
    // Keep the decoded pixels in the viewport rather than managing HICON manually.
    let icon = Arc::new(
        eframe::icon_data::from_png_bytes(include_bytes!("../icons/gaugeIcon.png"))
            .expect("the embedded G15 application icon must be a valid PNG"),
    );
    let viewport = eframe::egui::ViewportBuilder::default()
        .with_inner_size([690.0 * text_scale, 515.0 * text_scale])
        .with_min_inner_size([620.0 * text_scale, 465.0 * text_scale])
        .with_visible(!start_minimized)
        .with_title(title)
        .with_icon(icon);

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| Ok(Box::new(App::new(cc, config, start_minimized)))),
    )
}

fn is_admin() -> bool {
    unsafe { IsUserAnAdmin().as_bool() }
}

fn relaunch_elevated() {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let args = std::env::args()
        .skip(1)
        .map(|arg| quote_arg(&arg))
        .collect::<Vec<_>>()
        .join(" ");
    let verb = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let params = wide(&args);
    unsafe {
        ShellExecuteW(
            None,
            PCWSTR(verb.as_ptr()),
            PCWSTR(file.as_ptr()),
            PCWSTR(params.as_ptr()),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}

fn quote_arg(arg: &str) -> String {
    if !arg.is_empty() && !arg.chars().any(|c| matches!(c, ' ' | '\t' | '\n' | '\x0b' | '"')) {
        return arg.to_string();
    }
    let mut quoted = String::with_capacity(arg.len() + 2);
    quoted.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        match ch {
            '\\' => backslashes += 1,
            '"' => {
                for _ in 0..backslashes * 2 + 1 {
                    quoted.push('\\');
                }
                quoted.push('"');
                backslashes = 0;
            }
            _ => {
                for _ in 0..backslashes {
                    quoted.push('\\');
                }
                backslashes = 0;
                quoted.push(ch);
            }
        }
    }
    for _ in 0..backslashes * 2 {
        quoted.push('\\');
    }
    quoted.push('"');
    quoted
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn language_from_args() -> Option<Language> {
    let args: Vec<String> = std::env::args().collect();
    for (index, arg) in args.iter().enumerate() {
        let value = if arg == "--lang" {
            args.get(index + 1).map(String::as_str)
        } else {
            arg.strip_prefix("--lang=")
        };
        let Some(value) = value else {
            continue;
        };
        if value.to_ascii_lowercase().starts_with("zh") {
            return Some(Language::Chinese);
        }
        if value.to_ascii_lowercase().starts_with("en") {
            return Some(Language::English);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::quote_arg;

    #[test]
    fn quotes_windows_arguments_safely() {
        assert_eq!(quote_arg("--minimized"), "--minimized");
        assert_eq!(quote_arg("C:\\Program Files\\"), "\"C:\\Program Files\\\\\"");
        assert_eq!(quote_arg("a\"b"), "\"a\\\"b\"");
        assert_eq!(quote_arg(""), "\"\"");
    }
}
