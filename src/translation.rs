//! Gemini-backed lyrics translation, matching the official client's approach:
//! the whole song is translated in one request, each line is returned numbered
//! and mapped back under its sung line, and translations are cached per song
//! and target language so they come back offline.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::i18n;

const ENDPOINT: &str =
    "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions";
const TIMEOUT_SECS: u64 = 60;

struct Model {
    id: &'static str,
    thinks: bool,
    takes_instructions: bool,
}

const MODELS: [Model; 3] = [
    Model { id: "gemini-flash-latest", thinks: true, takes_instructions: true },
    Model { id: "gemini-flash-lite-latest", thinks: false, takes_instructions: true },
    Model { id: "gemma-3-27b-it", thinks: false, takes_instructions: false },
];

static SPENT_UNTIL: OnceLock<Mutex<HashMap<&'static str, Instant>>> = OnceLock::new();

fn spent_until() -> &'static Mutex<HashMap<&'static str, Instant>> {
    SPENT_UNTIL.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The target language for lyric translation. An explicitly selected app
/// language wins; with "System" it follows the system locale.
pub fn target_language() -> (String, String) {
    if let Some(code) = i18n::language_override() {
        return (code.to_string(), english_language_name(code));
    }
    let raw = ["LANGUAGE", "LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|key| std::env::var(key).ok().filter(|v| !v.trim().is_empty()))
        .unwrap_or_else(|| "en".to_string());
    let first = raw.split(':').next().unwrap_or("en");
    let base = first.split(['.', '@']).next().unwrap_or("en");
    let code = base.split(['_', '-']).next().unwrap_or("en").to_ascii_lowercase();
    let code = if code.is_empty() || code == "c" || code == "posix" {
        "en".to_string()
    } else {
        code
    };
    let name = english_language_name(&code);
    (code, name)
}

pub fn target_language_label() -> String {
    let (_, name) = target_language();
    let name = i18n::t(&name);
    if i18n::language_override().is_some() {
        i18n::tf("App language · {}", &[name])
    } else {
        i18n::tf("System language · {}", &[name])
    }
}

fn english_language_name(code: &str) -> String {
    let name = match code {
        "en" => "English",
        "ru" => "Russian",
        "uk" => "Ukrainian",
        "be" => "Belarusian",
        "de" => "German",
        "fr" => "French",
        "es" => "Spanish",
        "it" => "Italian",
        "pt" => "Portuguese",
        "ja" => "Japanese",
        "ko" => "Korean",
        "zh" => "Chinese",
        "tr" => "Turkish",
        "pl" => "Polish",
        "nl" => "Dutch",
        "sv" => "Swedish",
        "da" => "Danish",
        "fi" => "Finnish",
        "cs" => "Czech",
        "sk" => "Slovak",
        "hu" => "Hungarian",
        "ro" => "Romanian",
        "bg" => "Bulgarian",
        "el" => "Greek",
        "he" => "Hebrew",
        "ar" => "Arabic",
        "fa" => "Persian",
        "hi" => "Hindi",
        "id" => "Indonesian",
        "ms" => "Malay",
        "vi" => "Vietnamese",
        "th" => "Thai",
        "ka" => "Georgian",
        "hy" => "Armenian",
        "az" => "Azerbaijani",
        "kk" => "Kazakh",
        "uz" => "Uzbek",
        "sr" => "Serbian",
        "hr" => "Croatian",
        "sl" => "Slovenian",
        "lt" => "Lithuanian",
        "lv" => "Latvian",
        "et" => "Estonian",
        "no" | "nb" | "nn" => "Norwegian",
        "ca" => "Catalan",
        "eu" => "Basque",
        "gl" => "Galician",
        "af" => "Afrikaans",
        "sw" => "Swahili",
        other => return other.to_string(),
    };
    name.to_string()
}

fn informal_you(code: &str) -> &'static str {
    match code {
        "fr" => " Address the listener in the familiar form — tu, te, t', toi, ton, ta, tes — with each word in the form its place in the sentence calls for.",
        "de" => " Address the listener in the familiar form — du, dich, dir, dein — never Sie.",
        "es" => " Address the listener in the familiar form — tú, te, ti, tu — never usted.",
        "it" => " Address the listener in the familiar form — tu, te, ti, tuo — never Lei.",
        "pt" => " Address the listener in the familiar form — tu or você, te, ti — never o senhor.",
        "nl" => " Address the listener in the familiar form — jij, je, jou, jouw — never u.",
        _ => "",
    }
}

fn instructions(target_name: &str, target_code: &str, title: &str, artist: &str) -> String {
    let title = title.trim();
    let artist = artist.trim();
    let context = match (!title.is_empty(), !artist.is_empty()) {
        (true, true) => format!(" The song is \"{}\" by {}.", title, artist),
        (true, false) => format!(" The song is \"{}\".", title),
        (false, true) => format!(" The song is by {}.", artist),
        (false, false) => String::new(),
    };
    format!(
        "You translate song lyrics into {target_name} for subtitles shown under each sung line.{context}\n\
First read the whole song and work out which language it is really in. It may be a creole or a regional language that looks like a major one — Cape Verdean Creole looks like Portuguese, but its words often mean something else — so read every word in the song's own language.\n\
Translate the meaning, the feeling and the tone, the way a native {target_name} speaker would say it, never word for word. Get negations, double negatives and questions exactly right. Render an idiom by the {target_name} expression that means the same. Keep the singer's register: casual stays casual.{informal}\n\
A sentence often runs over several lines. Translate it as a sentence, then cut your translation back at the same breaks, so each line carries the part of the meaning sung on it, in natural {target_name} order. Lines that repeat get the same translation. Leave names, and lines already in {target_name}, as they are.\n\
Each line you are given starts with its number. Answer with exactly one line for each, starting with the same number, a full stop and a space, then its translation. Write nothing else: no notes, no quotes, no title.",
        informal = informal_you(target_code),
    )
}

enum AskError {
    RefusedKey,
    Quota,
    Busy,
    ModelUnavailable,
    Fatal(String),
}

fn error_message(value: Option<&serde_json::Value>, raw: &str) -> String {
    value
        .and_then(|v| v.pointer("/error/message"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| raw.chars().take(200).collect())
}

fn ask_model(
    client: &reqwest::blocking::Client,
    model: &Model,
    rules: &str,
    numbered: &str,
    key: &str,
) -> Result<String, AskError> {
    let messages = if model.takes_instructions {
        serde_json::json!([
            {"role": "system", "content": rules},
            {"role": "user", "content": numbered}
        ])
    } else {
        serde_json::json!([
            {"role": "user", "content": format!("{rules}\n\nThe lines:\n{numbered}")}
        ])
    };
    let mut body = serde_json::json!({
        "model": model.id,
        "messages": messages,
    });
    if model.thinks {
        body["reasoning_effort"] = serde_json::json!("low");
    }
    let response = client
        .post(ENDPOINT)
        .header(reqwest::header::CONTENT_TYPE, "application/json")
        .header(reqwest::header::AUTHORIZATION, format!("Bearer {key}"))
        .json(&body)
        .send()
        .map_err(|_| AskError::Fatal(i18n::t("Couldn't reach Google for translation.").to_string()))?;
    let status = response.status();
    let raw = response.text().unwrap_or_default();
    let parsed = serde_json::from_str::<serde_json::Value>(&raw).ok();
    if !status.is_success() {
        let code = status.as_u16();
        let msg = error_message(parsed.as_ref(), &raw);
        let lower = msg.to_lowercase();
        if code == 401 || code == 403 || (code == 400 && lower.contains("api key")) {
            return Err(AskError::RefusedKey);
        }
        if code == 429 {
            return Err(AskError::Quota);
        }
        if (500..600).contains(&code) {
            return Err(AskError::Busy);
        }
        if code == 404 || code == 400 {
            return Err(AskError::ModelUnavailable);
        }
        return Err(AskError::Fatal(i18n::tf(
            "Google couldn't translate this song ({}).",
            &[&code.to_string()],
        )));
    }
    parsed
        .as_ref()
        .and_then(|v| v.pointer("/choices/0/message/content"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(|s| s.to_string())
        .ok_or_else(|| AskError::Fatal(i18n::t("Google's answer couldn't be read.").to_string()))
}

fn parse_numbered_answer(text: &str, lines: &[String]) -> HashMap<String, String> {
    let mut out = HashMap::new();
    for row in text.lines() {
        let trimmed = row.trim();
        let digits = trimmed.chars().take_while(|c| c.is_ascii_digit()).count();
        if digits == 0 || digits >= trimmed.len() {
            continue;
        }
        let Ok(number) = trimmed[..digits].parse::<usize>() else {
            continue;
        };
        let rest = trimmed[digits..].trim_start();
        let mut chars = rest.chars();
        let Some(mark) = chars.next() else {
            continue;
        };
        if !matches!(mark, '.' | ')' | ':' | '-') {
            continue;
        }
        let translation = chars.as_str().trim();
        if translation.is_empty() {
            continue;
        }
        if let Some(original) = lines.get(number.saturating_sub(1)) {
            out.entry(original.clone())
                .or_insert_with(|| translation.to_string());
        }
    }
    out
}

fn fold_text(text: &str) -> String {
    text.chars()
        .flat_map(|c| c.to_lowercase())
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// Returns numbered-answer translations with same-as-source results mapped to
/// an empty string (shown as "needs no translation").
pub fn translate_lines(
    api_key: &str,
    title: &str,
    artist: &str,
    lines: &[String],
    target_code: &str,
    target_name: &str,
) -> Result<HashMap<String, String>, String> {
    if lines.is_empty() {
        return Ok(HashMap::new());
    }
    let key = api_key.trim();
    if key.is_empty() {
        return Err(i18n::t("Gemini API key is required. Add it in Settings → Lyrics Translation.").to_string());
    }
    let numbered = lines
        .iter()
        .enumerate()
        .map(|(i, line)| format!("{}. {}", i + 1, line))
        .collect::<Vec<_>>()
        .join("\n");
    let rules = instructions(target_name, target_code, title, artist);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .build()
        .map_err(|_| i18n::t("Couldn't create the translation request.").to_string())?;

    let mut last_error: Option<String> = None;
    let mut tried_any = false;
    for model in &MODELS {
        {
            let spent = spent_until()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if spent.get(model.id).is_some_and(|until| *until > Instant::now()) {
                continue;
            }
        }
        tried_any = true;
        match ask_model(&client, model, &rules, &numbered, key) {
            Ok(text) => {
                let parsed = parse_numbered_answer(&text, lines);
                if parsed.is_empty() {
                    last_error = Some(i18n::t("Google's answer couldn't be read.").to_string());
                    continue;
                }
                let mut out = HashMap::new();
                for (original, translation) in parsed {
                    if fold_text(&translation) == fold_text(&original) {
                        out.insert(original, String::new());
                    } else {
                        out.insert(original, translation);
                    }
                }
                return Ok(out);
            }
            Err(AskError::Quota) => {
                if let Ok(mut spent) = spent_until().lock() {
                    spent.insert(model.id, Instant::now() + Duration::from_secs(60));
                }
                last_error = Some(i18n::t("Gemini's free quota is spent for now.").to_string());
            }
            Err(AskError::Busy) => {
                last_error = Some(i18n::t("Google is busy. Try again.").to_string());
            }
            Err(AskError::ModelUnavailable) => {
                last_error = Some(i18n::t("Google couldn't translate this song.").to_string());
            }
            Err(AskError::RefusedKey) => {
                return Err(i18n::t("Google refused the API key.").to_string());
            }
            Err(AskError::Fatal(message)) => {
                return Err(message);
            }
        }
    }
    if !tried_any {
        return Err(i18n::t("Gemini's free quota is spent for now.").to_string());
    }
    Err(last_error.unwrap_or_else(|| i18n::t("Google couldn't translate this song.").to_string()))
}

// MARK: Cached translations

fn cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("lyrics_translations")
}

fn safe_song_key(song_id: &str, title: &str, artist: &str, album: &str, duration: i32) -> String {
    let raw = if !song_id.trim().is_empty() {
        song_id.trim().to_string()
    } else {
        format!("{}|{}|{}|{}", title.trim(), artist.trim(), album.trim(), duration)
    };
    if raw.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return raw;
    }
    format!("{:x}", md5::compute(raw.as_bytes()))
}

pub fn cache_path(
    cache_root: &Path,
    song_id: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: i32,
    target_code: &str,
) -> PathBuf {
    let key = safe_song_key(song_id, title, artist, album, duration);
    cache_dir(cache_root).join(format!("{}-{}-g1.json", key, target_code))
}

pub fn load_cached(
    cache_root: &Path,
    song_id: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: i32,
    target_code: &str,
) -> HashMap<String, String> {
    let path = cache_path(cache_root, song_id, title, artist, album, duration, target_code);
    fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<HashMap<String, String>>(&bytes).ok())
        .unwrap_or_default()
}

pub fn store_cached(
    cache_root: &Path,
    song_id: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: i32,
    target_code: &str,
    lines: &HashMap<String, String>,
) {
    if lines.is_empty() {
        return;
    }
    let path = cache_path(cache_root, song_id, title, artist, album, duration, target_code);
    let Some(parent) = path.parent() else { return };
    if fs::create_dir_all(parent).is_err() {
        return;
    }
    let Ok(bytes) = serde_json::to_vec(lines) else { return };
    let tmp = path.with_extension("json.tmp");
    if fs::write(&tmp, &bytes).is_ok() {
        let _ = fs::rename(&tmp, &path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_numbered_gemini_answer() {
        let lines = vec![
            "First line".to_string(),
            "Second line".to_string(),
            "Third line".to_string(),
        ];
        let answer = "1. Первая строка\n2) Вторая строка\n3: Третья строка\nignored";
        let parsed = parse_numbered_answer(answer, &lines);
        assert_eq!(parsed.get("First line").map(String::as_str), Some("Первая строка"));
        assert_eq!(parsed.get("Second line").map(String::as_str), Some("Вторая строка"));
        assert_eq!(parsed.get("Third line").map(String::as_str), Some("Третья строка"));
    }
}
