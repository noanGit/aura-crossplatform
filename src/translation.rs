//! Gemini-backed lyrics translation, matching the official client's approach:
//! the whole song is translated in one request, each line is returned numbered
//! and mapped back under its sung line, and translations are cached per song
//! and target language so they come back offline.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
static REQUEST_ACTIVE: AtomicBool = AtomicBool::new(false);

fn spent_until() -> &'static Mutex<HashMap<&'static str, Instant>> {
    SPENT_UNTIL.get_or_init(|| Mutex::new(HashMap::new()))
}

struct RequestGuard;

impl Drop for RequestGuard {
    fn drop(&mut self) {
        REQUEST_ACTIVE.store(false, Ordering::Release);
    }
}

fn acquire_request() -> Option<RequestGuard> {
    REQUEST_ACTIVE
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()
        .map(|_| RequestGuard)
}

/// Whether a network translation request is currently in flight. Cancelled
/// requests remain counted until their blocking HTTP call returns, so a new
/// request cannot overlap and spend tokens twice.
pub fn request_in_flight() -> bool {
    REQUEST_ACTIVE.load(Ordering::Acquire)
}

/// The target language for lyric translation. An explicitly selected app
/// language wins; with "System" it follows the same locale detection as the UI
/// and keeps every supported language code.
pub fn target_language() -> (String, String) {
    if let Some(code) = i18n::language_override() {
        return (code.to_string(), english_language_name(code));
    }
    let code = i18n::locale_language_code(&i18n::system_locale());
    let name = english_language_name(&code);
    (code, name)
}

pub fn target_language_label() -> String {
    let (code, _) = target_language();
    let name = native_language_name(&code);
    if i18n::language_override().is_some() {
        i18n::tf("App language · {}", &[name.as_str()])
    } else {
        i18n::tf("System language · {}", &[name.as_str()])
    }
}

/// Language names shown in the UI are always endonyms (the language's own
/// name for itself), regardless of the current interface language.
pub fn native_language_name(code: &str) -> String {
    let name = match code {
        "en" => "English",
        "ru" => "Русский",
        "uk" => "Українська",
        "be" => "Беларуская",
        "de" => "Deutsch",
        "fr" => "Français",
        "es" => "Español",
        "it" => "Italiano",
        "pt" => "Português",
        "ja" => "日本語",
        "ko" => "한국어",
        "zh" => "中文",
        "tr" => "Türkçe",
        "pl" => "Polski",
        "nl" => "Nederlands",
        "sv" => "Svenska",
        "da" => "Dansk",
        "fi" => "Suomi",
        "cs" => "Čeština",
        "sk" => "Slovenčina",
        "hu" => "Magyar",
        "ro" => "Română",
        "bg" => "Български",
        "el" => "Ελληνικά",
        "he" => "עברית",
        "ar" => "العربية",
        "fa" => "فارسی",
        "hi" => "हिन्दी",
        "id" => "Bahasa Indonesia",
        "ms" => "Bahasa Melayu",
        "vi" => "Tiếng Việt",
        "th" => "ไทย",
        "ka" => "ქართული",
        "hy" => "Հայերեն",
        "az" => "Azərbaycanca",
        "kk" => "Қазақша",
        "uz" => "Oʻzbekcha",
        "sr" => "Српски",
        "hr" => "Hrvatski",
        "sl" => "Slovenščina",
        "lt" => "Lietuvių",
        "lv" => "Latviešu",
        "et" => "Eesti",
        "no" | "nb" | "nn" => "Norsk",
        "ca" => "Català",
        "eu" => "Euskara",
        "gl" => "Galego",
        "af" => "Afrikaans",
        "sw" => "Kiswahili",
        other => return english_language_name(other),
    };
    name.to_string()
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
You are given the whole song for context, then only the lines you must translate, each with its number from the whole song. Translate only the lines in the second list. Answer with exactly one line for each line you were asked to translate, starting with the same number, a full stop and a space, then its translation. Write nothing else: no notes, no quotes, no title.",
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

struct NumberedRequest {
    context_lines: Vec<String>,
    prompt: String,
}

/// Build the model input for one translation request: the whole song is given
/// as numbered context, and only the still-missing lines are requested for
/// translation using their whole-song numbers.
fn build_numbered_request(song_lines: &[String], missing_lines: &[String]) -> Option<NumberedRequest> {
    let mut context_lines: Vec<String> = song_lines.to_vec();
    for line in missing_lines {
        if !context_lines.iter().any(|existing| existing == line) {
            context_lines.push(line.clone());
        }
    }
    let mut requested: Vec<(usize, &str)> = Vec::new();
    for missing in missing_lines {
        if requested.iter().any(|(_, text)| *text == missing.as_str()) {
            continue;
        }
        if let Some(index) = context_lines.iter().position(|line| line == missing) {
            requested.push((index + 1, missing.as_str()));
        }
    }
    if requested.is_empty() {
        return None;
    }
    let context_block = context_lines
        .iter()
        .enumerate()
        .map(|(index, line)| format!("{}. {}", index + 1, line))
        .collect::<Vec<_>>()
        .join("\n");
    let requested_block = requested
        .iter()
        .map(|(number, line)| format!("{}. {}", number, line))
        .collect::<Vec<_>>()
        .join("\n");
    let prompt = format!(
        "Whole song, for context (read all of it; lines already translated are included only so you understand the song - do not translate them again):\n{context_block}\n\nTranslate only these lines (using the numbers from the whole song above):\n{requested_block}"
    );
    Some(NumberedRequest {
        context_lines,
        prompt,
    })
}

/// Returns numbered-answer translations with same-as-source results mapped to
/// an empty string (shown as "needs no translation").
///
/// `song_lines` is the full lyric context; `missing_lines` are the subset that
/// still need translating. The model only outputs the missing lines.
pub fn translate_lines(
    api_key: &str,
    title: &str,
    artist: &str,
    song_lines: &[String],
    missing_lines: &[String],
    target_code: &str,
    target_name: &str,
    cancel: &AtomicBool,
) -> Result<HashMap<String, String>, String> {
    if missing_lines.is_empty() {
        return Ok(HashMap::new());
    }
    let key = api_key.trim();
    if key.is_empty() {
        return Err(i18n::t("Gemini API key is required. Add it in Settings → Lyrics Translation.").to_string());
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(i18n::t("Translation cancelled.").to_string());
    }
    let Some(request) = build_numbered_request(song_lines, missing_lines) else {
        return Ok(HashMap::new());
    };
    let Some(_guard) = acquire_request() else {
        return Err(i18n::t("Another translation is already in progress.").to_string());
    };
    let numbered = request.prompt;
    let rules = instructions(target_name, target_code, title, artist);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(TIMEOUT_SECS))
        .build()
        .map_err(|_| i18n::t("Couldn't create the translation request.").to_string())?;
    let missing_set: HashSet<&str> = missing_lines.iter().map(String::as_str).collect();

    let mut last_error: Option<String> = None;
    let mut tried_any = false;
    for model in &MODELS {
        if cancel.load(Ordering::Relaxed) {
            return Err(i18n::t("Translation cancelled.").to_string());
        }
        {
            let spent = spent_until()
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if spent.get(model.id).is_some_and(|until| *until > Instant::now()) {
                continue;
            }
        }
        tried_any = true;
        let ask_result = ask_model(&client, model, &rules, &numbered, key);
        if cancel.load(Ordering::Relaxed) {
            return Err(i18n::t("Translation cancelled.").to_string());
        }
        match ask_result {
            Ok(text) => {
                let parsed = parse_numbered_answer(&text, &request.context_lines);
                if parsed.is_empty() {
                    last_error = Some(i18n::t("Google's answer couldn't be read.").to_string());
                    continue;
                }
                let mut out = HashMap::new();
                for (original, translation) in parsed {
                    if !missing_set.contains(original.as_str()) {
                        continue;
                    }
                    if fold_text(&translation) == fold_text(&original) {
                        out.insert(original, String::new());
                    } else {
                        out.insert(original, translation);
                    }
                }
                if out.is_empty() {
                    last_error = Some(i18n::t("Google's answer couldn't be read.").to_string());
                    continue;
                }
                if cancel.load(Ordering::Relaxed) {
                    return Err(i18n::t("Translation cancelled.").to_string());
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

pub const CACHE_VERSION: &str = "g2";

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

/// Deterministic content fingerprint of the actual lyric lines (order and
/// exact text included).
pub fn lyrics_fingerprint<'a>(lines: impl IntoIterator<Item = &'a str>) -> String {
    let mut bytes = Vec::new();
    for line in lines {
        bytes.extend_from_slice(&(line.len() as u64).to_le_bytes());
        bytes.extend_from_slice(line.as_bytes());
    }
    format!("{:x}", md5::compute(&bytes))
}

/// In-memory key matching the on-disk cache identity.
pub fn cache_key(
    song_id: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: i32,
    target_code: &str,
    fingerprint: &str,
) -> String {
    format!(
        "{}|{}|{}|{}|{}|{}|{}|{}",
        song_id, title, artist, album, duration, target_code, CACHE_VERSION, fingerprint
    )
}

pub fn cache_path(
    cache_root: &Path,
    song_id: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: i32,
    target_code: &str,
    fingerprint: &str,
) -> PathBuf {
    let key = safe_song_key(song_id, title, artist, album, duration);
    cache_dir(cache_root).join(format!(
        "{}-{}-{}-{}.json",
        key, target_code, CACHE_VERSION, fingerprint
    ))
}

pub fn load_cached(
    cache_root: &Path,
    song_id: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: i32,
    target_code: &str,
    fingerprint: &str,
) -> Result<HashMap<String, String>, String> {
    let path = cache_path(
        cache_root, song_id, title, artist, album, duration, target_code, fingerprint,
    );
    match fs::read(&path) {
        Ok(bytes) => serde_json::from_slice::<HashMap<String, String>>(&bytes)
            .map_err(|e| format!("parse translation cache {}: {}", path.display(), e)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(HashMap::new()),
        Err(e) => Err(format!("read translation cache {}: {}", path.display(), e)),
    }
}

static TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn atomic_write_cache(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("create translation cache dir {}: {}", parent.display(), e))?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("translation-cache");
    let pid = std::process::id();
    let mut last_create_error: Option<std::io::Error> = None;
    for _ in 0..16 {
        let counter = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let tmp = parent.join(format!(".{}.{}-{}-{}.tmp", name, pid, counter, nanos));
        let mut file = match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp)
        {
            Ok(file) => file,
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                last_create_error = Some(e);
                continue;
            }
            Err(e) => {
                return Err(format!(
                    "create translation cache temp {}: {}",
                    tmp.display(),
                    e
                ));
            }
        };
        let write_result = file
            .write_all(bytes)
            .and_then(|_| file.flush())
            .and_then(|_| file.sync_all());
        drop(file);
        if let Err(e) = write_result {
            let _ = fs::remove_file(&tmp);
            return Err(format!(
                "write translation cache temp {}: {}",
                tmp.display(),
                e
            ));
        }
        match fs::rename(&tmp, path) {
            Ok(()) => return Ok(()),
            Err(_) => {
                // Windows cannot rename over an existing file.
                let _ = fs::remove_file(path);
                if let Err(e) = fs::rename(&tmp, path) {
                    let _ = fs::remove_file(&tmp);
                    return Err(format!(
                        "replace translation cache {}: {}",
                        path.display(),
                        e
                    ));
                }
                return Ok(());
            }
        }
    }
    Err(format!(
        "create unique translation cache temp in {}: {}",
        parent.display(),
        last_create_error
            .map(|e| e.to_string())
            .unwrap_or_else(|| "too many collisions".to_string())
    ))
}

pub fn store_cached(
    cache_root: &Path,
    song_id: &str,
    title: &str,
    artist: &str,
    album: &str,
    duration: i32,
    target_code: &str,
    fingerprint: &str,
    lines: &HashMap<String, String>,
) -> Result<(), String> {
    if lines.is_empty() {
        return Ok(());
    }
    let path = cache_path(
        cache_root, song_id, title, artist, album, duration, target_code, fingerprint,
    );
    let bytes = serde_json::to_vec(lines)
        .map_err(|e| format!("encode translation cache {}: {}", path.display(), e))?;
    atomic_write_cache(&path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_names_use_endonyms_for_display() {
        assert_eq!(native_language_name("en"), "English");
        assert_eq!(native_language_name("ru"), "Русский");
        assert_eq!(native_language_name("de"), "Deutsch");
        assert_eq!(native_language_name("ja"), "日本語");
        assert_eq!(english_language_name("ru"), "Russian");
    }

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

    #[test]
    fn fingerprints_lyric_content_deterministically() {
        let a = lyrics_fingerprint(["First line", "Second line"]);
        let same = lyrics_fingerprint(["First line", "Second line"]);
        let changed = lyrics_fingerprint(["First line", "Second line!"]);
        let boundaries = lyrics_fingerprint(["First lineSecond", " line"]);
        assert_eq!(a, same);
        assert_ne!(a, changed);
        assert_ne!(a, boundaries);
    }

    #[test]
    fn cache_path_tracks_version_target_and_fingerprint() {
        let root = Path::new("/tmp/aurora-cache");
        let fp_a = lyrics_fingerprint(["First line"]);
        let fp_b = lyrics_fingerprint(["First line", "Second line"]);
        let path_a = cache_path(root, "song-1", "Title", "Artist", "Album", 123, "ru", &fp_a);
        let again = cache_path(root, "song-1", "Title", "Artist", "Album", 123, "ru", &fp_a);
        let path_b = cache_path(root, "song-1", "Title", "Artist", "Album", 123, "ru", &fp_b);
        let path_en = cache_path(root, "song-1", "Title", "Artist", "Album", 123, "en", &fp_a);
        assert_eq!(path_a, again);
        assert_ne!(path_a, path_b);
        assert_ne!(path_a, path_en);
        let name = path_a.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.contains(CACHE_VERSION));
        assert!(name.contains(&fp_a));
        assert!(name.ends_with(".json"));
    }

    #[test]
    fn partial_request_sends_whole_song_but_asks_only_missing_lines() {
        let song = vec!["First".to_string(), "Second".to_string(), "Third".to_string()];
        let missing = vec!["Second".to_string(), "Third".to_string()];
        let request = build_numbered_request(&song, &missing).unwrap();
        assert_eq!(request.context_lines, song);
        let (context, asked) = request
            .prompt
            .split_once("Translate only these lines")
            .unwrap();
        assert!(context.contains("1. First"));
        assert!(context.contains("2. Second"));
        assert!(context.contains("3. Third"));
        assert!(asked.contains("2. Second"));
        assert!(asked.contains("3. Third"));
        assert!(!asked.contains("1. First"));
        let parsed = parse_numbered_answer("2. Второй\n3. Третий", &request.context_lines);
        assert_eq!(parsed.get("Second").map(String::as_str), Some("Второй"));
        assert_eq!(parsed.get("Third").map(String::as_str), Some("Третий"));
        assert!(!parsed.contains_key("First"));
    }

    #[test]
    fn cache_roundtrip_and_errors() {
        let dir = std::env::temp_dir().join(format!(
            "aurora-translation-test-{}-{}",
            std::process::id(),
            TMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let fp = lyrics_fingerprint(["First line", "Second line"]);
        let mut map = HashMap::new();
        map.insert("First line".to_string(), "Первая строка".to_string());
        store_cached(&dir, "song-1", "Title", "Artist", "Album", 123, "ru", &fp, &map).unwrap();
        assert_eq!(
            load_cached(&dir, "song-1", "Title", "Artist", "Album", 123, "ru", &fp).unwrap(),
            map
        );
        let path = cache_path(&dir, "song-1", "Title", "Artist", "Album", 123, "ru", &fp);
        fs::write(&path, b"not json").unwrap();
        assert!(load_cached(&dir, "song-1", "Title", "Artist", "Album", 123, "ru", &fp).is_err());
        fs::remove_file(&path).unwrap();
        assert!(
            load_cached(&dir, "song-1", "Title", "Artist", "Album", 123, "ru", &fp)
                .unwrap()
                .is_empty()
        );
        let _ = fs::remove_dir_all(&dir);
    }
}
