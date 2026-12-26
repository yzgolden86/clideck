//! Lightweight in-app GitHub Releases update checker & installer downloader.
//! Uses Windows built-in `curl.exe` + `serde_json` with zero extra Cargo dependencies.

use serde_json::Value;
use std::fs;
#[cfg(windows)]
use std::{fs::File, io::Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

pub const GITHUB_REPO: &str = "yzgolden86/clideck";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
const MAX_CHECKSUM_BYTES: u64 = 1024 * 1024;
const MAX_INSTALLER_BYTES: u64 = 1024 * 1024 * 1024;
static UPDATE_DIRECTORY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub version: String,
    pub tag: String,
    pub notes: String,
    pub html_url: String,
    pub installer_name: Option<String>,
    pub installer_url: Option<String>,
    pub installer_size: Option<u64>,
    pub checksums_url: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DownloadProgress {
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub speed_bps: u64,
}

impl DownloadProgress {
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total_bytes.filter(|&t| t > 0)?;
        Some((self.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0))
    }

    pub fn percent(&self) -> Option<u8> {
        self.fraction().map(|f| (f * 100.0).round().clamp(0.0, 100.0) as u8)
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.0} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading {
        info: ReleaseInfo,
        progress: DownloadProgress,
    },
    ReadyToInstall {
        info: ReleaseInfo,
        installer_path: PathBuf,
    },
    Error(String),
}

pub fn parse_semver(raw: &str) -> Option<(u64, u64, u64)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let core = trimmed.split(['-', '+']).next()?;
    let mut parts = core.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next().unwrap_or("0").parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}

pub fn is_newer_version(latest: &str, current: &str) -> bool {
    match (parse_semver(latest), parse_semver(current)) {
        (Some(l), Some(c)) => l > c,
        _ => false,
    }
}

fn curl_command() -> Result<Command, String> {
    let mut command = Command::new(system_curl_path()?);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command.args([
        "-q",
        "--fail",
        "--silent",
        "--show-error",
        "--globoff",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--tlsv1.2",
        "--max-redirs",
        "5",
        "--header",
        "User-Agent: CliDeck",
    ]);
    Ok(command)
}

#[cfg(windows)]
fn system_curl_path() -> Result<PathBuf, String> {
    use std::os::windows::ffi::OsStringExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetSystemDirectoryW(buffer: *mut u16, size: u32) -> u32;
    }
    let mut buffer = vec![0u16; 32_768];
    let length = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), buffer.len() as u32) } as usize;
    if length == 0 || length >= buffer.len() {
        return Err(format!("无法定位系统 curl.exe：{}", std::io::Error::last_os_error()));
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(&buffer[..length])).join("curl.exe"))
}

#[cfg(not(windows))]
fn system_curl_path() -> Result<PathBuf, String> {
    Ok(PathBuf::from("/usr/bin/curl"))
}

fn validate_release_url(url: &str) -> Result<(), String> {
    if url.starts_with('-') || url.chars().any(|character| character.is_control() || character.is_whitespace() || character == '\\') {
        return Err("更新链接包含非法字符".into());
    }
    let remainder = url.strip_prefix("https://").ok_or("更新链接必须使用 HTTPS")?;
    let authority = remainder.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains(['@', ':']) {
        return Err("更新链接主机无效".into());
    }
    let host = authority.to_ascii_lowercase();
    if !matches!(host.as_str(), "github.com" | "objects.githubusercontent.com" | "release-assets.githubusercontent.com") {
        return Err("更新链接不属于受信任的 GitHub 域名".into());
    }
    Ok(())
}

fn installer_file_name(raw: &str) -> Result<&str, String> {
    let name = Path::new(raw).file_name().and_then(|name| name.to_str()).ok_or("安装包文件名无效")?;
    let stem = name.split('.').next().unwrap_or_default().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["COM", "LPT"].iter().any(|prefix| {
            stem.strip_prefix(prefix).is_some_and(|number| matches!(number, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9"))
        });
    if name != raw
        || name.starts_with(['-', '.', ' '])
        || name.ends_with(['.', ' '])
        || name.chars().any(|character| character.is_control() || matches!(character, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*'))
        || reserved
        || !Path::new(name).extension().is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    {
        return Err("安装包必须使用安全的 .exe 纯文件名".into());
    }
    Ok(name)
}

fn decode_sha256_hex(raw: &str) -> Result<[u8; 32], String> {
    if raw.len() != 64 || !raw.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("SHA256 校验值格式无效".into());
    }
    let mut digest = [0u8; 32];
    for (index, pair) in raw.as_bytes().chunks_exact(2).enumerate() {
        let high = (pair[0] as char).to_digit(16).ok_or("SHA256 校验值格式无效")?;
        let low = (pair[1] as char).to_digit(16).ok_or("SHA256 校验值格式无效")?;
        digest[index] = ((high << 4) | low) as u8;
    }
    Ok(digest)
}

fn parse_sha256_sums(contents: &str, expected_name: &str) -> Result<[u8; 32], String> {
    let mut expected = None;
    for line in contents.lines() {
        let line = line.trim_end_matches('\r');
        let (digest, filename) = line.split_once(char::is_whitespace).ok_or("SHA256SUMS.txt 包含无效行")?;
        let filename = filename.trim_start_matches([' ', '\t', '*']);
        if filename.is_empty() || filename.contains(['/', '\\', '\0']) {
            return Err("SHA256SUMS.txt 包含无效文件名".into());
        }
        let parsed = decode_sha256_hex(digest)?;
        if filename == expected_name && expected.replace(parsed).is_some() {
            return Err("SHA256SUMS.txt 中安装包校验项重复".into());
        }
        if filename == expected_name { expected = Some(parsed); }
    }
    expected.ok_or_else(|| "SHA256SUMS.txt 缺少安装包校验值".into())
}

fn encode_sha256_hex(digest: &[u8; 32]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut encoded = String::with_capacity(64);
    for byte in digest {
        encoded.push(HEX[(byte >> 4) as usize] as char);
        encoded.push(HEX[(byte & 0x0f) as usize] as char);
    }
    encoded
}

#[cfg(windows)]
fn sha256_file(path: &Path) -> Result<[u8; 32], String> {
    use std::{ffi::c_void, ptr::null_mut};
    type BcryptHandle = *mut c_void;
    #[link(name = "bcrypt")]
    unsafe extern "system" {
        fn BCryptOpenAlgorithmProvider(algorithm: *mut BcryptHandle, id: *const u16, implementation: *const u16, flags: u32) -> i32;
        fn BCryptGetProperty(object: BcryptHandle, property: *const u16, output: *mut u8, output_size: u32, result_size: *mut u32, flags: u32) -> i32;
        fn BCryptCreateHash(algorithm: BcryptHandle, hash: *mut BcryptHandle, object: *mut u8, object_size: u32, secret: *mut u8, secret_size: u32, flags: u32) -> i32;
        fn BCryptHashData(hash: BcryptHandle, input: *mut u8, input_size: u32, flags: u32) -> i32;
        fn BCryptFinishHash(hash: BcryptHandle, output: *mut u8, output_size: u32, flags: u32) -> i32;
        fn BCryptDestroyHash(hash: BcryptHandle) -> i32;
        fn BCryptCloseAlgorithmProvider(algorithm: BcryptHandle, flags: u32) -> i32;
    }
    struct Algorithm(BcryptHandle);
    impl Drop for Algorithm { fn drop(&mut self) { unsafe { BCryptCloseAlgorithmProvider(self.0, 0); } } }
    struct Hash(BcryptHandle);
    impl Drop for Hash { fn drop(&mut self) { unsafe { BCryptDestroyHash(self.0); } } }
    fn check(status: i32, operation: &str) -> Result<(), String> {
        if status < 0 { Err(format!("Windows CNG {operation} failed (NTSTATUS 0x{:08X})", status as u32)) } else { Ok(()) }
    }
    let algorithm_name: Vec<u16> = "SHA256".encode_utf16().chain([0]).collect();
    let property_name: Vec<u16> = "ObjectLength".encode_utf16().chain([0]).collect();
    let mut algorithm_handle = null_mut();
    check(unsafe { BCryptOpenAlgorithmProvider(&mut algorithm_handle, algorithm_name.as_ptr(), std::ptr::null(), 0) }, "open SHA-256")?;
    let algorithm = Algorithm(algorithm_handle);
    let mut object_length = 0u32;
    let mut result_length = 0u32;
    check(unsafe { BCryptGetProperty(algorithm.0, property_name.as_ptr(), (&mut object_length as *mut u32).cast(), 4, &mut result_length, 0) }, "query hash size")?;
    if object_length == 0 || object_length > 1024 * 1024 { return Err("Windows CNG returned an invalid SHA-256 object size".into()); }
    let mut object = vec![0u8; object_length as usize];
    let mut hash_handle = null_mut();
    check(unsafe { BCryptCreateHash(algorithm.0, &mut hash_handle, object.as_mut_ptr(), object_length, null_mut(), 0, 0) }, "create SHA-256")?;
    let hash = Hash(hash_handle);
    let mut file = File::open(path).map_err(|error| format!("无法读取安装包：{error}"))?;
    let mut chunk = [0u8; 64 * 1024];
    loop {
        let length = file.read(&mut chunk).map_err(|error| format!("读取安装包失败：{error}"))?;
        if length == 0 { break; }
        check(unsafe { BCryptHashData(hash.0, chunk.as_mut_ptr(), length as u32, 0) }, "hash installer")?;
    }
    let mut digest = [0u8; 32];
    check(unsafe { BCryptFinishHash(hash.0, digest.as_mut_ptr(), digest.len() as u32, 0) }, "finish SHA-256")?;
    Ok(digest)
}

#[cfg(not(windows))]
fn sha256_file(_path: &Path) -> Result<[u8; 32], String> {
    Err("更新安装包 SHA-256 校验仅支持 Windows CNG".into())
}

fn update_root() -> Result<PathBuf, String> {
    #[cfg(windows)]
    {
        let local = std::env::var_os("LOCALAPPDATA").ok_or("无法定位 LOCALAPPDATA 更新目录")?;
        Ok(PathBuf::from(local).join("CliDeck").join("updates"))
    }
    #[cfg(not(windows))]
    { Ok(std::env::temp_dir().join("CliDeck").join("updates")) }
}

fn create_unique_update_dir(root: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(|error| format!("创建更新目录失败：{error}"))?;
    for _ in 0..16 {
        let sequence = UPDATE_DIRECTORY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let name = format!("{}-{}-{sequence}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos());
        let path = root.join(name);
        match fs::create_dir(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(format!("创建唯一更新目录失败：{error}")),
        }
    }
    Err("无法分配唯一更新目录".into())
}

fn download_asset(url: &str, destination: &Path, maximum_size: u64, timeout_seconds: &str) -> Result<(), String> {
    validate_release_url(url)?;
    let output = curl_command()?.args(["--location", "--max-time", timeout_seconds, "--max-filesize"])
        .arg(maximum_size.to_string()).arg("--output").arg(destination)
        .args(["--write-out", "%{url_effective}", "--"]).arg(url)
        .stderr(Stdio::null()).output()
        .map_err(|error| format!("启动 GitHub 下载失败：{error}"))?;
    if !output.status.success() { return Err("GitHub 更新文件下载失败".into()); }
    let effective_url = String::from_utf8_lossy(&output.stdout);
    validate_release_url(effective_url.trim())?;
    let length = fs::metadata(destination).map_err(|error| format!("读取下载文件失败：{error}"))?.len();
    if length == 0 || length > maximum_size { return Err("下载文件大小无效".into()); }
    Ok(())
}

pub fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let output = curl_command()?
        .args([
            "-H",
            "Accept: application/vnd.github+json",
            "--max-time",
            "12",
            "--max-filesize",
            "2097152",
            "--",
            &url,
        ])
        .output()
        .map_err(|e| format!("无法调用 curl.exe 检查更新：{e}"))?;

    if !output.status.success() {
        return Err("连接 GitHub 检查更新失败，请检查网络".into());
    }
    let body = String::from_utf8_lossy(&output.stdout);
    let root: Value = serde_json::from_str(&body)
        .map_err(|_| "未检测到已发布的版本信息或 GitHub API 暂时受限".to_string())?;
    parse_release_info(&root)
}

fn parse_release_info(root: &Value) -> Result<Option<ReleaseInfo>, String> {
    let tag_name = root
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| "未检测到已发布的版本信息或 GitHub API 暂时受限".to_string())?
        .to_string();

    if !is_newer_version(&tag_name, CURRENT_VERSION) {
        return Ok(None);
    }

    let assets: Vec<(String, String, Option<u64>)> = root
        .get("assets")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.to_string();
                    let url = item.get("browser_download_url")?.as_str()?.to_string();
                    let size = item.get("size").and_then(|s| s.as_u64());
                    Some((name, url, size))
                })
                .collect()
        })
        .unwrap_or_default();

    let preferred = assets
        .iter()
        .find(|(name, _, _)| {
            let low = name.to_ascii_lowercase();
            low.ends_with(".exe") && low.contains("setup")
        })
        .or_else(|| {
            assets
                .iter()
                .find(|(name, _, _)| name.to_ascii_lowercase().ends_with(".exe"))
        });
    let checksums = assets.iter().find(|(name, _, _)| name == "SHA256SUMS.txt");
    if let Some((name, url, _)) = preferred {
        installer_file_name(name)?;
        validate_release_url(url)?;
    }
    if let Some((_, url, _)) = checksums {
        validate_release_url(url)?;
    }

    let raw_body = root
        .get("body")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim();
    let notes = if raw_body.is_empty() {
        "本次更新包含体验优化与问题修复。".to_string()
    } else {
        raw_body.chars().take(1200).collect()
    };
    let html_url = root
        .get("html_url")
        .and_then(Value::as_str)
        .ok_or("GitHub Release html_url 缺失")?
        .to_owned();
    validate_release_url(&html_url)?;
    if preferred.is_some() && checksums.is_none() {
        return Err("GitHub Release 缺少 SHA256SUMS.txt 完整性清单".into());
    }

    Ok(Some(ReleaseInfo {
        version: tag_name
            .trim()
            .trim_start_matches(['v', 'V'])
            .to_string(),
        tag: tag_name,
        notes,
        html_url,
        installer_name: preferred.map(|(n, _, _)| n.clone()),
        installer_url: preferred.map(|(_, u, _)| u.clone()),
        installer_size: preferred.and_then(|(_, _, s)| *s),
        checksums_url: checksums.map(|(_, url, _)| url.clone()),
    }))
}

pub fn download_installer_with_progress(
    info: &ReleaseInfo,
    cancel: Arc<AtomicBool>,
    progress_tx: async_channel::Sender<DownloadProgress>,
) -> Result<PathBuf, String> {
    let url = info
        .installer_url
        .as_deref()
        .ok_or_else(|| "当前版本未附带 Windows 安装包，请前往 GitHub 手动下载".to_string())?;
    validate_release_url(url)?;
    let name = installer_file_name(info.installer_name.as_deref().unwrap_or("CliDeck-Setup.exe"))?;
    let checksums_url = info.checksums_url.as_deref().ok_or("当前版本缺少 SHA256SUMS.txt，拒绝下载未校验安装包")?;
    validate_release_url(checksums_url)?;
    let dir = create_unique_update_dir(&update_root()?)?;
    let temporary = dir.join(format!(".{name}.part"));
    let checksum_file = dir.join("SHA256SUMS.txt.part");
    let dest = dir.join(name);

    let total_bytes = info.installer_size;
    let _ = progress_tx.try_send(DownloadProgress { downloaded_bytes: 0, total_bytes, speed_bps: 0 });
    let mut child = curl_command()?
        .args(["--location", "--max-time", "300", "--max-filesize"])
        .arg(MAX_INSTALLER_BYTES.to_string())
        .args(["--output"])
        .arg(&temporary)
        .args(["--write-out", "%{url_effective}", "--"])
        .arg(url)
        .stdout(Stdio::piped()).stderr(Stdio::null()).spawn()
        .map_err(|error| format!("启动下载进程失败：{error}"))?;
    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = fs::remove_file(&temporary);
            return Err("已取消下载更新".into());
        }
        let downloaded = fs::metadata(&temporary).map(|metadata| metadata.len()).unwrap_or(0);
        if downloaded > MAX_INSTALLER_BYTES {
            let _ = child.kill(); let _ = child.wait(); let _ = fs::remove_file(&temporary);
            return Err("下载安装包超过大小上限".into());
        }
        let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
        let _ = progress_tx.try_send(DownloadProgress { downloaded_bytes: downloaded, total_bytes, speed_bps: downloaded.saturating_mul(1000) / elapsed_ms });
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => std::thread::sleep(Duration::from_millis(80)),
            Err(error) => { let _ = child.kill(); let _ = child.wait(); let _ = fs::remove_file(&temporary); return Err(format!("监控下载状态失败：{error}")); }
        }
    };
    if !status.success() { let _ = fs::remove_file(&temporary); return Err("下载安装包失败，请检查网络或前往 GitHub 手动下载".into()); }
    let mut effective_url = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        if let Err(error) = stdout.read_to_string(&mut effective_url) {
            let _ = fs::remove_file(&temporary);
            return Err(format!("读取 GitHub 下载地址失败：{error}"));
        }
    }
    if let Err(error) = validate_release_url(effective_url.trim()) {
        let _ = fs::remove_file(&temporary);
        return Err(error);
    }
    if cancel.load(Ordering::Acquire) {
        let _ = fs::remove_file(&temporary);
        return Err("已取消下载更新".into());
    }
    let expected = match download_asset(checksums_url, &checksum_file, MAX_CHECKSUM_BYTES, "30")
        .and_then(|()| fs::read_to_string(&checksum_file).map_err(|error| format!("读取 SHA256SUMS.txt 失败：{error}")))
        .and_then(|contents| parse_sha256_sums(&contents, name)) {
        Ok(digest) => digest,
        Err(error) => { let _ = fs::remove_file(&temporary); let _ = fs::remove_file(&checksum_file); return Err(error); }
    };
    let metadata = match fs::metadata(&temporary) {
        Ok(metadata) => metadata,
        Err(error) => {
            let _ = fs::remove_file(&temporary);
            let _ = fs::remove_file(&checksum_file);
            return Err(format!("读取下载文件失败：{error}"));
        }
    };
    if metadata.len() < 100_000 || metadata.len() > MAX_INSTALLER_BYTES
        || info.installer_size.is_some_and(|expected| expected != metadata.len()) {
        let _ = fs::remove_file(&temporary); let _ = fs::remove_file(&checksum_file);
        return Err("下载安装包大小与 Release 信息不一致或文件不完整".into());
    }
    let actual = match sha256_file(&temporary) {
        Ok(digest) => digest,
        Err(error) => { let _ = fs::remove_file(&temporary); let _ = fs::remove_file(&checksum_file); return Err(error); }
    };
    if !constant_time_digest_eq(&actual, &expected) {
        let _ = fs::remove_file(&temporary); let _ = fs::remove_file(&checksum_file);
        return Err("安装包 SHA-256 与 GitHub Release 校验清单不匹配".into());
    }
    fs::write(dir.join(format!("{name}.sha256")), encode_sha256_hex(&actual))
        .map_err(|error| format!("保存安装包校验记录失败：{error}"))?;
    if let Err(error) = fs::rename(&temporary, &dest) {
        let _ = fs::remove_file(&temporary);
        let _ = fs::remove_file(&checksum_file);
        let _ = fs::remove_file(dir.join(format!("{name}.sha256")));
        return Err(format!("校验成功但无法发布安装包：{error}"));
    }
    let _ = fs::rename(&checksum_file, dir.join("SHA256SUMS.txt"));
    let metadata = fs::metadata(&dest).map_err(|error| format!("读取已验证安装包失败：{error}"))?;
    let _ = progress_tx.try_send(DownloadProgress { downloaded_bytes: metadata.len(), total_bytes: total_bytes.or(Some(metadata.len())), speed_bps: 0 });
    Ok(dest)
}

pub fn launch_installer(path: &Path) -> Result<(), String> {
    let name = path.file_name().and_then(|value| value.to_str()).ok_or("安装包路径无效")?;
    installer_file_name(name)?;
    let expected = fs::read_to_string(path.with_file_name(format!("{name}.sha256")))
        .map_err(|error| format!("缺少安装包 SHA-256 校验记录：{error}"))?;
    let expected = decode_sha256_hex(expected.trim())?;
    let actual = sha256_file(path)?;
    if !constant_time_digest_eq(&actual, &expected) {
        return Err("安装包 SHA-256 二次校验失败，已拒绝启动".into());
    }
    Command::new(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("启动安装程序失败：{e}"))
}

fn constant_time_digest_eq(left: &[u8; 32], right: &[u8; 32]) -> bool {
    left.iter().zip(right).fold(0u8, |difference, (left, right)| difference | (left ^ right)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease() {
        assert_eq!(parse_semver("v0.1.0"), Some((0, 1, 0)));
        assert_eq!(parse_semver("1.2.3-beta.1"), Some((1, 2, 3)));
        assert!(is_newer_version("v0.1.1", "0.1.0"));
        assert!(is_newer_version("v0.2.0", "0.1.9"));
        assert!(!is_newer_version("v0.1.0", "0.1.0"));
        assert!(!is_newer_version("v0.0.9", "0.1.0"));
    }

    #[test]
    fn progress_and_byte_formatting_work() {
        let p = DownloadProgress {
            downloaded_bytes: 2_621_440,
            total_bytes: Some(5_242_880),
            speed_bps: 1_572_864,
        };
        assert_eq!(p.percent(), Some(50));
        assert_eq!(format_bytes(p.downloaded_bytes), "2.5 MB");
        assert_eq!(format_bytes(512 * 1024), "512 KB");
        assert_eq!(format_bytes(42), "42 B");
    }

    #[test]
    fn parses_sha256sum_lines_for_the_exact_installer_filename() {
        let contents = concat!(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  CliDeck-Setup.exe\n",
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855 *Other.exe\n",
        );
        assert_eq!(
            parse_sha256_sums(contents, "CliDeck-Setup.exe").unwrap(),
            decode_sha256_hex("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap()
        );
        assert!(parse_sha256_sums(contents, "missing.exe").is_err());
        assert!(parse_sha256_sums("not-a-checksum  CliDeck-Setup.exe\n", "CliDeck-Setup.exe").is_err());
        assert!(parse_sha256_sums(
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  CliDeck-Setup.exe\nba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad  CliDeck-Setup.exe\n",
            "CliDeck-Setup.exe"
        ).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn sha256_hash_matches_the_known_abc_digest() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("installer.exe");
        fs::write(&path, b"abc").unwrap();
        assert_eq!(
            encode_sha256_hex(&sha256_file(&path).unwrap()),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn rejects_untrusted_download_urls_and_unsafe_installer_names() {
        for url in [
            "http://github.com/releases/download/file.exe",
            "https://github.com.evil.example/file.exe",
            "https://github.com@evil.example/file.exe",
            "https://github.com/file.exe\n--output=/tmp/pwned",
            "-o/tmp/pwned",
        ] {
            assert!(validate_release_url(url).is_err(), "accepted {url:?}");
        }
        for name in ["../CliDeck.exe", "-payload.exe", "installer.zip", "CON.exe", "installer.exe "] {
            assert!(installer_file_name(name).is_err(), "accepted {name:?}");
        }
        assert_eq!(installer_file_name("CliDeck-Setup.exe").unwrap(), "CliDeck-Setup.exe");
        assert!(validate_release_url("https://release-assets.githubusercontent.com/download/file.exe").is_ok());
    }

    #[test]
    fn release_parser_requires_valid_checksum_asset_and_approved_links() {
        let release = serde_json::json!({
            "tag_name": "v999.0.0",
            "html_url": "https://github.com/yzgolden86/clideck/releases/tag/v999.0.0",
            "assets": [
                { "name": "CliDeck-Setup.exe", "browser_download_url": "https://github.com/yzgolden86/clideck/releases/download/v999.0.0/CliDeck-Setup.exe", "size": 123456 },
                { "name": "SHA256SUMS.txt", "browser_download_url": "https://objects.githubusercontent.com/download/SHA256SUMS.txt", "size": 100 }
            ]
        });
        let parsed = parse_release_info(&release).unwrap().unwrap();
        assert_eq!(parsed.installer_name.as_deref(), Some("CliDeck-Setup.exe"));
        assert_eq!(parsed.checksums_url.as_deref(), Some("https://objects.githubusercontent.com/download/SHA256SUMS.txt"));

        let missing_sums = serde_json::json!({
            "tag_name": "v999.0.0",
            "html_url": "https://github.com/yzgolden86/clideck/releases/tag/v999.0.0",
            "assets": [{ "name": "CliDeck-Setup.exe", "browser_download_url": "https://github.com/download/setup.exe" }]
        });
        assert!(parse_release_info(&missing_sums).is_err());

        let malicious_html = serde_json::json!({
            "tag_name": "v999.0.0",
            "html_url": "https://github.com.attacker.example/release",
            "assets": []
        });
        assert!(parse_release_info(&malicious_html).is_err());
    }
}
