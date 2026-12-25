//! Self-updater backed by GitHub Releases.
//!
//! Windows replaces the running `.exe`; Linux replaces the running AppImage
//! (`$APPIMAGE`). Both launch a small detached helper that waits for this
//! process to exit, swaps the file, and restarts the app.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::i18n;

pub const DEFAULT_RELEASE_API: &str =
    "https://api.github.com/repos/noanGit/aurora-rs/releases/latest";

#[derive(Clone, Debug, Default)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub digest: String,
    pub size: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Release {
    pub version: String,
    pub tag_name: String,
    pub name: String,
    pub notes: String,
    pub page_url: String,
    pub asset: Option<Asset>,
}

#[derive(Deserialize)]
struct AssetPayload {
    #[serde(default)]
    name: String,
    #[serde(default)]
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    size: i64,
}

#[derive(Deserialize)]
struct ReleasePayload {
    #[serde(default)]
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<AssetPayload>,
}

#[cfg(target_os = "windows")]
pub fn supported() -> bool {
    if std::env::var_os("AURORA_DISABLE_UPDATER").is_some() {
        return false;
    }
    true
}

#[cfg(target_os = "linux")]
pub fn supported() -> bool {
    if std::env::var_os("AURORA_DISABLE_UPDATER").is_some() {
        return false;
    }
    std::env::var_os("APPIMAGE")
        .map(|p| !p.is_empty())
        .unwrap_or(false)
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn supported() -> bool {
    false
}

/// Parse the leading numeric version from tags such as `v0.2.0-egui`.
fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let bytes = raw.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() && !bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    let mut parts = [0u64; 3];
    let mut count = 0usize;
    while count < 3 {
        let start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        if i == start {
            break;
        }
        parts[count] = raw[start..i].parse().ok()?;
        count += 1;
        if count < 3 && i < bytes.len() && bytes[i] == b'.' {
            i += 1;
        } else {
            break;
        }
    }
    if count == 0 {
        None
    } else {
        Some((parts[0], parts[1], parts[2]))
    }
}

fn is_newer(candidate: &str, current: &str) -> bool {
    match (parse_version(candidate), parse_version(current)) {
        (Some(a), Some(b)) => a > b,
        _ => false,
    }
}

fn select_asset(assets: &[AssetPayload]) -> Option<Asset> {
    #[cfg(target_os = "windows")]
    {
        let mut best: Option<(i32, Asset)> = None;
        for a in assets {
            let name = a.name.trim();
            let lower = name.to_ascii_lowercase();
            if a.browser_download_url.trim().is_empty() || !lower.ends_with(".exe") {
                continue;
            }
            let mut score = 0i32;
            if lower == "aurora-windows-x86_64.exe" {
                score += 1000;
            }
            if lower.contains("aurora") {
                score += 200;
            }
            if lower.contains("windows") {
                score += 100;
            }
            if lower.contains("x86_64") || lower.contains("amd64") || lower.contains("x64") {
                score += 80;
            }
            if lower.contains("win") {
                score += 30;
            }
            if lower.contains("setup")
                || lower.contains("installer")
                || lower.contains("uninstall")
            {
                score -= 200;
            }
            if lower.contains("win32") || lower.contains("i686") || lower.contains("x86.") {
                score -= 40;
            }
            let asset = Asset {
                name: name.to_string(),
                url: a.browser_download_url.clone(),
                digest: a.digest.clone().unwrap_or_default(),
                size: a.size,
            };
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, asset));
            }
        }
        return best.map(|(_, a)| a);
    }
    #[cfg(target_os = "linux")]
    {
        let mut best: Option<(i32, Asset)> = None;
        for a in assets {
            let name = a.name.trim();
            let lower = name.to_ascii_lowercase();
            if a.browser_download_url.trim().is_empty() || !lower.ends_with(".appimage") {
                continue;
            }
            let mut score = 0i32;
            if lower == "aurora-linux.appimage" {
                score += 1000;
            }
            if lower.contains("aurora") {
                score += 200;
            }
            if lower.contains("linux") {
                score += 100;
            }
            if lower.contains("x86_64") || lower.contains("amd64") || lower.contains("x64") {
                score += 80;
            }
            if lower.contains("aarch64") || lower.contains("arm64") || lower.contains("armhf") {
                score -= 100;
            }
            let asset = Asset {
                name: name.to_string(),
                url: a.browser_download_url.clone(),
                digest: a.digest.clone().unwrap_or_default(),
                size: a.size,
            };
            if best.as_ref().map(|(s, _)| score > *s).unwrap_or(true) {
                best = Some((score, asset));
            }
        }
        return best.map(|(_, a)| a);
    }
    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        let _ = assets;
        None
    }
}

/// Check the latest GitHub release. `Ok(None)` means already up to date or no
/// update is available.
pub fn check_latest(current_version: &str) -> Result<Option<Release>, String> {
    if parse_version(current_version).is_none() {
        return Err(i18n::t("invalid current version").into());
    }
    let api = std::env::var("AURORA_UPDATE_API")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_RELEASE_API.to_string());
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(20))
        .build()
        .map_err(|e| format!("updater HTTP client: {e}"))?;
    let resp = client
        .get(&api)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .header(
            reqwest::header::USER_AGENT,
            format!("Aurora-Updater/{}", current_version),
        )
        .send()
        .map_err(|e| format!("github releases: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("github releases: {}", resp.status()));
    }
    let payload: ReleasePayload = serde_json::from_str(
        &resp
            .text()
            .map_err(|e| format!("decode latest release: {e}"))?,
    )
    .map_err(|e| format!("decode latest release: {e}"))?;
    if payload.draft || payload.prerelease {
        return Ok(None);
    }
    let version_raw = if payload.tag_name.trim().is_empty() {
        payload.name.clone().unwrap_or_default()
    } else {
        payload.tag_name.clone()
    };
    let Some(ver) = parse_version(&version_raw) else {
        return Err(format!("invalid release version: {version_raw}"));
    };
    if !is_newer(&version_raw, current_version) {
        return Ok(None);
    }
    let asset = select_asset(&payload.assets);
    Ok(Some(Release {
        version: format!("{}.{}.{}", ver.0, ver.1, ver.2),
        tag_name: payload.tag_name,
        name: payload.name.unwrap_or_default(),
        notes: payload.body.unwrap_or_default(),
        page_url: payload.html_url,
        asset,
    }))
}

fn unique_suffix() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{}-{}", std::process::id(), nanos)
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

fn verify_downloaded(path: &Path) -> Result<(), String> {
    let mut f = File::open(path).map_err(|e| format!("open update: {e}"))?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic)
        .map_err(|_| i18n::t("downloaded update is not an executable").to_string())?;

    #[cfg(target_os = "windows")]
    {
        if magic[0] != b'M' || magic[1] != b'Z' {
            return Err(i18n::t("downloaded update is not a Windows executable").into());
        }
        f.seek(SeekFrom::Start(0x3c))
            .map_err(|e| format!("verify update: {e}"))?;
        let mut off = [0u8; 4];
        f.read_exact(&mut off)
            .map_err(|_| i18n::t("downloaded update is not a Windows executable").to_string())?;
        let pe_off = u32::from_le_bytes(off) as u64;
        if pe_off < 64 || pe_off > (1 << 20) {
            return Err(i18n::t("downloaded update is not a Windows executable").into());
        }
        f.seek(SeekFrom::Start(pe_off))
            .map_err(|e| format!("verify update: {e}"))?;
        let mut pe = [0u8; 4];
        f.read_exact(&mut pe)
            .map_err(|_| i18n::t("downloaded update is not a Windows executable").to_string())?;
        if &pe != b"PE\0\0" {
            return Err(i18n::t("downloaded update is not a Windows executable").into());
        }
    }
    #[cfg(target_os = "linux")]
    {
        if magic != [0x7f, b'E', b'L', b'F'] {
            return Err(i18n::t("downloaded update is not a Linux executable").into());
        }
    }
    Ok(())
}

/// Download `asset` into `dest`, checking size and optional `sha256:` digest,
/// and validate that the result is a native executable/AppImage.
pub fn download_asset<F>(
    asset: &Asset,
    dest: &Path,
    mut progress: F,
) -> Result<(), String>
where
    F: FnMut(u64, i64),
{
    if asset.url.trim().is_empty() {
        return Err(i18n::t("release has no downloadable asset").into());
    }
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(15 * 60))
        .build()
        .map_err(|e| format!("updater HTTP client: {e}"))?;
    let resp = client
        .get(asset.url.trim())
        .header(reqwest::header::USER_AGENT, "Aurora-Updater")
        .send()
        .map_err(|e| format!("download update: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("download update: {}", resp.status()));
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("create update dir: {e}"))?;
    }
    let mut file = File::create(dest).map_err(|e| format!("create update file: {e}"))?;
    let total = if asset.size > 0 {
        asset.size
    } else {
        resp.content_length().map(|n| n as i64).unwrap_or(-1)
    };
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    let mut reader = resp;
    let mut done: u64 = 0;
    let result = (|| -> Result<(), String> {
        loop {
            let n = reader
                .read(&mut buf)
                .map_err(|e| format!("download update: {e}"))?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])
                .map_err(|e| format!("write update: {e}"))?;
            hasher.update(&buf[..n]);
            done += n as u64;
            progress(done, total);
        }
        file.flush().map_err(|e| format!("flush update: {e}"))?;
        let _ = file.sync_all();
        Ok(())
    })();
    let cleanup_on_err = |dest: &Path| {
        let _ = std::fs::remove_file(dest);
    };
    if let Err(e) = result {
        cleanup_on_err(dest);
        return Err(e);
    }
    if asset.size > 0 && done != asset.size as u64 {
        cleanup_on_err(dest);
        return Err(format!(
            "download update: got {} bytes, want {}",
            done, asset.size
        ));
    }
    let digest = asset.digest.trim();
    if let Some(want) = digest
        .strip_prefix("sha256:")
        .or_else(|| digest.strip_prefix("SHA256:"))
    {
        let got = hex_encode(&hasher.finalize());
        if !want.trim().eq_ignore_ascii_case(&got) {
            cleanup_on_err(dest);
            return Err(i18n::t("download update: sha256 mismatch").into());
        }
    }
    if let Err(e) = verify_downloaded(dest) {
        cleanup_on_err(dest);
        return Err(e);
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn ps_quote(s: &str) -> String {
    s.replace('\'', "''")
}

#[cfg(target_os = "windows")]
fn build_install_script(exe: &Path, new_file: &Path, dir: &Path) -> String {
    let exe_s = ps_quote(&exe.to_string_lossy());
    let new_s = ps_quote(&new_file.to_string_lossy());
    let dir_s = ps_quote(&dir.to_string_lossy());
    let work_s = exe
        .parent()
        .map(|p| ps_quote(&p.to_string_lossy()))
        .unwrap_or_default();
    format!(
        r#"$ErrorActionPreference = 'SilentlyContinue'
Wait-Process -Id {pid} -ErrorAction SilentlyContinue
$done = $false
for ($i = 0; $i -lt 120; $i++) {{
    try {{
        if (Test-Path -LiteralPath '{exe}') {{
            Remove-Item -LiteralPath '{exe}' -Force -ErrorAction Stop
        }}
        Move-Item -LiteralPath '{new}' -Destination '{exe}' -Force -ErrorAction Stop
        $done = $true
        break
    }} catch {{
        Start-Sleep -Milliseconds 500
    }}
}}
if ($done) {{
    Start-Process -FilePath '{exe}' -WorkingDirectory '{work}'
}}
Remove-Item -LiteralPath '{dir}' -Recurse -Force -ErrorAction SilentlyContinue
"#,
        pid = std::process::id(),
        exe = exe_s,
        new = new_s,
        work = work_s,
        dir = dir_s,
    )
}

#[cfg(target_os = "windows")]
pub fn install<F>(release: &Release, progress: F) -> Result<(), String>
where
    F: FnMut(u64, i64),
{
    let asset = release
        .asset
        .as_ref()
        .ok_or_else(|| i18n::t("release has no Windows executable asset").to_string())?;
    let exe = std::env::current_exe().map_err(|e| format!("current exe: {e}"))?;
    let exe = std::fs::canonicalize(&exe).unwrap_or(exe);
    let dir = std::env::temp_dir().join(format!("aurora-update-{}", unique_suffix()));
    std::fs::create_dir_all(&dir).map_err(|e| format!("create update dir: {e}"))?;
    let new_file = dir.join("aurora-update.exe");
    if let Err(e) = download_asset(asset, &new_file, progress) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(e);
    }
    let script_path = dir.join("install-update.ps1");
    if let Err(e) = std::fs::write(&script_path, build_install_script(&exe, &new_file, &dir)) {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("write update script: {e}"));
    }
    let system_root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".to_string());
    let default_ps = Path::new(&system_root)
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    let ps = if default_ps.is_file() {
        default_ps.into_os_string()
    } else {
        "powershell.exe".into()
    };
    let mut cmd = std::process::Command::new(ps);
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
    ])
    .arg(&script_path);
    if let Some(parent) = exe.parent() {
        cmd.current_dir(parent);
    }
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Err(e) = cmd.spawn() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("launch update helper: {e}"));
    }
    Ok(())
}

#[cfg(target_os = "linux")]
pub fn install<F>(release: &Release, progress: F) -> Result<(), String>
where
    F: FnMut(u64, i64),
{
    let asset = release
        .asset
        .as_ref()
        .ok_or_else(|| i18n::t("release has no Linux AppImage asset").to_string())?;
    let target = std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| i18n::t("not running from an AppImage").to_string())?;
    let parent = target.parent().unwrap_or_else(|| Path::new("."));
    let tmp = parent.join(format!(".aurora-update-{}.appimage", unique_suffix()));
    if let Err(e) = download_asset(asset, &tmp, progress) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    let script = r#"pid="$1"; src="$2"; dst="$3"; while kill -0 "$pid" 2>/dev/null; do sleep 0.2; done; mv -f "$src" "$dst" && chmod +x "$dst" && exec "$dst""#;
    let mut cmd = std::process::Command::new("sh");
    cmd.arg("-c")
        .arg(script)
        .arg("sh")
        .arg(std::process::id().to_string())
        .arg(&tmp)
        .arg(&target);
    cmd.stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if let Err(e) = cmd.spawn() {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("launch update helper: {e}"));
    }
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
pub fn install<F>(_release: &Release, _progress: F) -> Result<(), String>
where
    F: FnMut(u64, i64),
{
    Err(i18n::t("updater is not supported on this platform").into())
}

#[cfg(test)]
mod tests {
    use super::*;
use crate::i18n;

    #[test]
    fn parses_and_compares_versions() {
        assert_eq!(parse_version("v0.2.0-egui"), Some((0, 2, 0)));
        assert_eq!(parse_version("release-v0.2.1-egui"), Some((0, 2, 1)));
        assert_eq!(parse_version("0.2"), Some((0, 2, 0)));
        assert!(is_newer("v0.3.0-egui", "0.2.0-egui"));
        assert!(!is_newer("v0.2.0-egui", "0.2.0-egui"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn selects_linux_appimage() {
        let assets = vec![
            AssetPayload {
                name: "aurora-windows-x86_64.exe".into(),
                browser_download_url: "https://example.test/aurora.exe".into(),
                digest: None,
                size: 1,
            },
            AssetPayload {
                name: "aurora-linux.appimage".into(),
                browser_download_url: "https://example.test/aurora.appimage".into(),
                digest: None,
                size: 2,
            },
        ];
        let picked = select_asset(&assets).expect("asset");
        assert_eq!(picked.name, "aurora-linux.appimage");
    }
}
