//! Dell G-key / F9 global hotkey.
//!
//! The original tcc-g15 registers virtual key `0x80` with `RegisterHotKey`.
//! That is the code Dell's G-key (F9) emits; a normal `VK_F9` registration
//! would steal F9 from every other application.

use std::sync::mpsc::{Receiver, channel};
use std::thread::{self, JoinHandle};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, RegisterHotKey, UnregisterHotKey,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};

const HOTKEY_ID: i32 = 1;
const DELL_G_KEY: u32 = 0x80;
const HRESULT_HOTKEY_ALREADY_REGISTERED: i32 = 0x8007_0581_u32 as i32;

pub struct GKeyListener {
    pub events: Receiver<()>,
    thread_id: u32,
    handle: Option<JoinHandle<()>>,
}

impl GKeyListener {
    pub fn start() -> Result<Self, String> {
        let (event_tx, event_rx) = channel();
        let (ready_tx, ready_rx) = channel();

        let handle = thread::spawn(move || {
            let registered =
                unsafe { RegisterHotKey(None, HOTKEY_ID, HOT_KEY_MODIFIERS(0), DELL_G_KEY) };
            if let Err(err) = registered {
                let message = if err.code().0 == HRESULT_HOTKEY_ALREADY_REGISTERED {
                    "F9/G 键已被其他程序占用（如旧版 tcc-g15 或 AWCC）".to_string()
                } else {
                    format!("注册 F9/G 键热键失败: {err}. 请尝试以管理员身份运行。")
                };
                let _ = ready_tx.send(Err(message));
                return;
            }

            let thread_id = unsafe { GetCurrentThreadId() };
            let _ = ready_tx.send(Ok(thread_id));

            let mut message = MSG::default();
            loop {
                let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
                // GetMessageW returns >0 on message, 0 on WM_QUIT, and -1 on error.
                if result.0 <= 0 {
                    break;
                }
                if message.message == WM_HOTKEY && message.wParam.0 == HOTKEY_ID as usize {
                    if event_tx.send(()).is_err() {
                        break;
                    }
                }
            }

            unsafe {
                let _ = UnregisterHotKey(None, HOTKEY_ID);
            }
        });

        match ready_rx.recv() {
            Ok(Ok(thread_id)) => Ok(Self {
                events: event_rx,
                thread_id,
                handle: Some(handle),
            }),
            Ok(Err(err)) => {
                let _ = handle.join();
                Err(err)
            }
            Err(_) => {
                let _ = handle.join();
                Err("F9/G 键热键线程启动失败".to_string())
            }
        }
    }
}

impl Drop for GKeyListener {
    fn drop(&mut self) {
        if self.thread_id != 0 {
            unsafe {
                let _ = PostThreadMessageW(self.thread_id, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::GKeyListener;

    #[test]
    fn dell_g_key_can_be_registered_or_reports_conflict_cleanly() {
        match GKeyListener::start() {
            Ok(listener) => drop(listener),
            Err(err) => assert!(
                err.contains("占用"),
                "unexpected RegisterHotKey failure: {err}"
            ),
        }
    }
}
