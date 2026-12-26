//! Native Windows clipboard image/file capture, DIB-to-PNG normalization,
//! automatic cache pruning, and shell/agent-aware terminal path formatting.
use cm_core::presets::find_preset;
use cm_pty::shell::{parse_wsl_unc_path, windows_path_to_wsl};
use image::{DynamicImage, ImageDecoder, ImageFormat};
use std::{
    fs,
    io::Cursor,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const MAX_PNG_BYTES: usize = 20 * 1024 * 1024;
const MAX_PIXELS: u64 = 40_000_000;
const MAX_NATIVE_BYTES: usize = MAX_PIXELS as usize * 4 + 1024 * 1024;
pub(crate) const MAX_CLIPBOARD_FILES: usize = 50;
pub(crate) const CLIPBOARD_FILE_TTL: Duration = Duration::from_secs(24 * 60 * 60);

static CLIPBOARD_SEQ: AtomicU32 = AtomicU32::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TerminalShellKind {
    PowerShell,
    Cmd,
    GitBash,
    Wsl,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ImagePasteStyle {
    /// Plain path (Claude Code, Codex, Herdr, plain shell, default).
    Path,
    /// `@<path>` attachment reference (OpenCode, Kimi, Qwen, or a legacy Gemini title).
    AtPath,
    /// `/add <path>` command (Aider).
    AiderAdd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ClipboardProbe {
    Files(Vec<PathBuf>),
    Text,
    Image,
    Empty,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct SavedClipboardImage {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
}

pub(crate) fn detect_shell_kind(exe: &str) -> TerminalShellKind {
    let name = Path::new(exe)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(exe)
        .to_ascii_lowercase();
    if name.contains("wsl") {
        TerminalShellKind::Wsl
    } else if name.contains("bash") || name == "sh" || name == "sh.exe" || name.contains("zsh") {
        TerminalShellKind::GitBash
    } else if name == "cmd" || name == "cmd.exe" {
        TerminalShellKind::Cmd
    } else {
        TerminalShellKind::PowerShell
    }
}

pub(crate) fn detect_image_paste_style(
    cli_tool: &str,
    terminal_title: Option<&str>,
) -> ImagePasteStyle {
    for candidate in [Some(cli_tool), terminal_title].into_iter().flatten() {
        let trimmed = candidate.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(preset) = find_preset(trimmed) {
            return match preset.id {
                "opencode" | "kimi" | "qwen" => ImagePasteStyle::AtPath,
                _ => ImagePasteStyle::Path,
            };
        }
        let lower = trimmed.to_ascii_lowercase();
        if lower.contains("aider") {
            return ImagePasteStyle::AiderAdd;
        }
        if lower.contains("gemini")
            || lower.contains("opencode")
            || lower.contains("kimi")
            || lower.contains("qwen")
        {
            return ImagePasteStyle::AtPath;
        }
    }
    ImagePasteStyle::Path
}

pub(crate) fn is_image_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "apng" | "jpg" | "jpeg" | "jfif" | "gif" | "webp" | "bmp" | "dib" | "tif"
                    | "tiff" | "ico"
            )
        })
}

/// Format local file/image paths cleanly for pasting into an interactive terminal or AI CLI.
///
/// Paths without spaces or shell metacharacters are intentionally left unquoted on Windows
/// PowerShell/CMD so Claude Code and Codex recognize bracketed-pasted image paths directly.
pub(crate) fn format_paths_for_terminal(
    paths: &[PathBuf],
    shell: TerminalShellKind,
    image_style: ImagePasteStyle,
    as_image_attachment: bool,
) -> String {
    let formatted: Vec<String> = paths
        .iter()
        .filter_map(|p| {
            let raw = p.to_string_lossy().trim().to_string();
            if raw.is_empty() {
                return None;
            }
            Some(format_single_path(&raw, shell))
        })
        .collect();
    if formatted.is_empty() {
        return String::new();
    }
    if as_image_attachment {
        match image_style {
            ImagePasteStyle::AtPath => {
                return formatted
                    .into_iter()
                    .map(|p| format!("@{p}"))
                    .collect::<Vec<_>>()
                    .join(" ");
            }
            ImagePasteStyle::AiderAdd => {
                return format!("/add {}", formatted.join(" "));
            }
            ImagePasteStyle::Path => {}
        }
    }
    formatted.join(" ")
}

fn format_single_path(raw: &str, shell: TerminalShellKind) -> String {
    let normalized = match shell {
        TerminalShellKind::Wsl => {
            if let Some((_, linux_path)) = parse_wsl_unc_path(raw) {
                linux_path
            } else if let Some(wsl_path) = windows_path_to_wsl(raw) {
                wsl_path
            } else {
                raw.replace('\\', "/")
            }
        }
        TerminalShellKind::GitBash => {
            if raw.len() >= 3
                && raw.as_bytes()[0].is_ascii_alphabetic()
                && raw.as_bytes()[1] == b':'
                && matches!(raw.as_bytes()[2], b'\\' | b'/')
            {
                raw.replace('\\', "/")
            } else {
                raw.to_string()
            }
        }
        TerminalShellKind::PowerShell | TerminalShellKind::Cmd => raw.to_string(),
    };

    if !needs_shell_quoting(&normalized, shell) {
        return normalized;
    }

    match shell {
        TerminalShellKind::Cmd => format!("\"{}\"", normalized.replace('"', "\"\"")),
        TerminalShellKind::PowerShell => format!("'{}'", normalized.replace('\'', "''")),
        TerminalShellKind::GitBash | TerminalShellKind::Wsl => {
            format!("'{}'", normalized.replace('\'', "'\\''"))
        }
    }
}

fn needs_shell_quoting(path: &str, shell: TerminalShellKind) -> bool {
    if path.is_empty() {
        return true;
    }
    path.chars().any(|ch| {
        if ch.is_whitespace() {
            return true;
        }
        if matches!(shell, TerminalShellKind::GitBash | TerminalShellKind::Wsl) && ch == '\\' {
            return true;
        }
        matches!(
            ch,
            '\'' | '"'
                | '&'
                | '|'
                | '<'
                | '>'
                | '('
                | ')'
                | ';'
                | '$'
                | '`'
                | '*'
                | '?'
                | '#'
                | '%'
                | '^'
                | '!'
                | '{'
                | '}'
                | '['
                | ']'
                | ','
                | '='
        )
    })
}

fn validate_dimensions(width: u32, height: u32) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("剪贴板图片尺寸无效".into());
    }
    if u64::from(width) * u64::from(height) > MAX_PIXELS {
        return Err("剪贴板图片分辨率超过限制（最大 4000 万像素）".into());
    }
    Ok(())
}

/// Convert RGBA pixels into a Windows CF_DIB bitmap with bottom-up BGRA rows.
pub(crate) fn rgba_to_cf_dib(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    let invalid = || "图片像素数据或尺寸无效".to_string();
    if width == 0 || height == 0 {
        return Err(invalid());
    }
    let pixel_count = u64::from(width)
        .checked_mul(u64::from(height))
        .filter(|count| *count <= MAX_PIXELS)
        .ok_or_else(invalid)?;
    let byte_count = usize::try_from(pixel_count)
        .ok()
        .and_then(|count| count.checked_mul(4))
        .ok_or_else(invalid)?;
    if rgba.len() != byte_count {
        return Err(invalid());
    }

    let image_size = u32::try_from(byte_count).map_err(|_| invalid())?;
    let row_bytes = usize::try_from(width)
        .ok()
        .and_then(|value| value.checked_mul(4))
        .ok_or_else(invalid)?;
    let mut dib = Vec::with_capacity(40 + byte_count);
    dib.extend_from_slice(&40u32.to_le_bytes());
    dib.extend_from_slice(&(width as i32).to_le_bytes());
    dib.extend_from_slice(&(height as i32).to_le_bytes());
    dib.extend_from_slice(&1u16.to_le_bytes());
    dib.extend_from_slice(&32u16.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&image_size.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0i32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());
    dib.extend_from_slice(&0u32.to_le_bytes());

    for y in (0..height as usize).rev() {
        let row_start = y.checked_mul(row_bytes).ok_or_else(invalid)?;
        let row = &rgba[row_start..row_start + row_bytes];
        for pixel in row.chunks_exact(4) {
            dib.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
        }
    }
    Ok(dib)
}

/// Decode an image and publish both its PNG representation and a CF_DIB bitmap on Windows.
pub(crate) fn copy_image_file_to_clipboard(path: &Path) -> Result<(), String> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|error| format!("无法打开图片：{error}"))?
        .with_guessed_format()
        .map_err(|error| format!("无法识别图片格式：{error}"))?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(32_768);
    limits.max_image_height = Some(32_768);
    limits.max_alloc = Some(MAX_PIXELS * 8);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|error| format!("无法解码图片：{error}"))?;
    let (width, height) = decoder.dimensions();
    validate_dimensions(width, height)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(32_768);
    limits.max_image_height = Some(32_768);
    limits.max_alloc = Some(MAX_PIXELS * 8);
    decoder.set_limits(limits).map_err(|error| format!("图片超过解码资源限制：{error}"))?;
    let image = DynamicImage::from_decoder(decoder).map_err(|error| format!("无法解码图片：{error}"))?;
    let rgba = image.to_rgba8();
    let dib = rgba_to_cf_dib(rgba.width(), rgba.height(), rgba.as_raw())?;

    let png_bytes = if path
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("png"))
        && fs::metadata(path).is_ok_and(|metadata| metadata.len() <= MAX_PNG_BYTES as u64)
    {
        fs::read(path).map_err(|error| format!("无法读取 PNG 文件：{error}"))?
    } else {
        let mut output = Cursor::new(Vec::new());
        image
            .write_to(&mut output, ImageFormat::Png)
            .map_err(|error| format!("PNG 编码失败：{error}"))?;
        output.into_inner()
    };

    win::copy_image_formats_to_clipboard(&png_bytes, &dib)
}

/// Convert packed Windows `CF_DIB` / `CF_DIBV5` bytes into a full BMP byte stream,
/// preserving explicit pixel offsets and 32-bit BI_RGB alpha masks used by screenshot tools.
pub(super) fn dib_to_bmp(dib: &[u8]) -> Result<Vec<u8>, String> {
    let invalid = || "无法解析剪贴板位图格式".to_string();
    let u32_at = |offset: usize| -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            dib.get(offset..offset + 4)
                .ok_or_else(invalid)?
                .try_into()
                .unwrap(),
        ))
    };
    let u16_at = |offset: usize| -> Result<u16, String> {
        Ok(u16::from_le_bytes(
            dib.get(offset..offset + 2)
                .ok_or_else(invalid)?
                .try_into()
                .unwrap(),
        ))
    };

    let header = u32_at(0)? as usize;
    if !matches!(header, 12 | 40 | 52 | 56 | 108 | 124) || dib.len() < header {
        return Err(invalid());
    }

    let (bits, colors, masks, palette_bytes) = if header == 12 {
        validate_dimensions(u32::from(u16_at(4)?), u32::from(u16_at(6)?))?;
        (u16_at(10)?, 0, 0, 3)
    } else {
        let width = u32_at(4)? as i32;
        let height = u32_at(8)? as i32;
        if width <= 0 {
            return Err(invalid());
        }
        validate_dimensions(width as u32, height.unsigned_abs())?;
        let compression = u32_at(16)?;
        let masks = if header == 40 {
            match compression {
                3 => 12,
                6 => 16,
                _ => 0,
            }
        } else {
            0
        };
        (u16_at(14)?, u32_at(32)? as usize, masks, 4)
    };

    if !matches!(bits, 1 | 4 | 8 | 16 | 24 | 32) {
        return Err(invalid());
    }
    let colors = if colors == 0 && bits <= 8 {
        1usize << bits
    } else {
        colors
    };

    let mut offset = header
        .checked_add(masks)
        .and_then(|n| {
            colors
                .checked_mul(palette_bytes)
                .and_then(|p| n.checked_add(p))
        })
        .ok_or_else(invalid)?;

    if header == 124 && u32_at(112)? as usize == offset {
        offset = offset
            .checked_add(u32_at(116)? as usize)
            .ok_or_else(invalid)?;
    }
    if offset >= dib.len() {
        return Err(invalid());
    }

    let size = u32::try_from(dib.len() + 14).map_err(|_| invalid())?;
    let mut bmp = Vec::with_capacity(size as usize);
    bmp.extend_from_slice(b"BM");
    bmp.extend_from_slice(&size.to_le_bytes());
    bmp.extend_from_slice(&[0; 4]);
    bmp.extend_from_slice(&((offset + 14) as u32).to_le_bytes());
    bmp.extend_from_slice(dib);

    // Preserve transparency for 32-bit BI_RGB DIBV4/V5 bitmaps that carry an alpha bitmask.
    if header >= 108 && bits == 32 && u32_at(16)? == 0 && u32_at(52)? == 0xff00_0000 {
        bmp[30..34].copy_from_slice(&3u32.to_le_bytes());
        if [40, 44, 48]
            .iter()
            .all(|off| u32_at(*off).ok() == Some(0))
        {
            for (off, mask) in [(40, 0x00ff_0000u32), (44, 0x0000_ff00), (48, 0x0000_00ff)] {
                bmp[14 + off..18 + off].copy_from_slice(&mask.to_le_bytes());
            }
        }
    }

    Ok(bmp)
}

pub(super) fn decode_clipboard_bytes(bytes: &[u8], is_dib: bool) -> Result<DynamicImage, String> {
    if bytes.is_empty() || bytes.len() > MAX_NATIVE_BYTES {
        return Err("剪贴板图片过大".into());
    }
    if is_dib {
        let bmp = dib_to_bmp(bytes)?;
        let decoder = image::codecs::bmp::BmpDecoder::new(Cursor::new(bmp))
            .map_err(|_| "无法解码剪贴板位图".to_string())?;
        let (width, height) = decoder.dimensions();
        validate_dimensions(width, height)?;
        return DynamicImage::from_decoder(decoder).map_err(|_| "无法解码剪贴板位图".to_string());
    }
    let mut decoder = image::ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|_| "不支持的剪贴板图片格式".to_string())?
        .into_decoder()
        .map_err(|_| "不支持的剪贴板图片格式".to_string())?;
    let (width, height) = decoder.dimensions();
    validate_dimensions(width, height)?;
    let orientation = decoder
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img =
        DynamicImage::from_decoder(decoder).map_err(|_| "无法解码剪贴板图片".to_string())?;
    img.apply_orientation(orientation);
    Ok(img)
}

pub(super) fn encode_standardized_png(
    mut img: DynamicImage,
) -> Result<(Vec<u8>, u32, u32), String> {
    validate_dimensions(img.width(), img.height())?;
    for _ in 0..5 {
        let mut buf = Cursor::new(Vec::new());
        img.write_to(&mut buf, ImageFormat::Png)
            .map_err(|_| "PNG 编码失败".to_string())?;
        let bytes = buf.into_inner();
        if bytes.len() <= MAX_PNG_BYTES {
            return Ok((bytes, img.width(), img.height()));
        }
        let scale = (MAX_PNG_BYTES as f64 / bytes.len() as f64).sqrt() * 0.9;
        let next_w = ((f64::from(img.width()) * scale) as u32).max(1);
        let next_h = ((f64::from(img.height()) * scale) as u32).max(1);
        img = img.resize(next_w, next_h, image::imageops::FilterType::Lanczos3);
    }
    Err("剪贴板图片超过 20 MB 限制".into())
}

pub(super) fn save_png_attachment(
    dir: &Path,
    png_bytes: &[u8],
    width: u32,
    height: u32,
) -> Result<SavedClipboardImage, String> {
    fs::create_dir_all(dir).map_err(|e| format!("无法创建截图缓存目录：{e}"))?;
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let seq = CLIPBOARD_SEQ.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let path = dir.join(format!("clip-{secs}-{pid}-{seq}.png"));
    fs::write(&path, png_bytes).map_err(|e| format!("写入截图文件失败：{e}"))?;
    prune_clipboard_dir(dir, MAX_CLIPBOARD_FILES, CLIPBOARD_FILE_TTL);
    Ok(SavedClipboardImage {
        path,
        width,
        height,
    })
}

/// Keep clipboard screenshot cache tiny so long-running sessions never bloat disk space.
pub(crate) fn prune_clipboard_dir(dir: &Path, max_files: usize, ttl: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    let mut kept: Vec<(SystemTime, PathBuf)> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !name.starts_with("clip-") || !name.ends_with(".png") {
            continue;
        }
        let modified = entry
            .metadata()
            .ok()
            .and_then(|m| m.modified().ok())
            .unwrap_or(UNIX_EPOCH);
        let expired = now
            .duration_since(modified)
            .is_ok_and(|age| age > ttl);
        if expired {
            let _ = fs::remove_file(&path);
        } else {
            kept.push((modified, path));
        }
    }
    kept.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.file_name().cmp(&b.1.file_name())));
    let mut retained_bytes = 0u64;
    let mut remove = Vec::new();
    for (index, (_, path)) in kept.iter().enumerate() {
        let file_size = fs::metadata(path).map(|metadata| metadata.len()).unwrap_or(0);
        if index >= max_files || retained_bytes.saturating_add(file_size) > 100 * 1024 * 1024 {
            remove.push(path.clone());
        } else {
            retained_bytes = retained_bytes.saturating_add(file_size);
        }
    }
    for stale in remove {
            let _ = fs::remove_file(stale);
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::{ffi::c_void, os::windows::ffi::OsStringExt, sync::LazyLock};

    const CF_BITMAP: u32 = 2;
    const CF_DIB: u32 = 8;
    const CF_UNICODETEXT: u32 = 13;
    const CF_HDROP: u32 = 15;
    const CF_DIBV5: u32 = 17;
    const DRAGDROP_GET_FILES_COUNT: u32 = 0xFFFF_FFFF;
    const GMEM_MOVEABLE: u32 = 0x0002;

    #[link(name = "user32")]
    unsafe extern "system" {
        fn OpenClipboard(hwnd_new_owner: isize) -> i32;
        fn CloseClipboard() -> i32;
        fn EmptyClipboard() -> i32;
        fn SetClipboardData(u_format: u32, h_mem: *mut c_void) -> *mut c_void;
        fn IsClipboardFormatAvailable(format: u32) -> i32;
        fn GetClipboardData(u_format: u32) -> *mut c_void;
        fn GetClipboardSequenceNumber() -> u32;
        fn RegisterClipboardFormatW(lpsz_format: *const u16) -> u32;
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GlobalSize(h_mem: *mut c_void) -> usize;
        fn GlobalAlloc(u_flags: u32, dw_bytes: usize) -> *mut c_void;
        fn GlobalFree(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalLock(h_mem: *mut c_void) -> *mut c_void;
        fn GlobalUnlock(h_mem: *mut c_void) -> i32;
    }

    #[link(name = "shell32")]
    unsafe extern "system" {
        fn DragQueryFileW(hdrop: *mut c_void, i_file: u32, lpsz_file: *mut u16, cch: u32) -> u32;
    }

    fn register_format(name: &str) -> u32 {
        let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
        unsafe { RegisterClipboardFormatW(wide.as_ptr()) }
    }

    static FMT_PNG: LazyLock<u32> = LazyLock::new(|| register_format("PNG"));
    static FMT_JFIF: LazyLock<u32> = LazyLock::new(|| register_format("JFIF"));
    static FMT_GIF: LazyLock<u32> = LazyLock::new(|| register_format("GIF"));

    struct ClipboardGuard;
    impl Drop for ClipboardGuard {
        fn drop(&mut self) {
            unsafe {
                CloseClipboard();
            }
        }
    }

    fn open_clipboard_retry(attempts: usize) -> Result<ClipboardGuard, String> {
        for attempt in 0..attempts {
            if unsafe { OpenClipboard(0) } != 0 {
                return Ok(ClipboardGuard);
            }
            if attempt + 1 < attempts {
                std::thread::sleep(Duration::from_millis(18));
            }
        }
        Err("剪贴板正被其他程序占用，请稍后重试".into())
    }

    fn set_clipboard_bytes(format: u32, bytes: &[u8]) -> Result<(), String> {
        if format == 0 || bytes.is_empty() {
            return Err("无法注册或写入图片剪贴板格式".into());
        }
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len()) };
        if handle.is_null() {
            return Err("无法分配图片剪贴板内存".into());
        }
        let destination = unsafe { GlobalLock(handle) };
        if destination.is_null() {
            unsafe {
                GlobalFree(handle);
            }
            return Err("无法锁定图片剪贴板内存".into());
        }
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), destination.cast::<u8>(), bytes.len());
            GlobalUnlock(handle);
        }
        if unsafe { SetClipboardData(format, handle) }.is_null() {
            unsafe {
                GlobalFree(handle);
            }
            return Err("无法写入图片剪贴板".into());
        }
        Ok(())
    }

    pub(crate) fn copy_image_formats_to_clipboard(png: &[u8], dib: &[u8]) -> Result<(), String> {
        let _guard = open_clipboard_retry(5)?;
        if unsafe { EmptyClipboard() } == 0 {
            return Err("无法清空系统剪贴板".into());
        }
        set_clipboard_bytes(*FMT_PNG, png)?;
        set_clipboard_bytes(CF_DIB, dib)
    }

    fn has_any_image_format() -> bool {
        let candidates = [*FMT_PNG, CF_DIBV5, CF_DIB, CF_BITMAP, *FMT_JFIF, *FMT_GIF];
        candidates
            .into_iter()
            .any(|fmt| fmt != 0 && unsafe { IsClipboardFormatAvailable(fmt) } != 0)
    }

    fn has_non_empty_unicode_text() -> bool {
        if unsafe { IsClipboardFormatAvailable(CF_UNICODETEXT) } == 0 {
            return false;
        }
        let handle = unsafe { GetClipboardData(CF_UNICODETEXT) };
        if handle.is_null() {
            return false;
        }
        let size = unsafe { GlobalSize(handle) };
        if size < 2 {
            return false;
        }
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            return false;
        }
        let first_unit = unsafe { *(ptr as *const u16) };
        unsafe {
            GlobalUnlock(handle);
        }
        first_unit != 0
    }

    fn read_hdrop_paths() -> Vec<PathBuf> {
        if unsafe { IsClipboardFormatAvailable(CF_HDROP) } == 0 {
            return Vec::new();
        }
        let handle = unsafe { GetClipboardData(CF_HDROP) };
        if handle.is_null() {
            return Vec::new();
        }
        let count = unsafe {
            DragQueryFileW(handle, DRAGDROP_GET_FILES_COUNT, std::ptr::null_mut(), 0)
        };
        let mut paths = Vec::with_capacity((count as usize).min(64));
        for index in 0..count.min(64) {
            let len = unsafe { DragQueryFileW(handle, index, std::ptr::null_mut(), 0) } as usize;
            if len == 0 {
                continue;
            }
            let mut buf = vec![0u16; len + 1];
            let copied = unsafe { DragQueryFileW(handle, index, buf.as_mut_ptr(), (len + 1) as u32) };
            if copied == 0 {
                continue;
            }
            let os = std::ffi::OsString::from_wide(&buf[..copied as usize]);
            if !os.is_empty() {
                paths.push(PathBuf::from(os));
            }
        }
        paths
    }

    fn copy_clipboard_bytes(format: u32) -> Result<Vec<u8>, String> {
        let handle = unsafe { GetClipboardData(format) };
        if handle.is_null() {
            return Err("无法读取剪贴板图片数据".into());
        }
        let size = unsafe { GlobalSize(handle) };
        if size == 0 || size > MAX_NATIVE_BYTES {
            return Err("剪贴板图片过大".into());
        }
        let ptr = unsafe { GlobalLock(handle) };
        if ptr.is_null() {
            return Err("无法锁定剪贴板内存".into());
        }
        let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), size).to_vec() };
        unsafe {
            GlobalUnlock(handle);
        }
        Ok(bytes)
    }

    pub(crate) fn probe_clipboard(image_first: bool) -> ClipboardProbe {
        let Ok(_guard) = open_clipboard_retry(2) else {
            return ClipboardProbe::Empty;
        };
        if image_first {
            if has_any_image_format() {
                return ClipboardProbe::Image;
            }
            let files = read_hdrop_paths();
            if !files.is_empty() && files.iter().all(|p| is_image_path(p)) {
                return ClipboardProbe::Files(files);
            }
            return ClipboardProbe::Empty;
        }

        let files = read_hdrop_paths();
        if !files.is_empty() {
            return ClipboardProbe::Files(files);
        }
        if has_non_empty_unicode_text() {
            return ClipboardProbe::Text;
        }
        if has_any_image_format() {
            return ClipboardProbe::Image;
        }
        ClipboardProbe::Empty
    }

    pub(crate) fn capture_clipboard_image_to_png(dir: &Path) -> Result<SavedClipboardImage, String> {
        let guard = open_clipboard_retry(5)?;
        let mut seq = unsafe { GetClipboardSequenceNumber() };
        // Windows automatically synthesizes CF_DIB from CF_BITMAP when requested.
        let available: Vec<(u32, bool)> = [
            (*FMT_PNG, false),
            (CF_DIBV5, true),
            (CF_DIB, true),
            (*FMT_JFIF, false),
            (*FMT_GIF, false),
        ]
        .into_iter()
        .filter(|(fmt, _)| *fmt != 0 && unsafe { IsClipboardFormatAvailable(*fmt) } != 0)
        .collect();
        drop(guard);

        if available.is_empty() {
            return Err("剪贴板中没有可用的图片".into());
        }

        let mut first_error = None;
        for (format, is_dib) in available {
            let bytes_res = (|| {
                let _guard = open_clipboard_retry(5)?;
                if unsafe { GetClipboardSequenceNumber() } != seq {
                    return Err("剪贴板内容在读取过程中发生变化，请重试".into());
                }
                let data = copy_clipboard_bytes(format)?;
                seq = unsafe { GetClipboardSequenceNumber() };
                Ok(data)
            })();
            match bytes_res.and_then(|bytes| decode_clipboard_bytes(&bytes, is_dib)) {
                Ok(img) => {
                    let (png, width, height) = encode_standardized_png(img)?;
                    return save_png_attachment(dir, &png, width, height);
                }
                Err(err) => {
                    first_error.get_or_insert(err);
                }
            }
        }
        Err(first_error.unwrap_or_else(|| "无法解析剪贴板中的图片".into()))
    }
}

#[cfg(not(windows))]
mod win {
    use super::*;

    pub(crate) fn probe_clipboard(_image_first: bool) -> ClipboardProbe {
        ClipboardProbe::Empty
    }

    pub(crate) fn capture_clipboard_image_to_png(_dir: &Path) -> Result<SavedClipboardImage, String> {
        Err("当前平台暂不支持原生剪贴板图片粘贴".into())
    }

    pub(crate) fn copy_image_formats_to_clipboard(_png: &[u8], _dib: &[u8]) -> Result<(), String> {
        Err("当前平台暂不支持复制图片到系统剪贴板".into())
    }
}

pub(super) use win::{capture_clipboard_image_to_png, probe_clipboard};

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded_sample(format: ImageFormat) -> Vec<u8> {
        let img = DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(
            4,
            3,
            image::Rgba([24, 160, 128, 255]),
        ));
        let mut out = Cursor::new(Vec::new());
        img.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn dib_to_bmp_handles_v4_v5_alpha_and_rejects_malformed_headers() {
        let bmp = encoded_sample(ImageFormat::Bmp);
        let mut dib = bmp[14..].to_vec();
        assert_eq!(u32::from_le_bytes(dib[..4].try_into().unwrap()), 108);
        dib.splice(108..108, [0u8; 16]);
        dib[..4].copy_from_slice(&124u32.to_le_bytes());

        for compression in [3u32, 0] {
            dib[16..20].copy_from_slice(&compression.to_le_bytes());
            let decoded = decode_clipboard_bytes(&dib, true).unwrap();
            assert_eq!((decoded.width(), decoded.height()), (4, 3));
            assert_eq!(decoded.to_rgba8().get_pixel(0, 0).0, [24, 160, 128, 255]);
        }

        assert!(decode_clipboard_bytes(&dib[..60], true).is_err());
        dib[32..36].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode_clipboard_bytes(&dib, true).is_err());
    }

    #[test]
    fn decode_and_encode_png_roundtrips_and_enforces_pixel_cap() {
        for format in [ImageFormat::Png, ImageFormat::Bmp] {
            let bytes = encoded_sample(format);
            let input = if format == ImageFormat::Bmp {
                &bytes[14..]
            } else {
                &bytes[..]
            };
            let decoded = decode_clipboard_bytes(input, format == ImageFormat::Bmp).unwrap();
            let (png, w, h) = encode_standardized_png(decoded).unwrap();
            assert_eq!((w, h), (4, 3));
            assert_eq!(image::guess_format(&png).unwrap(), ImageFormat::Png);
        }

        assert!(validate_dimensions(8000, 5000).is_ok());
        assert!(validate_dimensions(8000, 5001).is_err());
    }

    #[test]
    fn rgba_to_cf_dib_builds_bottom_up_bgra_bitmap_header() {
        let rgba = [
            255, 0, 0, 1, 0, 255, 0, 2,
            0, 0, 255, 3, 255, 255, 255, 4,
        ];
        let dib = rgba_to_cf_dib(2, 2, &rgba).unwrap();
        assert_eq!(dib.len(), 56);
        assert_eq!(u32::from_le_bytes(dib[0..4].try_into().unwrap()), 40);
        assert_eq!(i32::from_le_bytes(dib[4..8].try_into().unwrap()), 2);
        assert_eq!(i32::from_le_bytes(dib[8..12].try_into().unwrap()), 2);
        assert_eq!(u16::from_le_bytes(dib[12..14].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(dib[14..16].try_into().unwrap()), 32);
        assert_eq!(u32::from_le_bytes(dib[16..20].try_into().unwrap()), 0);
        assert_eq!(u32::from_le_bytes(dib[20..24].try_into().unwrap()), 16);
        assert_eq!(&dib[40..], &[255, 0, 0, 3, 255, 255, 255, 4, 0, 0, 255, 1, 0, 255, 0, 2]);
        assert!(rgba_to_cf_dib(0, 1, &[]).is_err());
        assert!(rgba_to_cf_dib(2, 1, &[0; 4]).is_err());
    }

    #[test]
    fn format_paths_keeps_clean_windows_paths_unquoted_and_quotes_spaces() {
        let clean = vec![PathBuf::from(
            r"C:\Users\80470\.clideck\clipboard\clip-123.png",
        )];
        assert_eq!(
            format_paths_for_terminal(
                &clean,
                TerminalShellKind::PowerShell,
                ImagePasteStyle::Path,
                true,
            ),
            r"C:\Users\80470\.clideck\clipboard\clip-123.png"
        );

        let spaced = vec![PathBuf::from(r"C:\Users\John Doe\My Shots\bug 1.png")];
        assert_eq!(
            format_paths_for_terminal(
                &spaced,
                TerminalShellKind::PowerShell,
                ImagePasteStyle::Path,
                true,
            ),
            r"'C:\Users\John Doe\My Shots\bug 1.png'"
        );
        assert_eq!(
            format_paths_for_terminal(
                &spaced,
                TerminalShellKind::Cmd,
                ImagePasteStyle::Path,
                true,
            ),
            r#""C:\Users\John Doe\My Shots\bug 1.png""#
        );
    }

    #[test]
    fn format_paths_handles_wsl_gitbash_and_agent_prefixes() {
        let img = vec![PathBuf::from(r"C:\Users\80470\.clideck\clipboard\clip-1.png")];
        assert_eq!(
            format_paths_for_terminal(&img, TerminalShellKind::Wsl, ImagePasteStyle::Path, true),
            "/mnt/c/Users/80470/.clideck/clipboard/clip-1.png"
        );
        assert_eq!(
            format_paths_for_terminal(
                &img,
                TerminalShellKind::GitBash,
                ImagePasteStyle::Path,
                true,
            ),
            "C:/Users/80470/.clideck/clipboard/clip-1.png"
        );
        assert_eq!(
            format_paths_for_terminal(
                &img,
                TerminalShellKind::PowerShell,
                ImagePasteStyle::AtPath,
                true,
            ),
            r"@C:\Users\80470\.clideck\clipboard\clip-1.png"
        );
        assert_eq!(
            format_paths_for_terminal(
                &img,
                TerminalShellKind::PowerShell,
                ImagePasteStyle::AiderAdd,
                true,
            ),
            r"/add C:\Users\80470\.clideck\clipboard\clip-1.png"
        );
        assert_eq!(
            detect_image_paste_style("opencode", None),
            ImagePasteStyle::AtPath
        );
        assert_eq!(
            detect_image_paste_style("codex", None),
            ImagePasteStyle::Path
        );
        assert_eq!(
            detect_image_paste_style("", Some("Claude Code")),
            ImagePasteStyle::Path
        );
        assert_eq!(
            detect_image_paste_style("", Some("opencode")),
            ImagePasteStyle::AtPath
        );
    }

    #[test]
    fn prune_clipboard_dir_caps_count_and_keeps_unrelated_files() {
        let dir = tempfile::tempdir().unwrap();
        let keep_note = dir.path().join("README.txt");
        fs::write(&keep_note, "keep").unwrap();
        for idx in 0..8 {
            let p = dir.path().join(format!("clip-1000-1-{idx}.png"));
            fs::write(&p, [1u8, 2, 3]).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        prune_clipboard_dir(dir.path(), 3, Duration::from_secs(3600));
        let remaining_clips = fs::read_dir(dir.path())
            .unwrap()
            .flatten()
            .filter(|e| {
                e.file_name()
                    .to_str()
                    .is_some_and(|n| n.starts_with("clip-") && n.ends_with(".png"))
            })
            .count();
        assert_eq!(remaining_clips, 3);
        assert!(keep_note.exists());
    }
}
