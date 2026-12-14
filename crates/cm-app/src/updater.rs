//! Lightweight in-app GitHub Releases update checker & installer downloader.
//! Uses Windows built-in `curl.exe` + `serde_json` with zero extra Cargo dependencies.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::time::{Duration, Instant};

pub const GITHUB_REPO: &str = "yzgolden86/clideck";
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");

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

fn hidden_command(program: &str) -> Command {
    let mut cmd = Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn check_latest_release() -> Result<Option<ReleaseInfo>, String> {
    let url = format!("https://api.github.com/repos/{GITHUB_REPO}/releases/latest");
    let output = hidden_command("curl.exe")
        .args([
            "-sSL",
            "-H",
            "Accept: application/vnd.github+json",
            "-H",
            "User-Agent: CliDeck",
            "--max-time",
            "12",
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
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| format!("https://github.com/{GITHUB_REPO}/releases"));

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
    let name = info
        .installer_name
        .as_deref()
        .unwrap_or("CliDeck-Setup.exe");

    let dir = std::env::temp_dir().join("CliDeck-Update");
    std::fs::create_dir_all(&dir).map_err(|e| format!("创建临时下载目录失败：{e}"))?;
    let dest = dir.join(name);
    let _ = std::fs::remove_file(&dest);

    let total_bytes = info.installer_size;
    let _ = progress_tx.try_send(DownloadProgress {
        downloaded_bytes: 0,
        total_bytes,
        speed_bps: 0,
    });

    let mut child = hidden_command("curl.exe")
        .args([
            "-fSL",
            "-H",
            "User-Agent: CliDeck",
            "--max-time",
            "300",
            "-o",
        ])
        .arg(&dest)
        .arg(url)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("启动下载进程失败：{e}"))?;

    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&dest);
            return Err("已取消下载更新".into());
        }
        let downloaded = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        let elapsed_ms = started.elapsed().as_millis().max(1) as u64;
        let speed_bps = downloaded.saturating_mul(1000) / elapsed_ms;
        let _ = progress_tx.try_send(DownloadProgress {
            downloaded_bytes: downloaded,
            total_bytes,
            speed_bps,
        });
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => std::thread::sleep(Duration::from_millis(80)),
            Err(e) => {
                let _ = child.kill();
                let _ = std::fs::remove_file(&dest);
                return Err(format!("监控下载状态失败：{e}"));
            }
        }
    };

    if !status.success() {
        let _ = std::fs::remove_file(&dest);
        return Err("下载安装包失败，请检查网络或前往 GitHub 手动下载".into());
    }
    let meta = std::fs::metadata(&dest).map_err(|e| format!("读取下载文件失败：{e}"))?;
    if meta.len() < 100_000 {
        let _ = std::fs::remove_file(&dest);
        return Err("下载的安装包不完整，请重试".into());
    }
    let _ = progress_tx.try_send(DownloadProgress {
        downloaded_bytes: meta.len(),
        total_bytes: total_bytes.or(Some(meta.len())),
        speed_bps: 0,
    });
    Ok(dest)
}

pub fn launch_installer(path: &Path) -> Result<(), String> {
    Command::new(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("启动安装程序失败：{e}"))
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
}
