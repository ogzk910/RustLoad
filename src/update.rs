use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// GitHub repository used for update checks. Release builds can override it
/// with the RUSTLOAD_UPDATE_REPO environment variable in CI.
pub const UPDATE_REPO: &str = match option_env!("RUSTLOAD_UPDATE_REPO") {
    Some(repo) => repo,
    None => "ogzk910/RustLoad",
};

pub const SETUP_ASSET: &str = "RustLoad-Setup-windows-x64.exe";
pub const SHA256_ASSET: &str = "RustLoad-Setup-windows-x64.exe.sha256";

pub fn releases_url() -> String {
    format!("https://github.com/{UPDATE_REPO}/releases/latest")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateInfo {
    pub version: String,
    pub tag: String,
    pub setup_url: String,
    pub sha256_url: String,
    pub size: u64,
    pub page_url: String,
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    html_url: String,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

pub fn parse_version(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next().unwrap_or(trimmed);
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((major, minor, patch))
}

pub fn is_newer(remote: &str, current: &str) -> bool {
    match (parse_version(remote), parse_version(current)) {
        (Some(remote), Some(current)) => remote > current,
        _ => false,
    }
}

fn select_update(release: &GithubRelease, current_version: &str) -> Option<UpdateInfo> {
    if !is_newer(&release.tag_name, current_version) {
        return None;
    }
    let parsed = parse_version(&release.tag_name)?;
    let setup = release.assets.iter().find(|a| a.name == SETUP_ASSET)?;
    let sha = release.assets.iter().find(|a| a.name == SHA256_ASSET)?;
    if setup.browser_download_url.is_empty() || sha.browser_download_url.is_empty() {
        return None;
    }
    Some(UpdateInfo {
        version: format!("{}.{}.{}", parsed.0, parsed.1, parsed.2),
        tag: release.tag_name.clone(),
        setup_url: setup.browser_download_url.clone(),
        sha256_url: sha.browser_download_url.clone(),
        size: setup.size,
        page_url: release.html_url.clone(),
    })
}

pub fn parse_sha256(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    if token.len() != 64 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(token.to_ascii_lowercase())
}

pub fn sha256_file(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut file = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf).context("read update file")?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hex_lower(&hasher.finalize()))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{byte:02x}");
    }
    out
}

fn runtime() -> Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("create update runtime")
}

fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .user_agent(format!("RustLoad/{}", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(6))
        .timeout(Duration::from_secs(30))
        .build()
        .context("create HTTP client")
}

pub fn check_for_update(current_version: &str) -> Result<Option<UpdateInfo>> {
    let rt = runtime()?;
    rt.block_on(async {
        let client = http_client()?;
        let url = format!("https://api.github.com/repos/{UPDATE_REPO}/releases/latest");
        let response = client
            .get(&url)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .context("request latest release")?;
        if !response.status().is_success() {
            bail!("GitHub API returned {}", response.status());
        }
        let release: GithubRelease = response.json().await.context("parse release JSON")?;
        Ok(select_update(&release, current_version))
    })
}

/// Downloads the installer and verifies its SHA-256 before returning its path.
pub fn download_update(
    info: &UpdateInfo,
    updates_dir: &Path,
    progress: &(dyn Fn(u64, u64) + Send + Sync),
) -> Result<PathBuf> {
    let rt = runtime()?;
    fs::create_dir_all(updates_dir).with_context(|| format!("create {}", updates_dir.display()))?;
    let final_path = updates_dir.join(format!("RustLoad-Setup-{}.exe", info.version));
    let part_path = updates_dir.join(format!("RustLoad-Setup-{}.exe.part", info.version));

    let result = rt.block_on(async {
        let client = http_client()?;
        let sha_response = client
            .get(&info.sha256_url)
            .send()
            .await
            .context("request update checksum")?;
        if !sha_response.status().is_success() {
            bail!("checksum download returned {}", sha_response.status());
        }
        let sha_text = sha_response.text().await.context("read update checksum")?;
        let expected = parse_sha256(&sha_text).context("update checksum is malformed")?;

        let mut response = client
            .get(&info.setup_url)
            .send()
            .await
            .context("request update installer")?;
        if !response.status().is_success() {
            bail!("installer download returned {}", response.status());
        }
        let total = if info.size > 0 {
            info.size
        } else {
            response.content_length().unwrap_or(0)
        };
        let mut file =
            File::create(&part_path).with_context(|| format!("create {}", part_path.display()))?;
        let mut received = 0u64;
        while let Some(chunk) = response.chunk().await.context("read installer stream")? {
            file.write_all(&chunk).context("write installer")?;
            received += chunk.len() as u64;
            progress(received, total);
        }
        file.flush().context("flush installer")?;
        drop(file);
        if received == 0 {
            bail!("installer download is empty");
        }
        if info.size > 0 && received != info.size {
            bail!("installer size mismatch");
        }
        let actual = sha256_file(&part_path)?;
        if actual != expected {
            bail!("installer checksum mismatch");
        }
        if final_path.exists() {
            let _ = fs::remove_file(&final_path);
        }
        fs::rename(&part_path, &final_path).context("finalize installer")?;
        Ok(final_path.clone())
    });
    if result.is_err() {
        let _ = fs::remove_file(&part_path);
    }
    result
}

/// Removes installers left by previous updates. Locked files are skipped.
pub fn cleanup_old_installers(updates_dir: &Path) {
    let Ok(entries) = fs::read_dir(updates_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("RustLoad-Setup-")
            && (name.ends_with(".exe") || name.ends_with(".part"))
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TempDir;

    #[test]
    fn compares_versions_numerically() {
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.1.0", "0.1.0"));
        assert!(!is_newer("0.0.9", "0.1.0"));
        assert!(!is_newer("garbage", "0.1.0"));
        assert_eq!(parse_version("v0.2.0"), Some((0, 2, 0)));
        assert_eq!(parse_version("0.2"), Some((0, 2, 0)));
        assert_eq!(parse_version("1.2.3-beta.1"), Some((1, 2, 3)));
    }

    #[test]
    fn selects_only_newer_release_with_required_assets() {
        let release = GithubRelease {
            tag_name: "v0.2.0".to_owned(),
            html_url: "https://github.com/example/rustload/releases/tag/v0.2.0".to_owned(),
            assets: vec![
                GithubAsset {
                    name: SETUP_ASSET.to_owned(),
                    browser_download_url: "https://example.com/setup.exe".to_owned(),
                    size: 1234,
                },
                GithubAsset {
                    name: SHA256_ASSET.to_owned(),
                    browser_download_url: "https://example.com/setup.sha256".to_owned(),
                    size: 86,
                },
            ],
        };
        let info = select_update(&release, "0.1.0").unwrap();
        assert_eq!(info.version, "0.2.0");
        assert_eq!(info.size, 1234);
        assert_eq!(info.setup_url, "https://example.com/setup.exe");
        assert!(select_update(&release, "0.2.0").is_none());

        let mut missing = release;
        missing.assets.pop();
        assert!(select_update(&missing, "0.1.0").is_none());
    }

    fn spawn_update_server(setup: Vec<u8>, sha_text: String) -> String {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = [0u8; 2048];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]);
                let (body, content_type) = if request.contains("/setup.sha256") {
                    (sha_text.clone().into_bytes(), "text/plain")
                } else {
                    (setup.clone(), "application/octet-stream")
                };
                let header = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(header.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn downloads_update_and_verifies_checksum() {
        let tmp = TempDir::new("update-download");
        let setup = b"MZ fake installer payload".to_vec();
        let hash = sha256_file_from_bytes(&setup);
        let base = spawn_update_server(setup.clone(), format!("{hash}  RustLoad-Setup.exe\n"));
        let info = UpdateInfo {
            version: "0.2.0".to_owned(),
            tag: "v0.2.0".to_owned(),
            setup_url: format!("{base}/setup.exe"),
            sha256_url: format!("{base}/setup.sha256"),
            size: setup.len() as u64,
            page_url: String::new(),
        };
        let progress = std::sync::Mutex::new(Vec::new());
        let path = download_update(&info, tmp.path(), &|received, total| {
            progress.lock().unwrap().push((received, total));
        })
        .unwrap();
        assert_eq!(path, tmp.path().join("RustLoad-Setup-0.2.0.exe"));
        assert_eq!(fs::read(&path).unwrap(), setup);
        assert_eq!(
            *progress.lock().unwrap().last().unwrap(),
            (setup.len() as u64, setup.len() as u64)
        );
        assert!(!tmp.path().join("RustLoad-Setup-0.2.0.exe.part").exists());

        cleanup_old_installers(tmp.path());
        assert!(!path.exists());
    }

    #[test]
    fn rejects_update_with_wrong_checksum() {
        let tmp = TempDir::new("update-bad-sha");
        let setup = b"tampered installer".to_vec();
        let bad_hash = "0".repeat(64);
        let base = spawn_update_server(setup.clone(), format!("{bad_hash}  RustLoad-Setup.exe\n"));
        let info = UpdateInfo {
            version: "0.2.1".to_owned(),
            tag: "v0.2.1".to_owned(),
            setup_url: format!("{base}/setup.exe"),
            sha256_url: format!("{base}/setup.sha256"),
            size: setup.len() as u64,
            page_url: String::new(),
        };
        assert!(download_update(&info, tmp.path(), &|_, _| {}).is_err());
        assert!(!tmp.path().join("RustLoad-Setup-0.2.1.exe").exists());
        assert!(!tmp.path().join("RustLoad-Setup-0.2.1.exe.part").exists());
    }

    fn sha256_file_from_bytes(bytes: &[u8]) -> String {
        let mut hasher = Sha256::new();
        hasher.update(bytes);
        hex_lower(&hasher.finalize())
    }

    #[test]
    fn parses_checksum_and_hashes_file() {
        let hash = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_sha256(&format!("{hash}  RustLoad-Setup.exe\n")).as_deref(),
            Some(hash)
        );
        assert!(parse_sha256("not-a-hash").is_none());
        assert!(parse_sha256("zzzz").is_none());

        let tmp = TempDir::new("update-sha");
        let file = tmp.join("payload.bin");
        fs::write(&file, b"abc").unwrap();
        assert_eq!(
            sha256_file(&file).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
