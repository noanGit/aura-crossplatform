//! Deterministic "Made For You" mix generation ported from Go's internal/discover.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use crate::model::{Album, MixPreferences, Song};
use crate::state::Mix;

struct Entry<'a> {
    song: &'a Song,
    key: Arc<str>,
}

struct Ranked<'a> {
    idx: usize,
    score: f64,
    hash: f64,
    key: &'a str,
}

const PALETTES: [[&str; 3]; 12] = [
    ["#E4572E", "#F2A65A", "#2B1B17"],
    ["#2E86AB", "#A23B72", "#F18F01"],
    ["#5B8E7D", "#BC4B51", "#F4E285"],
    ["#7B2CBF", "#C77DFF", "#240046"],
    ["#0077B6", "#00B4D8", "#90E0EF"],
    ["#D62828", "#F77F00", "#FCBF49"],
    ["#386641", "#6A994E", "#A7C957"],
    ["#3A0CA3", "#4361EE", "#4CC9F0"],
    ["#9B2226", "#AE2012", "#EE9B00"],
    ["#264653", "#2A9D8F", "#E9C46A"],
    ["#8338EC", "#3A86FF", "#FF006E"],
    ["#FF6B6B", "#4ECDC4", "#1A535C"],
];

fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

fn palette_for(key: &str) -> [String; 3] {
    let d = sha256_bytes(format!("palette\0{}", key).as_bytes());
    let p = PALETTES[(d[0] as usize) % PALETTES.len()];
    [p[0].to_string(), p[1].to_string(), p[2].to_string()]
}

fn hash_unit(parts: &[&str]) -> f64 {
    let mut hasher = Sha256::new();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 { hasher.update([0u8]); }
        hasher.update(part.as_bytes());
    }
    let sum: [u8; 32] = hasher.finalize().into();
    let mut v: u64 = 0;
    for b in &sum[0..8] {
        v = (v << 8) | *b as u64;
    }
    let value = v >> 11;
    value as f64 / (1u64 << 53) as f64
}

fn normalized_seed(seed: &str) -> String {
    let s = seed.trim();
    if s.is_empty() { "aura".into() } else { s.into() }
}

fn song_key(s: &Song) -> String {
    let id = s.id.trim();
    if !id.is_empty() {
        return format!("id:{}", id);
    }
    format!(
        "meta:{}\0{}\0{}\0{}",
        s.artist.trim().to_lowercase(),
        s.album.trim().to_lowercase(),
        s.title.trim().to_lowercase(),
        s.path.trim()
    )
}

// ---- Genre helpers ----
pub fn normalize_genres(genre: &str) -> Vec<String> {
    if genre.trim().is_empty() { return vec![]; }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for part in genre.split(|c| matches!(c, ';' | ',' | '/' | '|')) {
        let name = part.trim();
        if name.is_empty() { continue; }
        let key = name.to_lowercase();
        if seen.insert(key) { out.push(name.to_string()); }
    }
    out
}

pub fn is_excluded_genre(genre: &str, excluded: &[String]) -> bool {
    if genre.trim().is_empty() || excluded.is_empty() { return false; }
    let mut set: HashSet<String> = HashSet::new();
    for raw in excluded {
        for t in normalize_genres(raw) { set.insert(t.to_lowercase()); }
    }
    if set.is_empty() { return false; }
    if set.contains(&genre.trim().to_lowercase()) { return true; }
    for t in normalize_genres(genre) {
        if set.contains(&t.to_lowercase()) { return true; }
    }
    false
}

fn genre_phrase(value: &str) -> String {
    let lower = value.trim().to_lowercase();
    let replaced = lower.replace(['-', '_', '\u{2013}', '\u{2014}'], " ");
    replaced.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn contains_phrase(haystack: &str, needle: &str) -> bool {
    let h = genre_phrase(haystack);
    let n = genre_phrase(needle);
    if h.is_empty() || n.is_empty() { return false; }
    format!(" {} ", h).contains(&format!(" {} ", n))
}

fn mood_genre_match(song_genre: &str, keywords: &[&str]) -> bool {
    if song_genre.trim().is_empty() { return false; }
    keywords.iter().any(|k| contains_phrase(song_genre, k))
}

fn song_matches_genre(song_genre: &str, target: &str) -> bool {
    if song_genre.trim().is_empty() || target.trim().is_empty() { return false; }
    for token in normalize_genres(song_genre) {
        if contains_phrase(&token, target) { return true; }
    }
    contains_phrase(song_genre, target)
}

fn genre_slug(genre: &str) -> String {
    let mut b = String::new();
    let mut last_dash = false;
    for r in genre.trim().to_lowercase().chars() {
        if r.is_alphanumeric() {
            b.push(r);
            last_dash = false;
        } else if !last_dash && !b.is_empty() {
            b.push('-');
            last_dash = true;
        }
    }
    let slug = b.trim_matches('-').to_string();
    if slug.is_empty() { "unknown".into() } else { slug }
}

// ---- Energy ----
const GENRE_ENERGY: &[(&str, f64)] = &[
    ("ambient", 0.10), ("classical", 0.15), ("acoustic", 0.20), ("folk", 0.25),
    ("singer-songwriter", 0.25), ("lo-fi", 0.20), ("lofi", 0.20), ("chill", 0.20),
    ("downtempo", 0.25), ("new age", 0.15), ("piano", 0.18), ("ballad", 0.20),
    ("jazz", 0.30), ("blues", 0.30), ("bossa", 0.25), ("soul", 0.35), ("gospel", 0.35),
    ("shoegaze", 0.35), ("slowcore", 0.20), ("r&b", 0.40), ("rnb", 0.40),
    ("pop", 0.55), ("indie", 0.50), ("rock", 0.60), ("alternative", 0.55),
    ("country", 0.45), ("reggae", 0.45), ("funk", 0.60), ("disco", 0.65),
    ("soundtrack", 0.40), ("world", 0.45),
    ("edm", 0.85), ("house", 0.80), ("techno", 0.85), ("trance", 0.85),
    ("dance", 0.80), ("electro", 0.75), ("dubstep", 0.90), ("drum and bass", 0.90),
    ("dnb", 0.90), ("hip hop", 0.70), ("hip-hop", 0.70), ("rap", 0.70),
    ("trap", 0.75), ("hardstyle", 0.95), ("hardcore", 0.95), ("metal", 0.85),
    ("punk", 0.80), ("grime", 0.75), ("breakbeat", 0.80), ("garage", 0.85),
];
const HIGH_MARKERS: &[&str] = &["remix", "club mix", "club edit", "extended", "vip mix", "bootleg", "rework", "(club", "mashup"];
const LOW_MARKERS: &[&str] = &["acoustic", "live", "unplugged", "instrumental", "stripped", "piano version", "slowed", "lullaby", "demo", "reprise"];

fn energy_for_genre(genre: &str) -> f64 {
    let lower = genre.to_lowercase();
    if lower.is_empty() { return 0.5; }
    for (kw, v) in GENRE_ENERGY {
        if lower.contains(kw) { return *v; }
    }
    0.5
}

pub fn energy_score(song: &Song) -> f64 {
    let mut v = energy_for_genre(&song.genre);
    let title = song.title.to_lowercase();
    if HIGH_MARKERS.iter().any(|m| title.contains(m)) { v += 0.20; }
    if LOW_MARKERS.iter().any(|m| title.contains(m)) { v -= 0.25; }
    v.clamp(0.0, 1.0)
}

fn energy_fit(band: (f64, f64), energy: f64) -> f64 {
    if energy >= band.0 && energy <= band.1 { return 2.0; }
    let distance = if energy < band.0 { (band.0 - energy).min(1.0) } else { (energy - band.1).min(1.0) };
    1.5 * (1.0 - distance)
}

fn affinity_bonus(song: &Song) -> f64 {
    let mut bonus = 0.0;
    if !song.starred.trim().is_empty() { bonus += 0.05; }
    if song.user_rating > 0 { bonus += song.user_rating.min(5) as f64 * 0.006; }
    let plays = song.play_count.min(10).max(0) as f64;
    bonus += plays * 0.002;
    bonus
}

fn sort_ranked<'a>(mut items: Vec<Ranked<'a>>, descending: bool) -> Vec<Ranked<'a>> {
    items.sort_by(|a, b| {
        let sc = if (a.score - b.score).abs() > 1e-12 {
            if descending { b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal) } else { a.score.partial_cmp(&b.score).unwrap_or(std::cmp::Ordering::Equal) }
        } else if (a.hash - b.hash).abs() > 1e-12 {
            a.hash.partial_cmp(&b.hash).unwrap_or(std::cmp::Ordering::Equal)
        } else {
            a.key.cmp(&b.key)
        };
        sc
    });
    items
}

fn pick_ranked(scored: Vec<Ranked<'_>>, limit: usize, descending: bool, entries: &[Entry<'_>]) -> Vec<Song> {
    let limit = if limit == 0 { 50 } else { limit };
    let sorted = sort_ranked(scored, descending);
    let mut seen = HashSet::new();
    let mut songs = Vec::new();
    for item in sorted.into_iter().take(limit) {
        if seen.insert(item.key) {
            songs.push(entries[item.idx].song.clone());
        }
    }
    songs
}

fn new_mix(id: &str, kind: &str, title: &str, subtitle: &str, category: &str, template_seed: &str, songs: Vec<Song>) -> Mix {
    let mut duration = 0;
    let mut covers: Vec<String> = Vec::new();
    let mut seen_cover: HashSet<String> = HashSet::new();
    for s in &songs {
        duration += s.duration;
        let c = s.cover_id();
        if !c.is_empty() && covers.len() < 4 && seen_cover.insert(c.clone()) {
            covers.push(c);
        }
    }
    let palette = palette_for(id);
    Mix {
        id: id.to_string(),
        kind: kind.to_string(),
        title: title.to_string(),
        subtitle: subtitle.to_string(),
        category: category.to_string(),
        template_seed: template_seed.to_string(),
        songs,
        cover_ids: covers,
        duration_seconds: duration,
        accent: palette[0].clone(),
        palette,
    }
}

fn time_bucket(hour: u32) -> (&'static str, &'static str, &'static str, (f64, f64)) {
    match hour {
        5..=11 => ("morning", "Morning Mix", "An easy start to your day", (0.30, 0.70)),
        12..=16 => ("afternoon", "Afternoon Mix", "Keep the momentum going", (0.55, 1.0)),
        17..=21 => ("evening", "Evening Mix", "Wind down your evening", (0.20, 0.60)),
        _ => ("night", "Late Night Mix", "Mellow songs for late hours", (0.0, 0.40)),
    }
}

pub fn generate(songs: &[Song], prefs: &MixPreferences, newest: &[Album], recent: &[Album], frequent: &[Album], seed: &str) -> Vec<Mix> {
    let seed = normalized_seed(seed);
    let newest_ids: HashSet<String> = newest.iter().map(|a| a.id.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let recent_ids: HashSet<String> = recent.iter().map(|a| a.id.trim().to_string()).filter(|s| !s.is_empty()).collect();
    let frequent_ids: HashSet<String> = frequent.iter().map(|a| a.id.trim().to_string()).filter(|s| !s.is_empty()).collect();

    let mut seen: HashSet<Arc<str>> = HashSet::new();
    let mut entries: Vec<Entry> = Vec::new();
    for s in songs {
        // Build borrowed entries directly from the library slice; only the
        // per-song key string is allocated once (shared cheaply across seen/entries).
        let key: Arc<str> = song_key(s).into();
        if !seen.insert(key.clone()) { continue; }
        if is_excluded_genre(&s.genre, &prefs.excluded_genres) { continue; }
        entries.push(Entry { song: s, key });
    }
    if entries.is_empty() { return Vec::new(); }

    let size = if prefs.length <= 0 { 50 } else { prefs.length.clamp(25, 100) } as usize;
    let mut mixes = Vec::new();

    if prefs.time_of_day {
        use chrono::Timelike;
        let hour = chrono::Local::now().hour();
        let (key, title, subtitle, band) = time_bucket(hour);
        let mix_id = format!("time_{}", key);
        let scored: Vec<Ranked> = entries.iter().enumerate().map(|(i, e)| {
            let energy = energy_score(e.song);
            let score = energy_fit(band, energy) + affinity_bonus(e.song) + hash_unit(&[&seed, &mix_id, "pick", e.key.as_ref()]) * 0.35;
            Ranked { idx: i, score, hash: hash_unit(&[&seed, &mix_id, "tie", e.key.as_ref()]), key: e.key.as_ref() }
        }).collect();
        let songs = pick_ranked(scored, size, true, &entries);
        if !songs.is_empty() {
            mixes.push(new_mix(&mix_id, "time", title, subtitle, "Time of Day", key, songs));
        }
    }

    if prefs.mood_chill || prefs.mood_focus || prefs.mood_feel_good || prefs.mood_energy {
        let moods: [(&str, bool, &str, &str, (f64, f64), &[&str]); 4] = [
            ("chill", prefs.mood_chill, "Chill Mix", "Calm, laid-back songs", (0.0, 0.35), &["Acoustic", "Chill", "Ambient", "Jazz", "Lo-Fi", "Soul", "Folk"]),
            ("focus", prefs.mood_focus, "Focus Mix", "Steady songs to concentrate", (0.15, 0.45), &["Classical", "Ambient", "Piano", "Lo-Fi", "Electronic", "Instrumental"]),
            ("feel_good", prefs.mood_feel_good, "Feel Good Mix", "Upbeat songs to lift your mood", (0.45, 0.72), &["Pop", "Indie", "Funk", "Disco", "Soul", "Reggae"]),
            ("energy", prefs.mood_energy, "Energy Mix", "High-energy songs to get moving", (0.70, 1.0), &["Dance", "House", "Hip-Hop", "Electro", "Rock", "Techno"]),
        ];
        for (raw, enabled, title, subtitle, band, genres) in moods {
            if !enabled { continue; }
            let mix_id = format!("mood_{}", raw);
            let scored: Vec<Ranked> = entries.iter().enumerate().map(|(i, e)| {
                let mut score = energy_fit(band, energy_score(e.song)) + affinity_bonus(e.song);
                if mood_genre_match(&e.song.genre, genres) { score += 0.45; }
                score += hash_unit(&[&seed, &mix_id, "pick", e.key.as_ref()]) * 0.35;
                Ranked { idx: i, score, hash: hash_unit(&[&seed, &mix_id, "tie", e.key.as_ref()]), key: e.key.as_ref() }
            }).collect();
            let songs = pick_ranked(scored, size, true, &entries);
            if !songs.is_empty() {
                mixes.push(new_mix(&mix_id, "mood", title, subtitle, "Mood", raw, songs));
            }
        }
    }

    if prefs.genre_mixes {
        struct Stat { spellings: HashMap<String, i32>, count: i32, plays: i32, display: String }
        let mut stats: HashMap<String, Stat> = HashMap::new();
        for e in &entries {
            for token in normalize_genres(&e.song.genre) {
                let key = token.to_lowercase();
                let st = stats.entry(key).or_insert_with(|| Stat { spellings: HashMap::new(), count: 0, plays: 0, display: String::new() });
                *st.spellings.entry(token.to_string()).or_insert(0) += 1;
                st.count += 1;
                st.plays += e.song.play_count;
            }
        }
        for st in stats.values_mut() {
            let mut best = String::new();
            let mut best_count = -1;
            for (spelling, count) in &st.spellings {
                if *count > best_count || (*count == best_count && spelling.to_lowercase() < best.to_lowercase()) {
                    best = spelling.clone();
                    best_count = *count;
                }
            }
            st.display = best;
        }
        let mut auto: Vec<(String, i32, i32, i32)> = stats.iter().map(|(k, st)| (k.clone(), st.count + st.plays, st.count, st.plays)).collect();
        auto.sort_by(|a, b| b.1.cmp(&a.1).then(b.2.cmp(&a.2)).then(b.3.cmp(&a.3)).then(a.0.cmp(&b.0)));
        let mut targets: Vec<(String, String)> = Vec::new();
        let mut seen_targets = HashSet::new();
        for (key, _, _, _) in auto.iter().take(4) {
            if is_excluded_genre(key, &prefs.excluded_genres) { continue; }
            if seen_targets.insert(key.clone()) {
                let display = stats.get(key).map(|s| s.display.clone()).unwrap_or_else(|| key.clone());
                targets.push((key.clone(), display));
            }
        }
        for raw in &prefs.genres {
            let display = raw.trim().to_string();
            if display.is_empty() || is_excluded_genre(&display, &prefs.excluded_genres) { continue; }
            let key = display.to_lowercase();
            if !seen_targets.insert(key.clone()) { continue; }
            let display = stats.get(&key).map(|s| s.display.clone()).unwrap_or(display);
            targets.push((key, display));
        }
        for (_key, display) in targets {
            let mix_id = format!("genre_{}", genre_slug(&display));
            let scored: Vec<Ranked> = entries.iter().enumerate().filter(|(_, e)| song_matches_genre(&e.song.genre, &display)).map(|(i, e)| {
                let score = hash_unit(&[&seed, &mix_id, "pick", e.key.as_ref()]);
                Ranked { idx: i, score, hash: hash_unit(&[&seed, &mix_id, "tie", e.key.as_ref()]), key: e.key.as_ref() }
            }).collect();
            let songs = pick_ranked(scored, size, true, &entries);
            if !songs.is_empty() {
                let subtitle = format!("Your {} favorites", display.to_lowercase());
                mixes.push(new_mix(&mix_id, "genre", &format!("{} Mix", display), &subtitle, "Genre", &display, songs));
            }
        }
    }

    if prefs.discover {
        let mix_id = "discovery";
        let mut unheard = 0;
        let scored: Vec<Ranked> = entries.iter().enumerate().map(|(i, e)| {
            let song = e.song;
            if song.play_count == 0 { unheard += 1; }
            let mut base = song.play_count as f64 * 30.0;
            if !song.starred.trim().is_empty() { base += 40.0; }
            if song.user_rating > 0 { base += song.user_rating as f64 * 3.0; }
            if (!song.album_id.is_empty()) && (newest_ids.contains(&song.album_id) || recent_ids.contains(&song.album_id)) { base -= 8.0; }
            let score = base + hash_unit(&[&seed, mix_id, "pick", e.key.as_ref()]) * 8.0;
            Ranked { idx: i, score, hash: hash_unit(&[&seed, mix_id, "tie", e.key.as_ref()]), key: e.key.as_ref() }
        }).collect();
        let ranked = sort_ranked(scored, false);
        let mut selected = Vec::new();
        let mut artist_counts: HashMap<String, i32> = HashMap::new();
        for item in ranked {
            if selected.len() >= size { break; }
            let song = entries[item.idx].song;
            let artist = if !song.artist_id.trim().is_empty() {
                format!("id:{}", song.artist_id.trim().to_lowercase())
            } else if !song.artist.trim().is_empty() {
                format!("name:{}", song.artist.trim().to_lowercase())
            } else {
                format!("song:{}", item.key)
            };
            let c = artist_counts.entry(artist).or_insert(0);
            if *c >= 2 { continue; }
            *c += 1;
            selected.push(song.clone());
        }
        if !selected.is_empty() {
            let subtitle = if unheard == 0 { "Songs you know less well" } else { "Fresh songs you haven't played yet" };
            mixes.push(new_mix(mix_id, "discovery", "New Discoveries", subtitle, "Discovery", "discovery", selected));
        }
    }

    // Retrospective
    {
        let mix_id = "retrospective";
        let scored: Vec<Ranked> = entries.iter().enumerate().map(|(i, e)| {
            let song = e.song;
            let mut base = song.play_count as f64 * 12.0;
            if !song.starred.trim().is_empty() { base += 35.0; }
            if song.user_rating > 0 { base += song.user_rating as f64 * 5.0; }
            if !song.album_id.is_empty() && frequent_ids.contains(&song.album_id) { base += 6.0; }
            let score = base + hash_unit(&[&seed, mix_id, "pick", e.key.as_ref()]) * 3.0;
            Ranked { idx: i, score, hash: hash_unit(&[&seed, mix_id, "tie", e.key.as_ref()]), key: e.key.as_ref() }
        }).collect();
        let songs = pick_ranked(scored, size, true, &entries);
        if !songs.is_empty() {
            mixes.push(new_mix(mix_id, "retrospective", "Retrospective Mix", "Your most played and favorite songs", "Retrospective", "retrospective", songs));
        }
    }

    mixes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::MixPreferences;

    fn song(id: &str, title: &str, artist: &str, album: &str, genre: &str) -> Song {
        Song {
            id: id.into(),
            title: title.into(),
            artist: artist.into(),
            album: album.into(),
            album_id: format!("al-{}", album),
            artist_id: format!("ar-{}", artist),
            genre: genre.into(),
            cover_art: format!("cover-{}", album),
            duration: 200,
            play_count: 3,
            user_rating: 4,
            starred: "2024-01-01".into(),
            ..Default::default()
        }
    }

    fn prefs() -> MixPreferences {
        MixPreferences {
            time_of_day: false,
            mood_chill: true,
            mood_focus: false,
            mood_feel_good: true,
            mood_energy: false,
            genre_mixes: true,
            discover: true,
            genres: vec!["Rock".into()],
            excluded_genres: vec!["Metal".into()],
            length: 25,
        }
    }

    #[test]
    fn generate_is_deterministic_and_filters_duplicate_keys_and_excluded_genres() {
        let songs = vec![
            song("1", "Omega", "Artist A", "Album One", "Indie Rock"),
            // Same id as above: deduped exactly like the old SongEntryOwned loop.
            song("1", "Omega Duplicate", "Artist A", "Album One", "Indie Rock"),
            song("2", "Beta", "Artist B", "Album Two", "Ambient"),
            song("3", "Gamma", "Artist C", "Album Three", "Metal"),
            song("", "Untitled", "Artist D", "Album Four", "Pop"),
        ];
        let albums = vec![Album { id: "al-Album One".into(), name: "Album One".into(), song_count: 1, ..Default::default() }];
        let a = generate(&songs, &prefs(), &albums, &[], &[], "deterministic-seed");
        let b = generate(&songs, &prefs(), &albums, &[], &[], "deterministic-seed");
        assert!(!a.is_empty());
        assert_eq!(format!("{:?}", a), format!("{:?}", b));
        for mix in &a {
            assert!(mix.songs.iter().all(|s| s.genre != "Metal"));
            assert!(mix.songs.iter().filter(|s| s.id == "1").count() <= 1);
            assert!(mix.songs.iter().all(|s| s.title != "Omega Duplicate"));
        }
    }
}
