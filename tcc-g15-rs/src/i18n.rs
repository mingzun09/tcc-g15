use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    Chinese,
    English,
}

impl Language {
    pub fn detect() -> Self {
        #[cfg(windows)]
        {
            let id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
            if (id & 0x3FF) == 0x04 {
                return Self::Chinese;
            }
        }
        Self::English
    }

    pub fn tr<'a>(self, english: &'a str, chinese: &'a str) -> &'a str {
        match self {
            Self::Chinese => chinese,
            Self::English => english,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Chinese => "简体中文",
            Self::English => "English",
        }
    }
}

pub struct I18n {
    pub language: Language,
}

impl I18n {
    pub fn new(language: Language) -> Self {
        Self { language }
    }

    pub fn tr<'a>(&self, english: &'a str, chinese: &'a str) -> &'a str {
        self.language.tr(english, chinese)
    }
}
