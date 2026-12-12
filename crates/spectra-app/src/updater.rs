//! Dynamic GitHub Releases Auto-Updater for Spectra Media Studio.
//! - Queries GitHub Releases API (`releases/latest`) asynchronously on startup or manual check
//! - Compares SemVer tags (`v1.0.0` vs `CARGO_PKG_VERSION`)
//! - Downloads the matching OS/Arch release archive (`.tar.gz` or `.zip`) with live progress
//! - Performs frictionless atomic binary replacement in-place (with automatic user-space fallback
//!   if installed in `/usr/bin` or `C:\Program Files`, plus macOS quarantine attribute clearing
//!   and NovaOS sysroot/ELF detection) — zero developer signing certificate required!

use std::env;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

pub const DEFAULT_GITHUB_REPO: &str = "firoze-hossain/spectra-player";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub version: String,
    pub html_url: String,
    pub notes: String,
    pub asset: Option<ReleaseAsset>,
}

#[derive(Debug, Clone)]
pub enum UpdateState {
    Idle,
    Checking,
    UpToDate(String),
    Available(ReleaseInfo),
    Downloading {
        version: String,
        progress_pct: u8,
        stage: String,
    },
    ReadyToRestart {
        version: String,
        installed_path: PathBuf,
    },
    NovaOsManaged {
        msg: String,
    },
    Error(String),
}

#[derive(Clone)]
pub struct AppUpdater {
    pub state: Arc<Mutex<UpdateState>>,
    pub repo: String,
    busy: Arc<AtomicBool>,
}

impl Default for AppUpdater {
    fn default() -> Self {
        let repo = env::var("SPECTRA_UPDATE_REPO")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| DEFAULT_GITHUB_REPO.to_string());
        Self {
            state: Arc::new(Mutex::new(UpdateState::Idle)),
            repo,
            busy: Arc::new(AtomicBool::new(false)),
        }
    }
}

impl AppUpdater {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self) -> UpdateState {
        self.state
            .lock()
            .map(|s| s.clone())
            .unwrap_or(UpdateState::Idle)
    }

    /// Returns true when running inside a NovaOS development host or target environment.
    pub fn is_novaos_environment() -> bool {
        env::var_os("NOVAOS_DIR").is_some()
            || env::var("SPECTRA_RUNTIME")
                .map(|v| v.eq_ignore_ascii_case("novaos"))
                .unwrap_or(false)
            || Path::new("/novaos").exists()
    }

    /// Checks GitHub Releases (`releases/latest`) in a background thread.
    pub fn check_for_updates_async(&self, silent_if_current: bool) {
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let state = Arc::clone(&self.state);
        let busy = Arc::clone(&self.busy);
        let repo = self.repo.clone();

        if !silent_if_current {
            if let Ok(mut s) = state.lock() {
                *s = UpdateState::Checking;
            }
        }

        thread::spawn(move || {
            let res = fetch_latest_release(&repo);
            if let Ok(mut s) = state.lock() {
                match res {
                    Ok(rel) => {
                        if is_newer_version(&rel.version, CURRENT_VERSION) {
                            *s = UpdateState::Available(rel);
                        } else if !silent_if_current {
                            *s = UpdateState::UpToDate(CURRENT_VERSION.to_string());
                        }
                    }
                    Err(e) => {
                        if !silent_if_current {
                            if Self::is_novaos_environment() {
                                *s = UpdateState::NovaOsManaged {
                                    msg: "NovaOS System Package (update via novaos/build.sh or ISO)".to_string(),
                                };
                            } else {
                                *s = UpdateState::Error(e);
                            }
                        }
                    }
                }
            }
            busy.store(false, Ordering::Release);
        });
    }

    /// Downloads the platform archive from GitHub Releases and replaces the executable atomically.
    pub fn download_and_install_async(&self, release: ReleaseInfo) {
        if self.busy.swap(true, Ordering::AcqRel) {
            return;
        }
        let state = Arc::clone(&self.state);
        let busy = Arc::clone(&self.busy);

        if let Ok(mut s) = state.lock() {
            *s = UpdateState::Downloading {
                version: release.version.clone(),
                progress_pct: 2,
                stage: format!("Connecting to GitHub Release {}...", release.tag_name),
            };
        }

        thread::spawn(move || {
            let result = perform_self_update(&release, &state);
            if let Ok(mut s) = state.lock() {
                match result {
                    Ok(installed_path) => {
                        *s = UpdateState::ReadyToRestart {
                            version: release.version,
                            installed_path,
                        };
                    }
                    Err(e) => {
                        *s = UpdateState::Error(e);
                    }
                }
            }
            busy.store(false, Ordering::Release);
        });
    }
}

/// Relaunches the newly installed Spectra binary cleanly across Linux, macOS, and Windows.
pub fn restart_application(target_bin: &Path) -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let exe = if target_bin.is_file() {
        target_bin.to_path_buf()
    } else {
        env::current_exe().map_err(|e| format!("Cannot locate executable: {e}"))?
    };

    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        let err = std::process::Command::new(&exe).args(&args).exec();
        return Err(format!("Exec relaunch failed: {err}"));
    }

    #[cfg(not(unix))]
    {
        std::process::Command::new(&exe)
            .args(&args)
            .spawn()
            .map_err(|e| format!("Relaunch failed: {e}"))?;
        std::process::exit(0);
    }
}

pub fn platform_asset_keywords() -> (&'static str, &'static str) {
    let os_kw = if cfg!(target_os = "windows") {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };

    let arch_kw = if cfg!(target_arch = "aarch64") {
        "arm64"
    } else {
        "x86_64"
    };

    (os_kw, arch_kw)
}

fn fetch_latest_release(repo: &str) -> Result<ReleaseInfo, String> {
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let mut resp = ureq::get(&url)
        .header("User-Agent", &format!("Spectra-Media-Player/{CURRENT_VERSION}"))
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("GitHub check failed: {e}"))?;

    let body = resp
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("Invalid GitHub response: {e}"))?;

    parse_github_release_json(&body)
}

fn parse_github_release_json(json: &str) -> Result<ReleaseInfo, String> {
    let tag_name = extract_json_string(json, "tag_name")
        .ok_or_else(|| "No release tag found on GitHub".to_string())?;
    let version = tag_name.trim_start_matches(['v', 'V']).to_string();
    let html_url = extract_json_string(json, "html_url")
        .unwrap_or_else(|| format!("https://github.com/{DEFAULT_GITHUB_REPO}/releases"));
    let notes = extract_json_string(json, "body").unwrap_or_default();

    let assets = extract_release_assets(json);
    let (os_kw, arch_kw) = platform_asset_keywords();
    let expected_ext = if cfg!(target_os = "windows") { ".zip" } else { ".tar.gz" };

    // Pick portable binary archive matching OS + Arch (with universal macOS fallback)
    let matched = assets
        .iter()
        .find(|a| {
            let n = a.name.to_ascii_lowercase();
            n.ends_with(expected_ext)
                && n.contains(os_kw)
                && (n.contains(arch_kw) || (os_kw == "macos" && n.contains("universal")))
        })
        .or_else(|| {
            assets.iter().find(|a| {
                let n = a.name.to_ascii_lowercase();
                n.ends_with(expected_ext) && n.contains(os_kw)
            })
        })
        .cloned();

    Ok(ReleaseInfo {
        tag_name,
        version,
        html_url,
        notes,
        asset: matched,
    })
}

fn perform_self_update(release: &ReleaseInfo, state: &Arc<Mutex<UpdateState>>) -> Result<PathBuf, String> {
    let asset = release.asset.as_ref().ok_or_else(|| {
        format!(
            "Release {} has no portable update archive yet — download at {}",
            release.tag_name, release.html_url
        )
    })?;

    let update_dir = spectra_core::codec::media_backend::spectra_data_dir().join("updates");
    let _ = fs::remove_dir_all(&update_dir);
    fs::create_dir_all(&update_dir).map_err(|e| format!("Cannot create update dir: {e}"))?;

    let archive_path = update_dir.join(&asset.name);
    let mut resp = ureq::get(&asset.download_url)
        .header("User-Agent", &format!("Spectra-Media-Player/{CURRENT_VERSION}"))
        .call()
        .map_err(|e| format!("Download failed: {e}"))?;

    let total = asset.size;
    let mut reader = resp.body_mut().as_reader();
    let mut out_file = File::create(&archive_path).map_err(|e| format!("Write error: {e}"))?;

    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 32 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| format!("Stream read error: {e}"))?;
        if n == 0 {
            break;
        }
        out_file.write_all(&buf[..n]).map_err(|e| format!("Disk write error: {e}"))?;
        downloaded += n as u64;
        if let Ok(mut s) = state.lock() {
            let pct = if total > 0 {
                ((downloaded * 82) / total).clamp(5, 85) as u8
            } else {
                50
            };
            let mb = downloaded as f32 / (1024.0 * 1024.0);
            *s = UpdateState::Downloading {
                version: release.version.clone(),
                progress_pct: pct,
                stage: format!("Downloading Spectra {} ({:.1} MB)...", release.tag_name, mb),
            };
        }
    }
    drop(out_file);

    if let Ok(mut s) = state.lock() {
        *s = UpdateState::Downloading {
            version: release.version.clone(),
            progress_pct: 90,
            stage: "Extracting & installing update...".to_string(),
        };
    }

    let extract_dir = update_dir.join("extracted");
    fs::create_dir_all(&extract_dir).map_err(|e| format!("Extract dir error: {e}"))?;

    if asset.name.ends_with(".zip") {
        extract_zip_archive(&archive_path, &extract_dir)?;
    } else if asset.name.ends_with(".tar.gz") || asset.name.ends_with(".tgz") {
        extract_targz_archive(&archive_path, &extract_dir)?;
    } else {
        return Err(format!("Unsupported archive format: {}", asset.name));
    }

    let bin_name = if cfg!(windows) { "spectra.exe" } else { "spectra" };
    let new_bin = find_binary_recursive(&extract_dir, bin_name)
        .ok_or_else(|| format!("Updated binary `{bin_name}` not found inside archive"))?;

    let installed = install_binary_atomically(&new_bin, bin_name)?;
    let _ = fs::remove_file(&archive_path);
    Ok(installed)
}

fn install_binary_atomically(new_bin: &Path, bin_name: &str) -> Result<PathBuf, String> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(new_bin, fs::Permissions::from_mode(0o755));
    }

    let current_exe = env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;

    // Try replacing current executable in-place (works for user-local installs, AppBundles, Windows user installs, and writable dirs).
    // Renaming the running executable to `.old` before copying the new binary avoids ETXTBSY / Windows file-lock errors.
    let backup_exe = current_exe.with_extension("old");
    let _ = fs::remove_file(&backup_exe);

    if fs::rename(&current_exe, &backup_exe).is_ok() {
        if fs::copy(new_bin, &current_exe).is_ok() {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&current_exe, fs::Permissions::from_mode(0o755));
            }
            clear_macos_quarantine(&current_exe);
            let _ = fs::remove_file(&backup_exe);
            return Ok(current_exe);
        }
        let _ = fs::rename(&backup_exe, &current_exe);
    }

    // Fallback when installed in system-owned `/usr/bin` or `C:\Program Files` without root/admin elevation:
    // install into `~/.local/bin/spectra` (or `%LOCALAPPDATA%\Spectra\bin\spectra.exe`) so updates never require sudo/UAC!
    let user_bin_dir = fallback_user_bin_dir();
    fs::create_dir_all(&user_bin_dir).map_err(|e| format!("Cannot create user bin dir: {e}"))?;
    let user_target = user_bin_dir.join(bin_name);
    let tmp_target = user_bin_dir.join(format!("{bin_name}.new"));

    fs::copy(new_bin, &tmp_target).map_err(|e| format!("Failed copying update binary: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_target, fs::Permissions::from_mode(0o755));
    }
    fs::rename(&tmp_target, &user_target).map_err(|e| format!("Failed activating update binary: {e}"))?;
    clear_macos_quarantine(&user_target);
    Ok(user_target)
}

fn fallback_user_bin_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Some(local) = env::var_os("LOCALAPPDATA") {
        return PathBuf::from(local).join("Spectra").join("bin");
    }
    if let Some(home) = env::var_os("HOME") {
        return PathBuf::from(home).join(".local").join("bin");
    }
    spectra_core::codec::media_backend::spectra_bin_dir()
}

fn clear_macos_quarantine(path: &Path) {
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("xattr")
            .args(["-dr", "com.apple.quarantine"])
            .arg(path)
            .output();
    }
    let _ = path;
}

fn extract_zip_archive(archive: &Path, dst: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(|e| format!("Open zip: {e}"))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| format!("Invalid zip: {e}"))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| format!("Zip entry error: {e}"))?;
        let Some(rel) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = dst.join(rel);
        if entry.is_dir() {
            let _ = fs::create_dir_all(&out_path);
        } else {
            if let Some(p) = out_path.parent() {
                let _ = fs::create_dir_all(p);
            }
            let mut out = File::create(&out_path).map_err(|e| format!("Extract file error: {e}"))?;
            std::io::copy(&mut entry, &mut out).map_err(|e| format!("Copy zip entry: {e}"))?;
        }
    }
    Ok(())
}

fn extract_targz_archive(archive: &Path, dst: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(|e| format!("Open tar.gz: {e}"))?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(gz);
    tar.unpack(dst).map_err(|e| format!("Unpack tar.gz error: {e}"))
}

fn find_binary_recursive(dir: &Path, target_name: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(found) = find_binary_recursive(&p, target_name) {
                return Some(found);
            }
        } else if p.is_file() {
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.eq_ignore_ascii_case(target_name) {
                    return Some(p);
                }
            }
        }
    }
    None
}

/// Compares semantic versions (`1.2.0` > `0.1.0`).
pub fn is_newer_version(latest: &str, current: &str) -> bool {
    let parse = |v: &str| -> (u64, u64, u64) {
        let clean = v
            .trim()
            .trim_start_matches(['v', 'V'])
            .split('-')
            .next()
            .unwrap_or("0.0.0");
        let mut parts = clean.split('.');
        let maj = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let min = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        let pat = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
        (maj, min, pat)
    };
    parse(latest) > parse(current)
}

fn extract_json_string(json: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let key_pos = json.find(&needle)?;
    let after_key = &json[key_pos + needle.len()..];
    let colon = after_key.find(':')?;
    let after_colon = after_key[colon + 1..].trim_start();
    if !after_colon.starts_with('"') {
        return None;
    }
    let mut out = String::new();
    let mut chars = after_colon[1..].chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(esc) = chars.next() {
                match esc {
                    '"' => out.push('"'),
                    '\\' => out.push('\\'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    _ => out.push(esc),
                }
            }
        } else if ch == '"' {
            return Some(out);
        } else {
            out.push(ch);
        }
    }
    None
}

fn extract_release_assets(json: &str) -> Vec<ReleaseAsset> {
    let mut out = Vec::new();
    let Some(assets_pos) = json.find("\"assets\"") else {
        return out;
    };
    let slice = &json[assets_pos..];
    let mut search_from = 0usize;
    while let Some(rel_url_pos) = slice[search_from..].find("\"browser_download_url\"") {
        let abs_pos = search_from + rel_url_pos;
        let url = extract_json_string(&slice[abs_pos..], "browser_download_url").unwrap_or_default();
        let window_start = abs_pos.saturating_sub(1200);
        let window = &slice[window_start..abs_pos];
        let name = window
            .rfind("\"name\"")
            .and_then(|np| extract_json_string(&window[np..], "name"))
            .unwrap_or_default();
        let size = window
            .rfind("\"size\"")
            .and_then(|sp| {
                let after = &window[sp + 6..];
                let colon = after.find(':')?;
                let num_str: String = after[colon + 1..]
                    .trim_start()
                    .chars()
                    .take_while(|c| c.is_ascii_digit())
                    .collect();
                num_str.parse::<u64>().ok()
            })
            .unwrap_or(0);

        if !name.is_empty() && !url.is_empty() {
            out.push(ReleaseAsset {
                name,
                download_url: url,
                size,
            });
        }
        search_from = abs_pos + 22;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_semver_comparison() {
        assert!(is_newer_version("1.0.0", "0.1.0"));
        assert!(is_newer_version("v1.2.1", "1.2.0"));
        assert!(!is_newer_version("1.0.0", "1.0.0"));
        assert!(!is_newer_version("0.9.9", "1.0.0"));
    }

    #[test]
    fn test_github_release_json_parser() {
        let sample = r#"{
            "tag_name": "v1.0.0",
            "html_url": "https://github.com/firoze-hossain/spectra-player/releases/tag/v1.0.0",
            "body": "Initial enterprise release",
            "assets": [
                {"name": "spectra-linux-x86_64.tar.gz", "size": 4500000, "browser_download_url": "https://example.com/linux.tar.gz"},
                {"name": "spectra-macos-arm64.tar.gz", "size": 4200000, "browser_download_url": "https://example.com/macos.tar.gz"},
                {"name": "spectra-windows-x86_64.zip", "size": 4800000, "browser_download_url": "https://example.com/win.zip"}
            ]
        }"#;
        let rel = parse_github_release_json(sample).unwrap();
        assert_eq!(rel.version, "1.0.0");
        assert!(rel.asset.is_some());
    }
}
