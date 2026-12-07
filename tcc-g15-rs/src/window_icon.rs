//! Own the main window's icons and address its HWND directly, independent of focus.
use std::sync::Arc;

use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, HICON, ICON_BIG, ICON_SMALL, IsWindow, LR_DEFAULTCOLOR,
    SM_CXICON, SM_CXSMICON, SendMessageW, WM_GETICON, WM_SETICON,
};

const ICO: &[u8] = include_bytes!("../icons/gaugeIcon.ico");

/// Keep this in `App` until shutdown. It owns both HICONs and retains the actual
/// winit window, so its HWND cannot be destroyed/reused while these icons are attached.
/// The window trait object also keeps this owner on the UI thread (!Send / !Sync).
pub struct WindowIcon {
    hwnd: HWND,
    small: OwnedIcon,
    big: OwnedIcon,
    dpi: u32,
    // Drop the native window only after our icons have been detached and destroyed.
    _window: Arc<dyn HasWindowHandle>,
}

impl WindowIcon {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Result<Self, String> {
        let window: Arc<dyn HasWindowHandle> = cc
            .winit_window()
            .ok_or("The main native window is not available")?
            .clone();
        let raw = window
            .window_handle()
            .map_err(|error| error.to_string())?
            .as_raw();
        let RawWindowHandle::Win32(raw) = raw else {
            return Err("The main window does not have a Win32 HWND".into());
        };
        let hwnd = HWND(raw.hwnd.get() as *mut std::ffi::c_void);
        // SAFETY: the retained winit window owns this HWND on the current UI thread.
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        if dpi == 0 {
            return Err("The main window has no valid DPI/ HWND".into());
        }
        let (small, big) = icons_for_dpi(dpi)?;
        let mut icons = Self {
            hwnd,
            small,
            big,
            dpi,
            _window: window,
        };
        icons.ensure_applied()?;
        Ok(icons)
    }

    /// Call from App's update/logic, including hidden-window repaints. Usually this
    /// only reads WM_GETICON; it repairs both slots if eframe's focus-based setter
    /// or another viewport update overwrote them, and recreates icons on DPI changes.
    pub fn ensure_applied(&mut self) -> Result<(), String> {
        // SAFETY: _window retains the root window; this owner stays on its UI thread.
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 {
            return Err("The main window is no longer available".into());
        }
        if dpi != self.dpi {
            // Allocate both first. If either fails, keep the existing valid pair.
            let (small, big) = icons_for_dpi(dpi)?;
            set_icon(self.hwnd, ICON_BIG, big.0);
            set_icon(self.hwnd, ICON_SMALL, small.0);
            self.small = small;
            self.big = big;
            self.dpi = dpi;
        }
        if current_icon(self.hwnd, ICON_BIG) != self.big.0.0 as isize {
            set_icon(self.hwnd, ICON_BIG, self.big.0);
        }
        if current_icon(self.hwnd, ICON_SMALL) != self.small.0.0 as isize {
            set_icon(self.hwnd, ICON_SMALL, self.small.0);
        }
        Ok(())
    }
}

impl Drop for WindowIcon {
    fn drop(&mut self) {
        // Never leave our handles attached when OwnedIcon destroys them. Do not
        // clear or destroy foreign handles installed by winit/eframe after ours.
        // SAFETY: _window is retained until after this drop and all icon drops.
        if unsafe { IsWindow(Some(self.hwnd)).as_bool() } {
            for (slot, icon) in [(ICON_BIG, self.big.0), (ICON_SMALL, self.small.0)] {
                if current_icon(self.hwnd, slot) == icon.0 as isize {
                    set_icon(self.hwnd, slot, HICON::default());
                }
            }
        }
    }
}

struct OwnedIcon(HICON);

impl Drop for OwnedIcon {
    fn drop(&mut self) {
        // SAFETY: CreateIconFromResourceEx returned this non-shared handle, and
        // WindowIcon detaches it before dropping/replacing the corresponding owner.
        unsafe {
            let _ = DestroyIcon(self.0);
        }
    }
}

fn current_icon(hwnd: HWND, slot: u32) -> isize {
    // SAFETY: caller owns a live window on this thread; WM_GETICON reads a handle.
    unsafe { SendMessageW(hwnd, WM_GETICON, Some(WPARAM(slot as usize)), None).0 }
}

fn set_icon(hwnd: HWND, slot: u32, icon: HICON) {
    // SAFETY: caller retains both HWND and HICON; WM_SETICON borrows the icon and
    // does not transfer ownership. Its return value may belong to eframe/winit.
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETICON,
            Some(WPARAM(slot as usize)),
            Some(LPARAM(icon.0 as isize)),
        );
    }
}

fn icons_for_dpi(dpi: u32) -> Result<(OwnedIcon, OwnedIcon), String> {
    // SAFETY: these functions only query the requested DPI's system icon metrics.
    let small = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, dpi) }.max(1);
    let big = unsafe { GetSystemMetricsForDpi(SM_CXICON, dpi) }.max(1);
    Ok((create_icon(small)?, create_icon(big)?))
}

fn create_icon(size: i32) -> Result<OwnedIcon, String> {
    let frame = ico_frame(size as u32)?;
    // SAFETY: frame is a bounds-checked entry from our embedded ICO. Windows copies
    // the image data, creating an independently owned icon (LR_SHARED is not set).
    unsafe { CreateIconFromResourceEx(frame, true, 0x0003_0000, size, size, LR_DEFAULTCOLOR) }
        .map(OwnedIcon)
        .map_err(|error| format!("Could not create the {size}px G15 window icon: {error}"))
}

fn ico_frame(size: u32) -> Result<&'static [u8], String> {
    if ICO.len() < 6 || ICO[..4] != [0, 0, 1, 0] {
        return Err("The embedded G15 ICO header is invalid".into());
    }
    let count = u16::from_le_bytes([ICO[4], ICO[5]]) as usize;
    let directory = ICO
        .get(6..6 + count * 16)
        .ok_or("The G15 ICO directory is incomplete")?;
    let entry = directory
        .chunks_exact(16)
        .min_by_key(|entry| {
            let width = if entry[0] == 0 {
                256
            } else {
                u32::from(entry[0])
            };
            // Prefer exact native sizes, then downscale the nearest larger frame.
            if width >= size {
                width - size
            } else {
                u32::MAX - width
            }
        })
        .ok_or("The G15 ICO contains no image frames")?;
    let length = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
    let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
    let end = offset
        .checked_add(length)
        .ok_or("The G15 ICO image range overflows")?;
    ICO.get(offset..end)
        .ok_or_else(|| "The G15 ICO image data is incomplete".into())
}
