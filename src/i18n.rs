use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Russian,
    English,
}

impl Language {
    pub const ALL: [Self; 2] = [Self::Russian, Self::English];

    pub fn native_name(self) -> &'static str {
        match self {
            Self::Russian => "Русский",
            Self::English => "English",
        }
    }
}

/// Picks the text for the active interface language.
pub fn pick<'a>(lang: Language, ru: &'a str, en: &'a str) -> &'a str {
    match lang {
        Language::Russian => ru,
        Language::English => en,
    }
}

pub fn language_from_primary_id(id: u16) -> Language {
    // LANG_RUSSIAN is 0x19; the lower 10 bits hold the primary language.
    if id & 0x03ff == 0x19 {
        Language::Russian
    } else {
        Language::English
    }
}

pub fn language_from_locale(tag: &str) -> Language {
    let lowered = tag.trim().to_ascii_lowercase();
    if lowered == "ru" || lowered.starts_with("ru-") || lowered.starts_with("ru_") {
        Language::Russian
    } else {
        Language::English
    }
}

/// Language for the first launch without a saved preference. Windows UI
/// language decides; non-Russian systems start in English.
pub fn system_language() -> Language {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Globalization::GetUserDefaultUILanguage;
        let id = unsafe { GetUserDefaultUILanguage() };
        language_from_primary_id(id as u16)
    }
    #[cfg(not(windows))]
    {
        for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
            if let Ok(value) = std::env::var(key)
                && !value.trim().is_empty()
            {
                return language_from_locale(&value);
            }
        }
        Language::English
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_russian_locale_and_defaults_to_english() {
        assert_eq!(language_from_locale("ru-RU"), Language::Russian);
        assert_eq!(language_from_locale("ru"), Language::Russian);
        assert_eq!(language_from_locale("en-US"), Language::English);
        assert_eq!(language_from_locale("de-DE"), Language::English);
        assert_eq!(language_from_primary_id(0x0419), Language::Russian);
        assert_eq!(language_from_primary_id(0x0409), Language::English);
        assert_eq!(pick(Language::Russian, "да", "yes"), "да");
        assert_eq!(pick(Language::English, "да", "yes"), "yes");
    }
}
