#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use windows::Win32::UI::Shell::{
    IsUserAnAdmin, SetCurrentProcessExplicitAppUserModelID, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::PCWSTR;

use tcc_g15_rs::app::App;
use tcc_g15_rs::autostart;
use tcc_g15_rs::config::Config;
use tcc_g15_rs::i18n::{I18n, Language};
use tcc_g15_rs::system;

fn main() -> eframe::Result<()> {
    if !is_admin() && std::env::var_os("TCC_G15_DEMO").is_none() {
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

    // Match the installer and Toast shortcuts before creating any native window.
    let app_id = wide(if std::env::var_os("TCC_G15_DEMO").is_some() {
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
        .with_inner_size([620.0 * text_scale, 385.0 * text_scale])
        .with_min_inner_size([600.0 * text_scale, 370.0 * text_scale])
        .with_visible(true)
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
    if arg.contains(' ') || arg.contains('\t') {
        format!("\"{arg}\"")
    } else {
        arg.to_string()
    }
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
