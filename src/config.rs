use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::model::*;

pub fn load_config(paths: &Paths) -> Config {
    let Ok(raw) = fs::read(&paths.config_file) else {
        return Config::default();
    };
    let Ok(mut value) = serde_json::from_slice::<serde_json::Value>(&raw) else {
        return Config::default();
    };
    if let Some(obj) = value.as_object_mut() {
        // Go's zero config can encode a nil server slice as `null`.
        if obj.get("servers").is_some_and(|v| v.is_null()) {
            obj.insert("servers".into(), serde_json::Value::Array(Vec::new()));
        }
    }
    let mut cfg = serde_json::from_value::<Config>(value).unwrap_or_default();
    let (stream_q, stream_br) = normalize_stream_quality(&cfg.stream_quality);
    cfg.stream_quality = stream_q.to_string();
    cfg.max_bitrate = stream_br;
    cfg.download_quality = normalize_download_quality(&cfg.download_quality).to_string();
    cfg.pitch_algorithm = PitchAlgorithm::from_setting(&cfg.pitch_algorithm).as_setting().to_string();
    cfg.language = crate::i18n::normalize_language_setting(&cfg.language).to_string();
    if !cfg.zoom_factor.is_finite() {
        cfg.zoom_factor = 1.0;
    }
    cfg.zoom_factor = cfg.zoom_factor.clamp(0.2, 5.0);
    cfg
}

pub fn save_config(paths: &Paths, cfg: &Config) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(cfg)
        .map_err(|e| format!("encode config: {}", e))?;
    atomic_write(&paths.config_file, &data)
}

pub fn load_secrets(paths: &Paths) -> HashMap<String, Secret> {
    let Ok(raw) = fs::read(&paths.secrets_file) else {
        return HashMap::new();
    };
    serde_json::from_slice::<HashMap<String, Secret>>(&raw).unwrap_or_default()
}

pub fn save_secrets(paths: &Paths, secrets: &HashMap<String, Secret>) -> Result<(), String> {
    let data = serde_json::to_vec_pretty(secrets)
        .map_err(|e| format!("encode secrets: {}", e))?;
    atomic_write(&paths.secrets_file, &data)
}

pub fn apply_secret(server: &mut Server, sec: &Secret) {
    server.password = sec.password.clone();
    server.api_key = sec.api_key.clone();
    server.headers = sec.headers.clone();
}

fn temp_path_for(path: &Path) -> PathBuf {
    static CTR: AtomicU64 = AtomicU64::new(0);
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let n = CTR.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    parent.join(format!(".tmp-aurora-{}-{}-{}.json", pid, n, nanos))
}

fn atomic_write(path: &Path, data: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent)
        .map_err(|e| format!("create dir {}: {}", parent.display(), e))?;

    let tmp = temp_path_for(path);
    let write_result = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = file.set_permissions(fs::Permissions::from_mode(0o600));
        }
        file.write_all(data)?;
        let _ = file.sync_all();
        file.flush()?;
        Ok(())
    })();

    if write_result.is_ok() {
        let renamed = match fs::rename(&tmp, path) {
            Ok(()) => true,
            Err(_) => {
                let _ = fs::remove_file(path);
                fs::rename(&tmp, path).is_ok()
            }
        };
        if renamed {
            return Ok(());
        }
    }
    let _ = fs::remove_file(&tmp);

    // Fallback to a direct write if temp+rename was unavailable.
    fs::write(path, data).map_err(|e| format!("write {}: {}", path.display(), e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    #[test]
    fn load_config_normalizes_language() {
        static CTR: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "aurora-config-test-{}-{}",
            std::process::id(),
            CTR.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let paths = Paths {
            config_dir: dir.clone(),
            data_dir: dir.clone(),
            cache_dir: dir.clone(),
            downloads_dir: dir.clone(),
            lyrics_dir: dir.clone(),
            cover_dir: dir.clone(),
            config_file: dir.join("config.json"),
            secrets_file: dir.join("secrets.json"),
        };
        for (raw, expected) in [
            ("russian", "ru"),
            ("English", "en"),
            ("auto", "system"),
            ("", "system"),
            ("fr", "system"),
        ] {
            fs::write(&paths.config_file, format!("{{\"language\":\"{raw}\"}}")).unwrap();
            assert_eq!(load_config(&paths).language, expected, "{raw:?}");
        }
        let _ = fs::remove_dir_all(&dir);
    }
}
