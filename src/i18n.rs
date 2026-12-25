//! Small in-app localization layer.
//!
//! Follows the Go reference's supported UI languages (English and Russian):
//! the setting is `""` / `"system"` (pick from the OS locale), `"en"` or
//! `"ru"`. Russian strings are generated from the official Aura localization
//! and the Aura Crossplatform reference dictionary.

use std::sync::atomic::{AtomicU8, Ordering};

const EN: u8 = 0;
const RU: u8 = 1;

const SEL_SYSTEM: u8 = 0;
const SEL_EN: u8 = 1;
const SEL_RU: u8 = 2;

static CURRENT: AtomicU8 = AtomicU8::new(EN);
static SELECTED: AtomicU8 = AtomicU8::new(SEL_SYSTEM);

/// Raw locale string reported by the environment or the OS.
///
/// This is the single source of truth for locale detection: both the UI
/// language and the lyric translation target derive from it.
pub fn system_locale() -> String {
    ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|key| {
            std::env::var(key)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .unwrap_or_else(system_locale_fallback)
}

/// Extract the lowercase base language code from a raw locale string.
/// Unset/C/POSIX locales fall back to `"en"`.
pub fn locale_language_code(raw: &str) -> String {
    let first = raw.split(':').next().unwrap_or("");
    let base = first.split(['.', '@']).next().unwrap_or("");
    let code = base
        .split(['_', '-'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if code.is_empty() || code == "c" || code == "posix" {
        "en".to_string()
    } else {
        code
    }
}

/// Canonicalize a persisted/UI language setting.
/// `""` / `"system"` / `"auto"` -> `"system"`, aliases for English/Russian map
/// to their codes, and unknown values fall back to `"system"`.
pub fn normalize_language_setting(setting: &str) -> &'static str {
    match setting.trim().to_ascii_lowercase().as_str() {
        "" | "system" | "auto" => "system",
        "ru" | "russian" => "ru",
        "en" | "english" => "en",
        _ => "system",
    }
}

/// Resolve the OS locale to a supported UI language.
fn system_language() -> &'static str {
    if locale_language_code(&system_locale()) == "ru" { "ru" } else { "en" }
}

#[cfg(target_os = "windows")]
fn system_locale_fallback() -> String {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    let n = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 1 {
        return String::new();
    }
    String::from_utf16_lossy(&buf[..(n as usize).saturating_sub(1)])
}

#[cfg(not(target_os = "windows"))]
fn system_locale_fallback() -> String {
    String::new()
}

/// Apply the config value (`""` / `"system"`, `"en"`, `"ru"`). Unknown values
/// normalize to `"system"` and follow the OS locale.
pub fn init(setting: &str) {
    let (selected, code) = match normalize_language_setting(setting) {
        "ru" => (SEL_RU, "ru"),
        "en" => (SEL_EN, "en"),
        _ => (SEL_SYSTEM, system_language()),
    };
    SELECTED.store(selected, Ordering::Relaxed);
    CURRENT.store(if code == "ru" { RU } else { EN }, Ordering::Relaxed);
}

/// An explicitly chosen interface language (`"en"` / `"ru"`), or `None` when
/// the app follows the system locale.
pub fn language_override() -> Option<&'static str> {
    match SELECTED.load(Ordering::Relaxed) {
        SEL_RU => Some("ru"),
        SEL_EN => Some("en"),
        _ => None,
    }
}

/// Currently active resolved language code (`"en"` or `"ru"`).
pub fn lang() -> &'static str {
    if CURRENT.load(Ordering::Relaxed) == RU { "ru" } else { "en" }
}

fn ru_lookup(text: &str) -> Option<&'static str> {
    crate::i18n_data::RU
        .binary_search_by(|(key, _)| key.as_bytes().cmp(text.as_bytes()))
        .ok()
        .map(|idx| crate::i18n_data::RU[idx].1)
}

/// Translate UI copy. Unknown strings fall back to the original English.
pub fn t<'a>(text: &'a str) -> &'a str {
    if CURRENT.load(Ordering::Relaxed) != RU {
        return text;
    }
    ru_lookup(text).unwrap_or(text)
}

/// Translate a template containing `{}` placeholders and substitute arguments
/// in order. Keeps translated word order intact without dynamic format strings.
pub fn tf(template: &str, args: &[&str]) -> String {
    let mut out = t(template).to_string();
    for arg in args {
        if let Some(pos) = out.find("{}") {
            out.replace_range(pos..pos + 2, arg);
        }
    }
    out
}

fn plural_ru<'a>(n: usize, one: &'a str, few: &'a str, many: &'a str) -> &'a str {
    let mod10 = n % 10;
    let mod100 = n % 100;
    if mod10 == 1 && mod100 != 11 {
        one
    } else if (2..=4).contains(&mod10) && !(12..=14).contains(&mod100) {
        few
    } else {
        many
    }
}

pub fn nsongs(n: usize) -> String {
    if lang() == "ru" {
        format!("{} {}", n, plural_ru(n, "песня", "песни", "песен"))
    } else if n == 1 {
        "1 song".to_string()
    } else {
        format!("{} songs", n)
    }
}

pub fn nalbums(n: usize) -> String {
    if lang() == "ru" {
        format!("{} {}", n, plural_ru(n, "альбом", "альбома", "альбомов"))
    } else if n == 1 {
        "1 album".to_string()
    } else {
        format!("{} albums", n)
    }
}

pub fn nplaylists(n: usize) -> String {
    if lang() == "ru" {
        format!("{} {}", n, plural_ru(n, "плейлист", "плейлиста", "плейлистов"))
    } else if n == 1 {
        "1 playlist".to_string()
    } else {
        format!("{} playlists", n)
    }
}

pub fn nreleases(n: usize) -> String {
    if lang() == "ru" {
        format!("{} {}", n, plural_ru(n, "релиз", "релиза", "релизов"))
    } else if n == 1 {
        "1 release".to_string()
    } else {
        format!("{} releases", n)
    }
}

pub fn nto_get(n: usize) -> String {
    if lang() == "ru" {
        format!("осталось {}", n)
    } else {
        format!("{} to get", n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translates_russian_and_falls_back() {
        let prev = CURRENT.load(Ordering::Relaxed);
        let prev_selected = SELECTED.load(Ordering::Relaxed);
        init("ru");
        assert_eq!(lang(), "ru");
        assert_eq!(t("Settings"), "Настройки");
        assert_eq!(t("Not a real UI string"), "Not a real UI string");
        assert_eq!(tf("Folder {}", &["7"]), "Папка 7");
        assert_eq!(crate::translation::target_language().0, "ru");
        assert_eq!(
            crate::translation::target_language_label(),
            "Язык приложения · Русский"
        );
        assert_eq!(nsongs(1), "1 песня");
        assert_eq!(nsongs(2), "2 песни");
        assert_eq!(nsongs(5), "5 песен");
        for (key, value) in crate::i18n_data::RU {
            assert_eq!(ru_lookup(key), Some(*value), "missing RU key {key:?}");
        }
        assert_eq!(language_override(), Some("ru"));
        init("en");
        assert_eq!(t("Settings"), "Settings");
        assert_eq!(nsongs(3), "3 songs");
        assert_eq!(language_override(), Some("en"));
        assert_eq!(crate::translation::target_language().0, "en");
        assert_eq!(
            crate::translation::target_language_label(),
            "App language · English"
        );
        init("");
        assert_eq!(language_override(), None);
        let system_lang = lang();
        let expected_target = locale_language_code(&system_locale());
        assert_eq!(crate::translation::target_language().0, expected_target);
        init("unknown");
        assert_eq!(lang(), system_lang);
        assert_eq!(language_override(), None);
        CURRENT.store(prev, Ordering::Relaxed);
        SELECTED.store(prev_selected, Ordering::Relaxed);
    }

    #[test]
    fn parses_locale_language_codes() {
        assert_eq!(locale_language_code("ru_RU.UTF-8"), "ru");
        assert_eq!(locale_language_code("de_DE.UTF-8"), "de");
        assert_eq!(locale_language_code("ru:en_US"), "ru");
        assert_eq!(locale_language_code("zh-Hans-CN"), "zh");
        assert_eq!(locale_language_code("pt_BR@latin"), "pt");
        assert_eq!(locale_language_code("C.UTF-8"), "en");
        assert_eq!(locale_language_code("POSIX"), "en");
        assert_eq!(locale_language_code(""), "en");
        assert_eq!(locale_language_code("  fr_FR "), "fr");
    }

    #[test]
    fn normalizes_language_settings() {
        for setting in ["", "system", "SYSTEM", "auto", " Auto ", "unknown", "fr"] {
            assert_eq!(normalize_language_setting(setting), "system", "{setting:?}");
        }
        for setting in ["ru", "Russian", " RU "] {
            assert_eq!(normalize_language_setting(setting), "ru", "{setting:?}");
        }
        for setting in ["en", "English", " EN "] {
            assert_eq!(normalize_language_setting(setting), "en", "{setting:?}");
        }
    }
}
