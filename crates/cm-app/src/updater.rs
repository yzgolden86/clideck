//! Lightweight in-app GitHub Releases update checker & installer downloader.
//! Uses Windows built-in `curl.exe` + `serde_json` with zero extra Cargo dependencies.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::Command;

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
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum UpdateState {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(ReleaseInfo),
    Downloading(ReleaseInfo),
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

    let assets: Vec<(String, String)> = root
        .get("assets")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| {
                    let name = item.get("name")?.as_str()?.to_string();
                    let url = item.get("browser_download_url")?.as_str()?.to_string();
                    Some((name, url))
                })
                .collect()
        })
        .unwrap_or_default();

    let preferred = assets
        .iter()
        .find(|(name, _)| {
            let low = name.to_ascii_lowercase();
            low.ends_with(".exe") && low.contains("setup")
        })
        .or_else(|| {
            assets
                .iter()
                .find(|(name, _)| name.to_ascii_lowercase().ends_with(".exe"))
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
        installer_name: preferred.map(|(n, _)| n.clone()),
        installer_url: preferred.map(|(_, u)| u.clone()),
    }))
}

pub fn download_installer(info: &ReleaseInfo) -> Result<PathBuf, String> {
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

    let output = hidden_command("curl.exe")
        .args([
            "-fSL",
            "-H",
            "User-Agent: CliDeck",
            "--max-time",
            "180",
            "-o",
        ])
        .arg(&dest)
        .arg(url)
        .output()
        .map_err(|e| format!("下载安装包失败：{e}"))?;

    if !output.status.success() {
        let _ = std::fs::remove_file(&dest);
        return Err("下载安装包失败，请检查网络或前往 GitHub 手动下载".into());
    }
    let meta = std::fs::metadata(&dest).map_err(|e| format!("读取下载文件失败：{e}"))?;
    if meta.len() < 100_000 {
        let _ = std::fs::remove_file(&dest);
        return Err("下载的安装包不完整，请重试".into());
    }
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
}
