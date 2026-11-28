use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::awcc::ThermalMode;
use crate::i18n::Language;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Config {
    pub language: Language,
    pub mode: ThermalMode,
    pub cpu_speed: u8,
    pub gpu_speed: u8,
    pub failsafe: bool,
    pub cpu_limit: u8,
    pub gpu_limit: u8,
    pub minimize_to_tray: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: Language::detect(),
            mode: ThermalMode::Balanced,
            cpu_speed: 60,
            gpu_speed: 60,
            failsafe: true,
            cpu_limit: 95,
            gpu_limit: 85,
            minimize_to_tray: true,
        }
    }
}

impl Config {
    pub fn path() -> Option<PathBuf> {
        let appdata = std::env::var_os("APPDATA")?;
        Some(
            PathBuf::from(appdata)
                .join("tcc-g15-rs")
                .join("config.json"),
        )
    }

    pub fn load() -> Self {
        let Some(path) = Self::path() else {
            return Self::default();
        };
        let Ok(text) = fs::read_to_string(path) else {
            return Self::default();
        };
        serde_json::from_str(&text).unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = Self::path() else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = fs::write(path, text);
        }
    }
}
