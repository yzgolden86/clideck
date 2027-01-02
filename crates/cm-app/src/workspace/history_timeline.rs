use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::HashSet,
    env,
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const TAIL_BYTES: u64 = 3 * 1024 * 1024;
const CODEX_HEADER_BYTES: usize = 8 * 1024;
const CLAUDE_HEADER_BYTES: usize = 16 * 1024;
const MAX_PROMPT_BYTES: usize = 4096;
const TRUNCATION_MARK: &str = "\n…(已截断)";
const CODEX_BOILERPLATE: &[&str] = &[
    "<environment_context>",
    "<AGENTS.md>",
    "<skills_instructions>",
    "<permissions instructions>",
    "<INSTRUCTIONS>",
    "<collaboration_mode>",
    "<turn_aborted>",
    "<model_switch>",
    "# AGENTS.md",
    "<user_instructions>",
];
const CLAUDE_BOILERPLATE: &[&str] = &[
    "<command-message>",
    "<local-command-stdout>",
    "<local-command-caveat>",
    "<system-reminder>",
    "<task-notification>",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HistoricalTimelineItem {
    pub time_label: String,
    pub title: String,
    pub full_text: String,
    pub source: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HistoricalTimelineResult {
    pub source_label: String,
    pub session_id: Option<String>,
    pub items: Vec<HistoricalTimelineItem>,
    pub truncated: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Codex,
    Claude,
}

struct SessionFile {
    path: PathBuf,
    modified: SystemTime,
    source: Source,
    session_id: Option<String>,
}

fn resolve_home_dir() -> Option<PathBuf> {
    ["USERPROFILE", "HOME"]
        .into_iter()
        .filter_map(env::var_os)
        .find(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub(crate) fn load_recent_history(
    cwd: Option<&Path>,
    cli_tool: &str,
    startup_args: &[String],
    max_items: usize,
) -> Result<HistoricalTimelineResult, String> {
    let home = resolve_home_dir().ok_or("无法确定用户主目录")?;
    load_history_from_home(&home, cwd, cli_tool, startup_args, max_items)
}

/// Discovers the newest unclaimed session/conversation ID for a companion split pane
/// running Codex CLI, Claude Code, or Antigravity CLI in `cwd`.
pub(crate) fn discover_unclaimed_session_id(
    cwd: &Path,
    cli_tool: &str,
    launched_after: Option<SystemTime>,
    claimed_ids: &HashSet<String>,
) -> Option<String> {
    let home = resolve_home_dir()?;
    discover_unclaimed_session_id_from_home(&home, cwd, cli_tool, launched_after, claimed_ids)
}

pub(crate) fn discover_unclaimed_session_id_from_home(
    home: &Path,
    cwd: &Path,
    cli_tool: &str,
    launched_after: Option<SystemTime>,
    claimed_ids: &HashSet<String>,
) -> Option<String> {
    let preset = cm_core::presets::find_preset(cli_tool)?;
    if preset.id.is_empty() {
        return None;
    }
    let min_time = launched_after
        .map(|t| t.checked_sub(Duration::from_secs(10)).unwrap_or(UNIX_EPOCH))
        .or_else(|| SystemTime::now().checked_sub(Duration::from_secs(12 * 3600)));
    let normalized_cwd = normalize_cwd(&cwd.to_string_lossy());
    if normalized_cwd.is_empty() {
        return None;
    }
    match preset.id {
        "codex" => find_unclaimed_codex_session(
            &home.join(".codex/sessions"),
            &normalized_cwd,
            min_time,
            claimed_ids,
        ),
        "claude" => find_unclaimed_claude_session(
            &home.join(".claude/projects"),
            &normalized_cwd,
            min_time,
            claimed_ids,
        ),
        "agy" => {
            let min_epoch = min_time
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_secs() as i64);
            cm_core::workspace_session::discover_agy_conversation_id(
                &home.join(".gemini/antigravity-cli/conversation_summaries.db"),
                cwd,
                min_epoch,
                claimed_ids,
            )
        }
        _ => None,
    }
}

pub(crate) fn extract_resume_session_id(startup_args: &[String]) -> Option<String> {
    let tokens = startup_args
        .iter()
        .flat_map(|arg| arg.split_whitespace())
        .collect::<Vec<_>>();
    let cli_command_index = tokens
        .iter()
        .position(|token| is_agent_cli_command(token));
    for (index, token) in tokens.iter().enumerate() {
        let only_flags_since_cli = cli_command_index.is_some_and(|command_index| {
            index > command_index
                && tokens[command_index + 1..index]
                    .iter()
                    .all(|between| between.starts_with('-'))
        });
        let flag_value = match *token {
            "--resume" | "--session-id" | "--conversation" => {
                tokens.get(index + 1).copied()
            }
            "resume" | "-r" if only_flags_since_cli => tokens.get(index + 1).copied(),
            _ => token
                .strip_prefix("--resume=")
                .or_else(|| token.strip_prefix("--session-id="))
                .or_else(|| token.strip_prefix("--conversation=")),
        };
        if let Some(id) = flag_value
            && !id.is_empty()
            && !id.starts_with('-')
            && !id.eq_ignore_ascii_case("last")
        {
            return Some(id.to_owned());
        }
    }
    None
}

fn is_agent_cli_command(token: &str) -> bool {
    let name = token
        .trim_matches(['"', '\''])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(name.as_str(), "codex" | "claude")
}

pub(crate) fn load_history_from_home(
    home: &Path,
    cwd: Option<&Path>,
    cli_tool: &str,
    startup_args: &[String],
    max_items: usize,
) -> Result<HistoricalTimelineResult, String> {
    let cwd = cwd
        .filter(|path| !path.as_os_str().is_empty())
        .map(|path| normalize_cwd(&path.to_string_lossy()));
    let id = extract_resume_session_id(startup_args);
    if cwd.is_none() && id.is_none() {
        return Err("缺少工作目录或会话 ID，无法匹配历史会话".into());
    }

    let codex = || find_codex_session(&home.join(".codex/sessions"), cwd.as_deref(), id.as_deref());
    let claude = || {
        find_claude_session(&home.join(".claude/projects"), cwd.as_deref(), id.as_deref())
    };
    let tool = cli_tool.to_ascii_lowercase();
    let session = if tool.contains("codex") {
        codex().ok_or("未在 ~/.codex/sessions 中找到匹配的历史会话")?
    } else if tool.contains("claude") {
        claude().ok_or("未在 ~/.claude/projects 中找到匹配的历史会话")?
    } else {
        [codex(), claude()]
            .into_iter()
            .flatten()
            .max_by_key(|file| file.modified)
            .ok_or("未找到匹配的 Codex 或 Claude Code 历史会话")?
    };
    read_history(session, max_items.max(1)).map_err(|error| format!("无法读取历史会话：{error}"))
}

fn normalize_cwd(raw: &str) -> String {
    let path = raw.replace('\\', "/");
    let path = path.strip_prefix("//?/").unwrap_or(&path);
    let path = path.trim_end_matches('/');
    let path = if path.is_empty() { "/" } else { path };
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path.to_owned()
    }
}

fn entries(directory: &Path) -> impl Iterator<Item = fs::DirEntry> {
    fs::read_dir(directory)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
}

fn session_files(directory: &Path, source: Source) -> Vec<SessionFile> {
    entries(directory)
        .filter_map(|entry| {
            let path = entry.path();
            if !path.extension()?.eq_ignore_ascii_case("jsonl")
                || !entry.file_type().ok()?.is_file()
            {
                return None;
            }
            Some(SessionFile {
                path,
                modified: entry.metadata().ok()?.modified().ok()?,
                source,
                session_id: None,
            })
        })
        .collect()
}

fn date_directories(root: &Path, digits: usize) -> Vec<PathBuf> {
    let mut paths: Vec<_> = entries(root)
        .filter(|entry| {
            let name = entry.file_name();
            name.len() == digits
                && name.as_encoded_bytes().iter().all(u8::is_ascii_digit)
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
        })
        .map(|entry| entry.path())
        .collect();
    paths.sort_unstable_by(|left, right| right.cmp(left));
    paths
}

fn read_header(path: &Path, limit: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::with_capacity(limit);
    File::open(path)
        .ok()?
        .take(limit as u64)
        .read_to_end(&mut bytes)
        .ok()?;
    Some(bytes)
}

fn last_complete_payload_field(line: &[u8]) -> Option<usize> {
    let mut bytes = line.iter().copied().enumerate();
    let mut quoted = false;
    let mut depth = 0_usize;
    let mut boundary = None;
    while let Some((offset, byte)) = bytes.next() {
        match byte {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            _ if quoted => continue,
            b'{' | b'[' => depth += 1,
            b'}' | b']' => depth = depth.checked_sub(1)?,
            b',' if depth == 2 => boundary = Some(offset),
            _ => {}
        }
    }
    boundary
}

fn codex_metadata(path: &Path) -> Option<Value> {
    let mut bytes = read_header(path, CODEX_HEADER_BYTES)?;
    if let Some(end) = bytes.iter().position(|byte| *byte == b'\n') {
        bytes.truncate(end);
    }
    let mut record: Value = match serde_json::from_slice(&bytes) {
        Ok(record) => record,
        Err(error) if bytes.len() == CODEX_HEADER_BYTES && error.is_eof() => {
            bytes.truncate(last_complete_payload_field(&bytes)?);
            bytes.extend_from_slice(b"}}");
            serde_json::from_slice(&bytes).ok()?
        }
        Err(_) => return None,
    };
    (record["type"] == "session_meta").then(|| record["payload"].take())
}

fn codex_id(payload: &Value) -> Option<&str> {
    payload["id"]
        .as_str()
        .or_else(|| payload["session_id"].as_str())
}

fn find_codex_session(root: &Path, cwd: Option<&str>, id: Option<&str>) -> Option<SessionFile> {
    let day_limit = if id.is_some() { 365 } else { 14 };
    let days = date_directories(root, 4)
        .into_iter()
        .flat_map(|year| date_directories(&year, 2))
        .flat_map(|month| date_directories(&month, 2))
        .take(day_limit);
    let mut files = session_files(root, Source::Codex);
    for day in days {
        files.extend(session_files(&day, Source::Codex).into_iter().filter(|file| {
            file.path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"rollout-"))
        }));
    }
    files.sort_unstable_by_key(|file| Reverse(file.modified));
    if let Some(id) = id {
        let needle = id.to_ascii_lowercase();
        if let Some(index) = files.iter().position(|file| {
            file.path.file_name().is_some_and(|name| {
                name.to_string_lossy().to_ascii_lowercase().contains(&needle)
            })
        }) {
            let mut file = files.swap_remove(index);
            file.session_id = codex_metadata(&file.path)
                .and_then(|meta| codex_id(&meta).map(str::to_owned))
                .or_else(|| Some(id.to_owned()));
            return Some(file);
        }
    } else {
        files.truncate(40);
    }
    files.into_iter().find_map(|mut file| {
        let meta = codex_metadata(&file.path)?;
        let matches = match id {
            Some(id) => codex_id(&meta)?.eq_ignore_ascii_case(id),
            None => normalize_cwd(meta["cwd"].as_str()?) == cwd?,
        };
        if matches {
            file.session_id = codex_id(&meta).map(str::to_owned);
            Some(file)
        } else {
            None
        }
    })
}

fn find_unclaimed_codex_session(
    root: &Path,
    cwd: &str,
    min_time: Option<SystemTime>,
    claimed_ids: &HashSet<String>,
) -> Option<String> {
    let days = date_directories(root, 4)
        .into_iter()
        .flat_map(|year| date_directories(&year, 2))
        .flat_map(|month| date_directories(&month, 2))
        .take(5);
    let mut files = session_files(root, Source::Codex);
    for day in days {
        files.extend(session_files(&day, Source::Codex).into_iter().filter(|file| {
            file.path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"rollout-"))
        }));
    }
    if let Some(min_time) = min_time {
        files.retain(|file| file.modified >= min_time);
    }
    files.sort_unstable_by_key(|file| Reverse(file.modified));
    files.truncate(32);
    files.into_iter().find_map(|file| {
        let meta = codex_metadata(&file.path)?;
        if normalize_cwd(meta["cwd"].as_str()?) != cwd {
            return None;
        }
        let id = codex_id(&meta)?.trim();
        if id.is_empty() || claimed_ids.contains(&id.to_ascii_lowercase()) {
            return None;
        }
        Some(id.to_owned())
    })
}

fn find_unclaimed_claude_session(
    root: &Path,
    cwd: &str,
    min_time: Option<SystemTime>,
    claimed_ids: &HashSet<String>,
) -> Option<String> {
    let mut projects: Vec<_> = entries(root)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    let encoded = cwd.replace([':', '/', '_', '.', ' '], "-");
    let mut check_header = false;
    let matches = |path: &PathBuf| {
        path.file_name().is_some_and(|name| {
            if cfg!(windows) {
                name.eq_ignore_ascii_case(&encoded)
            } else {
                name == encoded.as_str()
            }
        })
    };
    if projects.iter().any(matches) {
        projects.retain(matches);
    } else {
        check_header = true;
    }
    let mut candidates: Vec<_> = projects
        .into_iter()
        .flat_map(|project| session_files(&project, Source::Claude))
        .filter_map(|file| {
            if let Some(min_time) = min_time
                && file.modified < min_time
            {
                return None;
            }
            let stem = file.path.file_stem()?.to_str()?.trim();
            let lower = stem.to_ascii_lowercase();
            if stem.is_empty()
                || lower.starts_with("agent-")
                || claimed_ids.contains(&lower)
            {
                return None;
            }
            Some((file.modified, stem.to_owned(), file.path))
        })
        .collect();
    candidates.sort_unstable_by_key(|(modified, _, _)| Reverse(*modified));
    candidates
        .into_iter()
        .find(|(_, _, path)| !check_header || claude_cwd_matches(path, cwd))
        .map(|(_, stem, _)| stem)
}

fn claude_cwd_matches(path: &Path, cwd: &str) -> bool {
    let Some(bytes) = read_header(path, CLAUDE_HEADER_BYTES) else {
        return false;
    };
    bytes
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice::<Value>(line).ok())
        .any(|record| {
            ["cwd", "workingDirectory"].iter().any(|key| {
                record[*key]
                    .as_str()
                    .is_some_and(|path| normalize_cwd(path) == cwd)
            }) || record["attachment"]["snapshot"]["workingDirectory"]
                .as_str()
                .is_some_and(|path| normalize_cwd(path) == cwd)
        })
}

fn find_claude_session(root: &Path, cwd: Option<&str>, id: Option<&str>) -> Option<SessionFile> {
    let mut projects: Vec<_> = entries(root)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    let mut check_header = false;
    if id.is_none() {
        let encoded = cwd?.replace([':', '/', '_', '.', ' '], "-");
        let matches = |path: &PathBuf| {
            path.file_name().is_some_and(|name| {
                if cfg!(windows) {
                    name.eq_ignore_ascii_case(&encoded)
                } else {
                    name == encoded.as_str()
                }
            })
        };
        if projects.iter().any(matches) {
            projects.retain(matches);
        } else {
            check_header = true;
        }
    }
    let needle = id.map(str::to_ascii_lowercase);
    let mut candidates: Vec<_> = projects
        .into_iter()
        .flat_map(|project| session_files(&project, Source::Claude))
        .filter_map(|mut file| {
            let stem = file.path.file_stem()?.to_str()?;
            let lower = stem.to_ascii_lowercase();
            if let Some(needle) = &needle
                && !lower.contains(needle)
            {
                return None;
            }
            let rank = (
                needle.as_ref() == Some(&lower),
                !lower.starts_with("agent-"),
                file.modified,
            );
            file.session_id = Some(stem.to_owned());
            Some((rank, file))
        })
        .collect();
    candidates.sort_unstable_by_key(|(rank, _)| Reverse(*rank));
    candidates
        .into_iter()
        .map(|(_, file)| file)
        .find(|file| !check_header || cwd.is_some_and(|cwd| claude_cwd_matches(&file.path, cwd)))
}

fn read_history(session: SessionFile, max_items: usize) -> io::Result<HistoricalTimelineResult> {
    let mut file = File::open(&session.path)?;
    let length = file.seek(SeekFrom::End(0))?;
    let mut truncated = length > TAIL_BYTES;
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES)))?;
    let bytes = read_available(&mut file, length.min(TAIL_BYTES) as usize)?;
    let tail = if truncated {
        bytes.splitn(2, |byte| *byte == b'\n').nth(1).unwrap_or_default()
    } else {
        &bytes
    };

    let (source_label, source, boilerplate) = match session.source {
        Source::Codex => ("Codex 历史会话", "Codex", CODEX_BOILERPLATE),
        Source::Claude => ("Claude Code 历史会话", "Claude", CLAUDE_BOILERPLATE),
    };
    let format_time = time_formatter();
    let mut items = Vec::new();
    let mut previous = String::new();
    for line in String::from_utf8_lossy(tail).lines().rev() {
        let Ok(record) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let Some(raw) = user_prompt(&record, session.source) else {
            continue;
        };
        let text = raw.trim();
        if text.is_empty() || boilerplate.iter().any(|prefix| text.starts_with(prefix)) {
            continue;
        }
        if session.source == Source::Codex && previous.trim() == text {
            continue;
        }
        if items.len() == max_items {
            truncated = true;
            break;
        }
        let time_label = record["timestamp"]
            .as_str()
            .and_then(Timestamp::parse)
            .map(&format_time)
            .unwrap_or_else(|| "--:--".to_owned());
        items.push(HistoricalTimelineItem {
            time_label,
            title: prompt_title(text),
            full_text: capped_prompt(text),
            source,
        });
        if session.source == Source::Codex {
            previous = raw;
        }
    }
    items.reverse();
    Ok(HistoricalTimelineResult {
        source_label: source_label.to_owned(),
        session_id: session.session_id,
        items,
        truncated,
    })
}

fn read_available(reader: &mut impl Read, expected: usize) -> io::Result<Vec<u8>> {
    let mut bytes = vec![0; expected];
    let mut offset = 0;
    while offset < expected {
        match reader.read(&mut bytes[offset..]) {
            Ok(0) => break,
            Ok(count) => offset += count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    bytes.truncate(offset);
    Ok(bytes)
}

fn user_prompt(record: &Value, source: Source) -> Option<String> {
    let payload = &record["payload"];
    let content = match (source, record["type"].as_str()?) {
        (Source::Codex, "event_msg") if payload["type"] == "user_message" => {
            return payload["message"].as_str().map(str::to_owned);
        }
        (Source::Codex, "response_item")
            if payload["type"] == "message" && payload["role"] == "user" =>
        {
            &payload["content"]
        }
        (Source::Claude, "user") if record["isMeta"] != true && record["isSidechain"] != true => {
            &record["message"]["content"]
        }
        _ => return None,
    };
    if let Some(text) = content.as_str() {
        return Some(text.to_owned());
    }
    let parts: Vec<_> = content
        .as_array()?
        .iter()
        .filter(|part| {
            part["type"] == "text" || (source == Source::Codex && part["type"] == "input_text")
        })
        .filter_map(|part| part["text"].as_str())
        .collect();
    Some(parts.join("\n"))
}

fn prompt_title(text: &str) -> String {
    let mut chars = text.split_whitespace().enumerate().flat_map(|(index, word)| {
        (index != 0).then_some(' ').into_iter().chain(word.chars())
    });
    let mut title: String = chars.by_ref().take(80).collect();
    if chars.next().is_some() {
        title.pop();
        title.push('…');
    }
    title
}

fn capped_prompt(text: &str) -> String {
    if text.len() <= MAX_PROMPT_BYTES {
        return text.to_owned();
    }
    let end = text.floor_char_boundary(MAX_PROMPT_BYTES - TRUNCATION_MARK.len());
    format!("{}{TRUNCATION_MARK}", &text[..end])
}

#[repr(C)]
#[derive(Default)]
struct Timestamp {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

impl Timestamp {
    fn parse(raw: &str) -> Option<Self> {
        let (stamp_and_fraction, offset_minutes) = parse_timestamp_offset(raw)?;
        let stamp = match stamp_and_fraction.split_once('.') {
            Some((stamp, fraction))
                if !fraction.is_empty() && fraction.bytes().all(|byte| byte.is_ascii_digit()) =>
            {
                stamp
            }
            Some(_) => return None,
            None => stamp_and_fraction,
        };
        if stamp.len() != 19
            || stamp.get(4..5)? != "-"
            || stamp.get(7..8)? != "-"
            || stamp.get(10..11)? != "T"
            || stamp.get(13..14)? != ":"
            || stamp.get(16..17)? != ":"
        {
            return None;
        }
        let number = |range: std::ops::Range<usize>| {
            let digits = stamp.get(range)?;
            if !digits.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            digits.parse::<u16>().ok()
        };
        let year = number(0..4)?;
        let month = number(5..7)?;
        let day = number(8..10)?;
        let hour = number(11..13)?;
        let minute = number(14..16)?;
        let second = number(17..19)?;
        let leap = year.is_multiple_of(4)
            && (!year.is_multiple_of(100) || year.is_multiple_of(400));
        let days = match month {
            2 if leap => 29,
            2 => 28,
            4 | 6 | 9 | 11 => 30,
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            _ => return None,
        };
        if year == 0 || day == 0 || day > days || hour > 23 || minute > 59 || second > 59 {
            return None;
        }
        let timestamp = Self {
            year,
            month,
            day,
            hour,
            minute,
            second,
            ..Self::default()
        };
        Some(shift_timestamp_minutes(timestamp, -offset_minutes))
    }

    fn short_date(self) -> String {
        format!("{:02}-{:02} {:02}:{:02}", self.month, self.day, self.hour, self.minute)
    }
}

fn parse_timestamp_offset(raw: &str) -> Option<(&str, i32)> {
    if let Some(stamp) = raw.strip_suffix('Z') {
        return Some((stamp, 0));
    }
    let offset_index = raw
        .char_indices()
        .rev()
        .find_map(|(index, character)| matches!(character, '+' | '-').then_some(index))?;
    let (stamp, offset) = raw.split_at(offset_index);
    if offset.len() != 6 || offset.as_bytes().get(3) != Some(&b':') {
        return None;
    }
    let hours = offset.get(1..3)?.parse::<i32>().ok()?;
    let minutes = offset.get(4..6)?.parse::<i32>().ok()?;
    if !offset.as_bytes()[1..3].iter().all(u8::is_ascii_digit)
        || !offset.as_bytes()[4..6].iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    if hours > 14 || minutes > 59 || (hours == 14 && minutes != 0) {
        return None;
    }
    let direction = if offset.starts_with('-') { -1 } else { 1 };
    Some((stamp, direction * (hours * 60 + minutes)))
}

fn shift_timestamp_minutes(mut timestamp: Timestamp, delta: i32) -> Timestamp {
    let mut minute = i32::from(timestamp.minute) + delta;
    while minute < 0 {
        minute += 60;
        if timestamp.hour > 0 {
            timestamp.hour -= 1;
        } else {
            timestamp.hour = 23;
            shift_timestamp_day(&mut timestamp, -1);
        }
    }
    while minute >= 60 {
        minute -= 60;
        if timestamp.hour < 23 {
            timestamp.hour += 1;
        } else {
            timestamp.hour = 0;
            shift_timestamp_day(&mut timestamp, 1);
        }
    }
    timestamp.minute = minute as u16;
    timestamp
}

fn shift_timestamp_day(timestamp: &mut Timestamp, direction: i32) {
    let leap = |year: u16| year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400));
    let days_in_month = |year: u16, month: u16| match month {
        2 if leap(year) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if direction < 0 {
        if timestamp.day > 1 {
            timestamp.day -= 1;
        } else {
            if timestamp.month > 1 {
                timestamp.month -= 1;
            } else {
                timestamp.year = timestamp.year.saturating_sub(1);
                timestamp.month = 12;
            }
            timestamp.day = days_in_month(timestamp.year, timestamp.month);
        }
    } else if timestamp.day < days_in_month(timestamp.year, timestamp.month) {
        timestamp.day += 1;
    } else if timestamp.month < 12 {
        timestamp.month += 1;
        timestamp.day = 1;
    } else {
        timestamp.year = timestamp.year.saturating_add(1);
        timestamp.month = 1;
        timestamp.day = 1;
    }
}

#[cfg(not(target_os = "windows"))]
fn time_formatter() -> impl Fn(Timestamp) -> String {
    Timestamp::short_date
}

#[cfg(target_os = "windows")]
fn time_formatter() -> impl Fn(Timestamp) -> String {
    #[repr(C)]
    #[derive(Default)]
    struct TimeZoneInformation {
        bias: i32,
        standard_name: [u16; 32],
        standard_date: Timestamp,
        standard_bias: i32,
        daylight_name: [u16; 32],
        daylight_date: Timestamp,
        daylight_bias: i32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetTimeZoneInformation(zone: *mut TimeZoneInformation) -> u32;
        fn GetLocalTime(now: *mut Timestamp);
        fn SystemTimeToTzSpecificLocalTime(
            zone: *const TimeZoneInformation,
            utc: *const Timestamp,
            local: *mut Timestamp,
        ) -> i32;
    }

    let mut zone = TimeZoneInformation::default();
    let mut now = Timestamp::default();
    let valid_zone = unsafe { GetTimeZoneInformation(&mut zone) } != u32::MAX;
    unsafe { GetLocalTime(&mut now) };
    move |utc| {
        let mut local = Timestamp::default();
        if !valid_zone || unsafe { SystemTimeToTzSpecificLocalTime(&zone, &utc, &mut local) } == 0 {
            return utc.short_date();
        }
        if (local.year, local.month, local.day) == (now.year, now.month, now.day) {
            format!("{:02}:{:02}:{:02}", local.hour, local.minute, local.second)
        } else {
            local.short_date()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{io::Write, time::Duration};
    use tempfile::tempdir;

    fn write_log(home: &Path, relative: &str, records: &[Value]) -> PathBuf {
        let path = home.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut file = File::create(&path).unwrap();
        for record in records {
            writeln!(file, "{record}").unwrap();
        }
        path
    }

    fn set_modified(path: &Path, seconds: u64) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(seconds))
            .unwrap();
    }

    fn meta(cwd: &str, id: &str) -> Value {
        json!({"type": "session_meta", "payload": {"cwd": cwd, "id": id}})
    }

    fn event(text: &str) -> Value {
        json!({"type": "event_msg", "payload": {"type": "user_message", "message": text}})
    }

    fn claude_user(content: Value) -> Value {
        json!({"type": "user", "message": {"content": content}})
    }

    #[test]
    fn extracts_resume_ids_from_separate_and_combined_args() {
        let id = "019abcde-5512-7654-a987-abc123456789";
        for flag in ["resume", "--resume", "-r", "--session-id", "--conversation"] {
            let flag = if matches!(flag, "resume" | "-r") {
                format!("codex {flag}")
            } else {
                flag.to_owned()
            };
            for args in [vec![flag.clone(), id.into()], vec![format!("{flag}  {id}")]] {
                assert_eq!(extract_resume_session_id(&args).as_deref(), Some(id));
            }
        }
        for flag in ["--resume", "--session-id", "--conversation"] {
            let args = [format!("--other {flag}={id}")];
            assert_eq!(extract_resume_session_id(&args).as_deref(), Some(id));
        }
        for arg in [
            "", "--help", "resume", "resume last", "--resume --last", "--resume=",
            "--session-id=-bad", "-r --flag", "--conversation=LAST", "--other id",
            "rm -r foo", "grep -r bar", "powershell -r foo",
            "resume arbitrary", "-r arbitrary",
        ] {
            assert_eq!(extract_resume_session_id(&[arg.into()]), None, "{arg}");
        }
        assert_eq!(
            extract_resume_session_id(&["--resume --last --session-id valid".into()]).as_deref(),
            Some("valid")
        );
        assert!(load_recent_history(None, "codex", &[], 1).is_err());
    }

    #[test]
    fn short_resume_flag_requires_an_agent_cli_executable() {
        let id = "session-42";
        assert_eq!(
            extract_resume_session_id(&[format!(r"C:\Tools\claude.exe -r {id}")]).as_deref(),
            Some(id)
        );
        assert_eq!(
            extract_resume_session_id(&["C:\\Tools\\claude.exe".into(), format!("-r {id}")])
                .as_deref(),
            Some(id)
        );
        assert_eq!(
            extract_resume_session_id(&[format!("codex resume {id}")]).as_deref(),
            Some(id)
        );
        assert_eq!(
            extract_resume_session_id(&["-r arbitrary".into()]),
            None
        );
        for command in ["rm -r foo", "grep -r bar", "claude rm -r foo"] {
            assert_eq!(extract_resume_session_id(&[command.into()]), None, "{command}");
        }
    }

    #[test]
    fn codex_only_reads_tail_and_truncates_on_utf8_boundaries() {
        let home = tempdir().unwrap();
        let long_prompt = "你好世界".repeat(600);
        let path = write_log(
            home.path(),
            ".codex/sessions/2026/12/14/rollout-tail.jsonl",
            &[
                meta("/repo", "tail"),
                event("outside window"),
                json!({"padding": "界".repeat(1_400_000)}),
                event("  <environment_context>ignore"),
                event("<user_instructions>ignore"),
                event("  第一行\n第二行  "),
                json!({
                    "type": "response_item",
                    "payload": {"type": "message", "role": "user", "content": [
                        {"type": "input_text", "text": "第一行"},
                        {"type": "image", "text": "skip"},
                        {"type": "text", "text": "第二行"}
                    ]}
                }),
                event(&long_prompt),
            ],
        );
        assert!(path.metadata().unwrap().len() > 3_670_016);
        let result = load_history_from_home(home.path(), Some(Path::new("/repo")), "Codex", &[], 10)
            .unwrap();
        assert!(result.truncated);
        assert_eq!(result.source_label, "Codex 历史会话");
        assert_eq!(result.items.len(), 2);
        assert_eq!(result.items[0].full_text, "第一行\n第二行");
        assert_eq!(result.items[0].title, "第一行 第二行");
        assert_eq!(result.items[0].source, "Codex");
        let last = &result.items[1];
        assert_eq!(last.title.chars().count(), 80);
        assert!(last.title.ends_with('…'));
        assert!(last.full_text.len() <= 4096);
        let prefix = last.full_text.strip_suffix("\n…(已截断)").unwrap();
        assert!(long_prompt.starts_with(prefix));
        assert!(last.full_text.len() + '你'.len_utf8() > 4096);
    }

    #[test]
    fn codex_matches_fields_before_oversized_session_instructions() {
        let home = tempdir().unwrap();
        let path = write_log(home.path(), ".codex/sessions/rollout-large-meta.jsonl", &[]);
        let instructions = json!({"text": "问题,\"{example}\"".repeat(1500)});
        let header = r#"{"type":"session_meta","payload":{"id":"large","cwd":"/repo","base_instructions":"#;
        let log = format!("{header}{instructions}}}}}\n{}\n", event("matches"));
        fs::write(path, log).unwrap();
        let result = load_history_from_home(home.path(), Some(Path::new("/repo")), "codex", &[], 1)
            .unwrap();
        assert_eq!(result.session_id.as_deref(), Some("large"));
        assert_eq!(result.items[0].title, "matches");
        assert!(!result.truncated);
    }

    #[test]
    fn codex_selects_newest_normalized_cwd_or_explicit_id() {
        let home = tempdir().unwrap();
        let cwd = Some(Path::new("E:/Dev/tools/cli-managerv2/"));
        let older = write_log(
            home.path(),
            ".codex/sessions/2026/11/30/rollout-OLDER.jsonl",
            &[meta("/elsewhere", "older"), event("explicit")],
        );
        let flat = write_log(
            home.path(),
            ".codex/sessions/custom.jsonl",
            &[json!({"type": "session_meta", "payload": {
                "cwd": "E:/Dev/tools/cli-managerv2", "session_id": "metadata-id"
            }})],
        );
        let newer = write_log(
            home.path(),
            ".codex/sessions/2026/12/01/rollout-current.jsonl",
            &[meta(r"\\?\E:\Dev\tools\cli-managerv2\", "current"), event("newest")],
        );
        set_modified(&older, 1);
        set_modified(&flat, 2);
        set_modified(&newer, 3);
        let load = |args: &[String]| load_history_from_home(home.path(), cwd, "CODEX CLI", args, 5);
        let matched = load(&[]).unwrap();
        assert_eq!(matched.session_id.as_deref(), Some("current"));
        assert_eq!(matched.items[0].title, "newest");
        let explicit = load(&["--resume".into(), "older".into()]).unwrap();
        assert_eq!(explicit.session_id.as_deref(), Some("older"));
        assert_eq!(explicit.items[0].title, "explicit");
        let by_meta = load(&["codex resume METADATA-ID".into()]).unwrap();
        assert_eq!(by_meta.session_id.as_deref(), Some("metadata-id"));
        assert!(load(&["--resume=missing".into()]).is_err());
    }

    #[test]
    fn explicit_codex_id_scans_older_than_fourteen_days() {
        let home = tempdir().unwrap();
        for day in 1..=16_u32 {
            let p = write_log(
                home.path(),
                &format!(".codex/sessions/2026/12/{day:02}/rollout-other-{day}.jsonl"),
                &[meta("/other", &format!("other-{day}")), event("other")],
            );
            set_modified(&p, 100 + u64::from(day));
        }
        let path = write_log(
            home.path(),
            ".codex/sessions/2025/01/01/rollout-old-session.jsonl",
            &[meta("/repo", "old-session"), event("old prompt")],
        );
        set_modified(&path, 1);
        let result = load_history_from_home(
            home.path(),
            None,
            "codex",
            &["--resume=old-session".into()],
            5,
        )
        .unwrap();
        assert_eq!(result.session_id.as_deref(), Some("old-session"));
        assert_eq!(result.items[0].title, "old prompt");
    }

    #[test]
    fn claude_prefers_main_log_and_keeps_only_user_text() {
        let home = tempdir().unwrap();
        let main = write_log(
            home.path(),
            ".claude/projects/E--Dev-a-b-c-d/main.jsonl",
            &[
                claude_user(json!("  hello  ")),
                json!({"type": "user", "isMeta": true, "message": {"content": "meta"}}),
                json!({"type": "user", "isSidechain": true, "message": {"content": "side"}}),
                json!({"type": "assistant", "message": {"content": "answer"}}),
                claude_user(json!("<command-message>skip")),
                claude_user(json!(" <system-reminder>skip")),
                claude_user(json!([{"type": "tool_result", "text": "skip"}])),
                claude_user(json!([
                    {"type": "text", "text": "first"},
                    {"type": "tool_result", "text": "hidden"},
                    {"type": "text", "text": "second"}
                ])),
            ],
        );
        set_modified(&main, 1);
        write_log(
            home.path(),
            ".claude/projects/E--Dev-a-b-c-d/agent-side.jsonl",
            &[claude_user(json!("agent"))],
        );
        let cwd = Some(Path::new(r"E:\Dev\a_b.c d"));
        let result = load_history_from_home(home.path(), cwd, "Claude Code", &[], 2).unwrap();
        assert!(!result.truncated);
        assert_eq!(result.source_label, "Claude Code 历史会话");
        assert_eq!(result.session_id.as_deref(), Some("main"));
        assert_eq!(result.items.len(), 2);
        assert_eq!(result.items[0].source, "Claude");
        assert_eq!(result.items[0].full_text, "hello");
        assert_eq!(result.items[1].full_text, "first\nsecond");
        assert_eq!(result.items[1].title, "first second");
    }

    #[test]
    fn generic_shell_uses_newer_match_and_claude_can_resume_across_projects() {
        let home = tempdir().unwrap();
        let cwd = Some(Path::new("/repo"));
        let codex = write_log(
            home.path(),
            ".codex/sessions/rollout-cli.jsonl",
            &[meta("/repo", "cli"), event("codex")],
        );
        let claude = write_log(
            home.path(),
            ".claude/projects/legacy/one.jsonl",
            &[
                json!({"type": "summary"}),
                json!({"workingDirectory": "/repo/"}),
                claude_user(json!("claude")),
            ],
        );
        write_log(
            home.path(),
            ".claude/projects/other/other-one.jsonl",
            &[json!({"cwd": "/elsewhere"}), claude_user(json!("elsewhere"))],
        );
        set_modified(&codex, 1);
        set_modified(&claude, 2);
        let load = |tool| load_history_from_home(home.path(), cwd, tool, &[], 5).unwrap();
        assert_eq!(load("pwsh").items[0].source, "Claude");
        set_modified(&codex, 3);
        assert_eq!(load("").items[0].source, "Codex");
        let result = load_history_from_home(home.path(), None, "claude", &["claude -r one".into()], 5)
            .unwrap();
        assert_eq!(result.session_id.as_deref(), Some("one"));
        assert!(load_history_from_home(home.path(), None, "claude", &["rm -r one".into()], 5)
            .is_err());
    }

    #[test]
    fn malformed_jsonl_and_invalid_timestamps_do_not_hide_valid_prompts() {
        let home = tempdir().unwrap();
        let path = write_log(
            home.path(),
            ".codex/sessions/broken.jsonl",
            &[meta("/repo", "broken"), event("first")],
        );
        let mut file = File::options().append(true).open(path).unwrap();
        file.write_all(b"{invalid}\n\xff\n[]\nnull\n").unwrap();
        let response = json!({
            "type": "response_item", "timestamp": "错误的时间戳",
            "payload": {"type": "message", "role": "user", "content": "second"}
        });
        writeln!(file, "{response}").unwrap();
        writeln!(file, "{}", event("third")).unwrap();
        file.write_all(b"{\"type\":").unwrap();
        drop(file);
        let load = |max| {
            load_history_from_home(home.path(), Some(Path::new("/repo")), "codex", &[], max)
                .unwrap()
        };
        let all = load(3);
        assert_eq!(all.items.len(), 3);
        assert!(!all.truncated);
        let last_two = load(2);
        assert!(last_two.truncated);
        assert_eq!(last_two.items, all.items[1..]);
        assert_eq!(last_two.items[0].time_label, "--:--");
        assert_eq!(last_two.items[0].title, "second");
        assert_eq!(load(0).items, all.items[2..]);
    }

    #[test]
    fn parses_utc_and_rejects_invalid_dates_without_byte_slicing_panics() {
        let stamp = Timestamp::parse("2026-12-14T13:51:41.872Z").unwrap();
        assert_eq!(stamp.short_date(), "12-14 13:51");
        let offset = Timestamp::parse("2026-12-14T20:51:41+07:00").unwrap();
        assert_eq!(offset.short_date(), "12-14 13:51");
        let negative_offset = Timestamp::parse("2026-12-14T08:51:41-05:00").unwrap();
        assert_eq!(negative_offset.short_date(), "12-14 13:51");
        let stamp = Timestamp::parse("2000-02-29T13:51:41Z").unwrap();
        assert_eq!(time_formatter()(stamp).len(), 11);
        assert!(Timestamp::parse("2026-02-29T13:51:41Z").is_none());
        assert!(Timestamp::parse("2026-12-14T24:00:00Z").is_none());
        assert!(Timestamp::parse("20界-12-14T13:51:41Z").is_none());
    }

    #[test]
    fn tail_reader_handles_short_reads_and_concurrent_eof() {
        struct ShortReader {
            bytes: &'static [u8],
            max_chunk: usize,
        }
        impl Read for ShortReader {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                let count = buffer.len().min(self.max_chunk).min(self.bytes.len());
                buffer[..count].copy_from_slice(&self.bytes[..count]);
                self.bytes = &self.bytes[count..];
                Ok(count)
            }
        }
        let mut reader = ShortReader {
            bytes: b"abcde",
            max_chunk: 2,
        };
        assert_eq!(read_available(&mut reader, 5).unwrap(), b"abcde");
        let mut truncated = ShortReader {
            bytes: b"xy",
            max_chunk: 1,
        };
        assert_eq!(read_available(&mut truncated, 8).unwrap(), b"xy");
    }

    #[test]
    fn unclaimed_session_discovery_skips_claimed_sibling_ids_and_supports_flag_prefixed_resume() {
        assert_eq!(
            extract_resume_session_id(&[
                "codex --no-daemon resume 01a2c043-2ba2-7d83-9a0b-3e8b0d3e0567".into()
            ])
            .as_deref(),
            Some("01a2c043-2ba2-7d83-9a0b-3e8b0d3e0567")
        );
        assert_eq!(
            extract_resume_session_id(&[
                "claude --dangerously-skip-permissions -r bf3949cd-aa64".into()
            ])
            .as_deref(),
            Some("bf3949cd-aa64")
        );
        assert_eq!(
            extract_resume_session_id(&["claude rm -r not-a-session".into()]),
            None
        );

        let home = tempdir().unwrap();
        let now_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let p_main = write_log(
            home.path(),
            ".codex/sessions/2027/01/02/rollout-main.jsonl",
            &[meta("E:/Dev/shared", "codex-main"), event("main")],
        );
        set_modified(&p_main, now_secs);
        let p_split = write_log(
            home.path(),
            ".codex/sessions/2027/01/02/rollout-split.jsonl",
            &[meta("E:/Dev/shared", "codex-split"), event("split")],
        );
        set_modified(&p_split, now_secs - 5);

        let mut claimed = HashSet::new();
        claimed.insert("codex-main".to_owned());
        assert_eq!(
            discover_unclaimed_session_id_from_home(
                home.path(),
                Path::new("E:/Dev/shared"),
                "codex",
                Some(UNIX_EPOCH + Duration::from_secs(now_secs - 30)),
                &claimed,
            )
            .as_deref(),
            Some("codex-split")
        );

        let p_claude_agent = write_log(
            home.path(),
            ".claude/projects/E--Dev-shared/agent-sub.jsonl",
            &[claude_user(json!("subagent"))],
        );
        set_modified(&p_claude_agent, now_secs);
        let p_claude_main = write_log(
            home.path(),
            ".claude/projects/E--Dev-shared/bf3949cd-main.jsonl",
            &[claude_user(json!("main"))],
        );
        set_modified(&p_claude_main, now_secs - 3);
        assert_eq!(
            discover_unclaimed_session_id_from_home(
                home.path(),
                Path::new("E:/Dev/shared"),
                "claude-code",
                Some(UNIX_EPOCH + Duration::from_secs(now_secs - 30)),
                &claimed,
            )
            .as_deref(),
            Some("bf3949cd-main")
        );
    }
}
