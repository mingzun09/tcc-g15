//! Windows Task Scheduler based autostart.
//!
//! A Run-key entry would start the app without administrator rights and cause
//! a UAC prompt at every logon.  The original tcc-g15 used a Task Scheduler
//! task with `HighestAvailable`, which is what we do here as well.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use windows::Win32::Globalization::{CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};

use crate::config::Config;

const TASK_NAME: &str = "TCC_G15_RS";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn schtasks() -> Command {
    let mut command = Command::new("schtasks.exe");
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

pub fn is_enabled() -> bool {
    schtasks()
        .args(["/Query", "/TN", TASK_NAME])
        .status()
        .map(|status| status.success())
        .unwrap_or(false)
}

pub fn enable(exe: &Path) -> Result<(), String> {
    let exe = xml_escape(&format!("\"{}\"", exe.display()));
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>TCC G15 Rust autostart</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <StartBoundary>2020-01-01T00:00:00</StartBoundary>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <RunOnlyIfNetworkAvailable>false</RunOnlyIfNetworkAvailable>
    <IdleSettings>
      <StopOnIdleEnd>true</StopOnIdleEnd>
      <RestartOnIdle>false</RestartOnIdle>
    </IdleSettings>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <RunOnlyIfIdle>false</RunOnlyIfIdle>
    <WakeToRun>false</WakeToRun>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>7</Priority>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{exe}</Command>
      <Arguments>--minimized</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    );

    let task_dir: PathBuf = Config::dir().unwrap_or_else(std::env::temp_dir);
    let _ = std::fs::create_dir_all(&task_dir);
    let path = task_dir.join(format!("tcc-g15-rs-task-{}.xml", std::process::id()));
    let mut data = vec![0xFF, 0xFE]; // UTF-16 LE BOM, required by schtasks.
    for unit in xml.encode_utf16() {
        data.extend_from_slice(&unit.to_le_bytes());
    }
    std::fs::write(&path, data).map_err(|err| format!("写入任务文件失败: {err}"))?;

    let output = schtasks()
        .args([
            "/Create",
            "/XML",
            &path.to_string_lossy(),
            "/TN",
            TASK_NAME,
            "/F",
        ])
        .output();
    let _ = std::fs::remove_file(&path);
    let output = output.map_err(|err| format!("运行 schtasks 失败: {err}"))?;

    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "创建开机自启动任务失败: {}{}",
            decode_console_output(&output.stdout),
            decode_console_output(&output.stderr)
        ))
    }
}

pub fn disable() -> Result<(), String> {
    let output = schtasks()
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .output()
        .map_err(|err| format!("运行 schtasks 失败: {err}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "删除开机自启动任务失败: {}{}",
            decode_console_output(&output.stdout),
            decode_console_output(&output.stderr)
        ))
    }
}

fn decode_console_output(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.trim().to_string();
    }
    let needed =
        unsafe { MultiByteToWideChar(CP_OEMCP, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None) };
    if needed > 0 {
        let mut wide = vec![0u16; needed as usize];
        let written = unsafe {
            MultiByteToWideChar(
                CP_OEMCP,
                MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0),
                bytes,
                Some(&mut wide),
            )
        };
        if written > 0 {
            return String::from_utf16_lossy(&wide[..written as usize])
                .trim()
                .to_string();
        }
    }
    String::from_utf8_lossy(bytes).trim().to_string()
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
