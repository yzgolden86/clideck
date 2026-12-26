use super::{
    clipboard_media::is_image_path,
    file_explorer::{classify_path, ExplorerFileKind},
};
use std::{
    fs::{self, File},
    io::Read,
    path::Path,
};

pub(crate) const MAX_TEXT_PREVIEW_BYTES: usize = 512 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MdAlertKind {
    Note,
    Tip,
    Important,
    Warning,
    Caution,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MdAlign {
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MdInline {
    Text(String),
    Bold(String),
    Italic(String),
    Strike(String),
    Code(String),
    Link { text: String, url: String },
    Image { alt: String, url: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MdListItem {
    pub indent: usize,
    pub ordered: bool,
    pub start: usize,
    pub checked: Option<bool>,
    pub spans: Vec<MdInline>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MdBlock {
    Frontmatter(Vec<(String, String)>),
    Heading { level: u8, spans: Vec<MdInline> },
    Paragraph(Vec<MdInline>),
    CodeBlock { lang: Option<String>, code: String },
    Quote {
        alert: Option<MdAlertKind>,
        lines: Vec<Vec<MdInline>>,
    },
    List {
        ordered: bool,
        start: usize,
        items: Vec<MdListItem>,
    },
    Table {
        headers: Vec<Vec<MdInline>>,
        alignments: Vec<MdAlign>,
        rows: Vec<Vec<Vec<MdInline>>>,
    },
    Image { alt: String, url: String },
    Rule,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum LoadedPreview {
    Image {
        width: Option<u32>,
        height: Option<u32>,
        size_bytes: u64,
    },
    Markdown {
        raw: String,
        blocks: Vec<MdBlock>,
        truncated: bool,
        size_bytes: u64,
    },
    Text {
        raw: String,
        language: Option<String>,
        line_count: usize,
        truncated: bool,
        size_bytes: u64,
    },
    Binary {
        size_bytes: u64,
    },
}

pub(crate) fn load_file_preview(path: &Path) -> Result<LoadedPreview, String> {
    let size_bytes = fs::metadata(path)
        .map_err(|error| format!("{}: {error}", path.display()))?
        .len();

    if is_image_path(path) {
        let dimensions = image::image_dimensions(path).ok();
        return Ok(LoadedPreview::Image {
            width: dimensions.map(|value| value.0),
            height: dimensions.map(|value| value.1),
            size_bytes,
        });
    }
    if classify_path(path, false) == ExplorerFileKind::Binary {
        return Ok(LoadedPreview::Binary { size_bytes });
    }

    let mut bytes = Vec::new();
    File::open(path)
        .and_then(|file| {
            file.take(MAX_TEXT_PREVIEW_BYTES as u64)
                .read_to_end(&mut bytes)
        })
        .map_err(|error| format!("{}: {error}", path.display()))?;
    let truncated = size_bytes > MAX_TEXT_PREVIEW_BYTES as u64;
    let Some(raw) = decode_preview_text(&mut bytes, truncated)? else {
        return Ok(LoadedPreview::Binary { size_bytes });
    };

    if is_markdown_path(path) {
        let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw).to_owned();
        let blocks = parse_markdown(&raw);
        Ok(LoadedPreview::Markdown {
            raw,
            blocks,
            truncated,
            size_bytes,
        })
    } else {
        let line_count = raw.lines().count();
        Ok(LoadedPreview::Text {
            raw,
            language: language_for_path(path).map(str::to_owned),
            line_count,
            truncated,
            size_bytes,
        })
    }
}

fn decode_preview_text(bytes: &mut Vec<u8>, truncated: bool) -> Result<Option<String>, String> {
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little_endian = bytes[0] == 0xff;
        let mut units = bytes[2..]
            .chunks_exact(2)
            .map(|pair| {
                if little_endian {
                    u16::from_le_bytes([pair[0], pair[1]])
                } else {
                    u16::from_be_bytes([pair[0], pair[1]])
                }
            })
            .collect::<Vec<_>>();
        if truncated && units.last().is_some_and(|unit| (0xd800..=0xdbff).contains(unit)) {
            units.pop();
        }
        return Ok(Some(String::from_utf16_lossy(&units)));
    }

    if bytes.iter().take(8192).any(|byte| *byte == 0) {
        return Ok(None);
    }
    if truncated {
        trim_incomplete_utf8_suffix(bytes);
    }
    Ok(Some(String::from_utf8_lossy(bytes).into_owned()))
}

fn trim_incomplete_utf8_suffix(bytes: &mut Vec<u8>) {
    if let Err(error) = std::str::from_utf8(bytes) {
        if error.error_len().is_none() {
            bytes.truncate(error.valid_up_to());
            return;
        }

        let tail_start = bytes.len().saturating_sub(3);
        for start in tail_start..bytes.len() {
            if let Err(suffix_error) = std::str::from_utf8(&bytes[start..])
                && suffix_error.valid_up_to() == 0
                && suffix_error.error_len().is_none()
            {
                bytes.truncate(start);
                break;
            }
        }
    }
}

fn is_markdown_path(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "md" | "markdown" | "mdx"
            )
        })
}

fn language_for_path(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "rs" => "Rust",
        "toml" => "TOML",
        "json" | "jsonc" => "JSON",
        "yaml" | "yml" => "YAML",
        "ts" | "tsx" => "TypeScript",
        "js" | "jsx" => "JavaScript",
        "py" => "Python",
        "ps1" => "PowerShell",
        "sh" => "Shell",
        "cmd" | "bat" => "Batch",
        "c" | "h" => "C",
        "cpp" | "hpp" => "C++",
        "go" => "Go",
        "java" => "Java",
        "kt" => "Kotlin",
        "css" => "CSS",
        "html" => "HTML",
        "xml" => "XML",
        "sql" => "SQL",
        "lua" => "Lua",
        _ => return None,
    })
}

fn parse_inline(source: &str) -> Vec<MdInline> {
    let mut remaining = source;
    let mut plain = String::new();
    let mut spans = Vec::new();

    while !remaining.is_empty() {
        let mut parsed = None;
        for (delimiter, kind) in [
            ("![", 0),
            ("[", 1),
            ("**", 2),
            ("__", 2),
            ("~~", 3),
            ("`", 4),
            ("*", 5),
            ("_", 5),
        ] {
            let Some(after_open) = remaining.strip_prefix(delimiter) else {
                continue;
            };
            if kind <= 1 {
                if let Some(link) = parse_inline_link(after_open, kind == 0) {
                    parsed = Some((delimiter.len() + link.consumed, link.span));
                    break;
                }
                continue;
            }

            let Some(close) = after_open.find(delimiter) else {
                continue;
            };
            if close == 0 {
                continue;
            }
            let value = &after_open[..close];
            if value.chars().next().is_some_and(char::is_whitespace)
                || value.chars().last().is_some_and(char::is_whitespace)
            {
                continue;
            }
            if delimiter == "_"
                && plain.chars().last().is_some_and(char::is_alphanumeric)
                && value.chars().next().is_some_and(char::is_alphanumeric)
            {
                continue;
            }
            let span = match kind {
                2 => MdInline::Bold(value.to_owned()),
                3 => MdInline::Strike(value.to_owned()),
                4 => MdInline::Code(value.to_owned()),
                _ => MdInline::Italic(value.to_owned()),
            };
            parsed = Some((delimiter.len() + close + delimiter.len(), span));
            break;
        }

        if let Some((consumed, span)) = parsed {
            if !plain.is_empty() {
                spans.push(MdInline::Text(std::mem::take(&mut plain)));
            }
            spans.push(span);
            remaining = &remaining[consumed..];
        } else {
            let character = remaining.chars().next().expect("remaining is non-empty");
            plain.push(character);
            remaining = &remaining[character.len_utf8()..];
        }
    }

    if !plain.is_empty() {
        spans.push(MdInline::Text(plain));
    }
    spans
}

struct ParsedLink {
    consumed: usize,
    span: MdInline,
}

fn parse_inline_link(source: &str, image: bool) -> Option<ParsedLink> {
    let label_end = source.find("](")?;
    let destination_start = label_end + 2;
    let mut depth = 0_usize;
    let mut destination_end = None;
    let mut characters = source[destination_start..].char_indices().peekable();
    while let Some((offset, character)) = characters.next() {
        match character {
            '\\' => {
                characters.next();
            }
            '(' => depth += 1,
            ')' if depth == 0 => {
                destination_end = Some(destination_start + offset);
                break;
            }
            ')' => depth -= 1,
            _ => {}
        }
    }
    let destination_end = destination_end?;
    let label = source[..label_end].to_owned();
    let raw_url = source[destination_start..destination_end].to_owned();
    let url = normalize_local_relative_url(&raw_url).unwrap_or(raw_url);
    let span = if image {
        MdInline::Image { alt: label, url }
    } else {
        MdInline::Link { text: label, url }
    };
    Some(ParsedLink {
        consumed: destination_end + 1,
        span,
    })
}

fn normalize_local_relative_url(url: &str) -> Option<String> {
    let end = url
        .char_indices()
        .find_map(|(index, character)| matches!(character, '?' | '#').then_some(index))
        .unwrap_or(url.len());
    let url = &url[..end];
    if url.is_empty() || url.starts_with(['/', '\\']) || url.contains('\\') || url.contains(':') {
        return None;
    }
    let mut decoded = String::with_capacity(url.len());
    let mut remaining = url;
    while let Some(index) = remaining.find('%') {
        decoded.push_str(&remaining[..index]);
        if remaining.get(index + 1..index + 3).is_some_and(|code| code.eq_ignore_ascii_case("20")) {
            decoded.push(' ');
            remaining = &remaining[index + 3..];
        } else {
            decoded.push('%');
            remaining = &remaining[index + 1..];
        }
    }
    decoded.push_str(remaining);
    if Path::new(&decoded).components().any(|component| {
        matches!(component, std::path::Component::ParentDir | std::path::Component::RootDir | std::path::Component::Prefix(_))
    }) {
        return None;
    }
    Some(decoded)
}

fn list_line(line: &str) -> Option<(bool, usize, &str, usize)> {
    let indent = line
        .chars()
        .take_while(|character| matches!(character, ' ' | '\t'))
        .map(|character| if character == '\t' { 4 } else { 1 })
        .sum();
    let line = line.trim_start();
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = line.strip_prefix(marker) {
            return Some((false, 1, rest, indent));
        }
    }

    let digit_count = line.bytes().take_while(u8::is_ascii_digit).count();
    if digit_count == 0 {
        return None;
    }
    let start = line[..digit_count].parse().ok()?;
    let rest = line[digit_count..]
        .strip_prefix(". ")
        .or_else(|| line[digit_count..].strip_prefix(") "))?;
    Some((true, start, rest, indent))
}

fn table_cells(line: &str) -> Vec<&str> {
    line.trim().trim_matches('|').split('|').map(str::trim).collect()
}

fn parse_table_alignments(line: &str) -> Option<Vec<MdAlign>> {
    table_cells(line)
        .into_iter()
        .map(|cell| {
            let dashes = cell.trim_matches(':');
            if dashes.len() < 3 || !dashes.bytes().all(|byte| byte == b'-') {
                return None;
            }
            Some(if cell.starts_with(':') && cell.ends_with(':') {
                MdAlign::Center
            } else if cell.ends_with(':') {
                MdAlign::Right
            } else {
                MdAlign::Left
            })
        })
        .collect()
}

fn is_rule(line: &str) -> bool {
    let compact = line
        .trim()
        .chars()
        .filter(|character| !character.is_whitespace())
        .collect::<String>();
    compact.len() >= 3
        && ["-", "*", "_"]
            .iter()
            .any(|marker| compact.chars().all(|character| character == marker.chars().next().unwrap()))
}

fn parse_heading(line: &str) -> Option<(u8, &str)> {
    let line = line.trim_start();
    let level = line.bytes().take_while(|byte| *byte == b'#').count();
    if !(1..=6).contains(&level) || line.as_bytes().get(level) != Some(&b' ') {
        return None;
    }
    Some((level as u8, line[level + 1..].trim()))
}

fn starts_special_block(line: &str) -> bool {
    let trimmed = line.trim();
    parse_fence(trimmed).is_some()
        || trimmed.starts_with("![")
        || trimmed.starts_with('>')
        || parse_heading(line).is_some()
        || list_line(line).is_some()
        || is_rule(line)
}

fn parse_fence(line: &str) -> Option<(char, usize, &str)> {
    let marker = line.chars().next()?;
    if marker != char::from(96) && marker != '~' {
        return None;
    }
    let length = line.chars().take_while(|character| *character == marker).count();
    (length >= 3).then(|| (marker, length, line[length..].trim()))
}

fn closes_fence(line: &str, marker: char, minimum_length: usize) -> bool {
    let trimmed = line.trim();
    let length = trimmed
        .chars()
        .take_while(|character| *character == marker)
        .count();
    length >= minimum_length && trimmed[length..].chars().all(char::is_whitespace)
}

pub(crate) fn parse_markdown(source: &str) -> Vec<MdBlock> {
    let source = source.strip_prefix('\u{feff}').unwrap_or(source);
    let lines = source.lines().collect::<Vec<_>>();
    let mut blocks = Vec::new();
    let mut index = 0;

    if lines.first().is_some_and(|line| line.trim() == "---")
        && let Some(end) = lines
            .iter()
            .skip(1)
            .take(32)
            .position(|line| line.trim() == "---")
        && end > 0
    {
        let candidate = &lines[1..end + 1];
        let valid_yaml = candidate.iter().any(|line| !line.trim().is_empty())
            && candidate.iter().all(|line| {
                let trimmed = line.trim();
                trimmed.is_empty()
                    || trimmed.starts_with('#')
                    || trimmed.split_once(':').is_some_and(|(key, _)| {
                        let key = key.trim();
                        !key.is_empty()
                            && key
                                .chars()
                                .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-' | '.'))
                    })
            });
        if valid_yaml {
            let fields = candidate
                .iter()
                .filter_map(|line| {
                    let trimmed = line.trim();
                    (!trimmed.starts_with('#'))
                        .then(|| {
                            trimmed
                                .split_once(':')
                                .map(|(key, value)| (key.trim().to_owned(), value.trim().to_owned()))
                        })
                        .flatten()
                })
                .collect();
            blocks.push(MdBlock::Frontmatter(fields));
            index = end + 2;
        }
    }

    while index < lines.len() {
        let trimmed = lines[index].trim();
        if trimmed.is_empty() {
            index += 1;
            continue;
        }

        if let Some((marker, marker_length, info)) = parse_fence(trimmed) {
            let language = (!info.is_empty()).then(|| info.to_owned());
            index += 1;
            let code_start = index;
            while index < lines.len() && !closes_fence(lines[index], marker, marker_length) {
                index += 1;
            }
            let code = lines[code_start..index].join("\n");
            if index < lines.len() {
                index += 1;
            }
            blocks.push(MdBlock::CodeBlock {
                lang: language,
                code,
            });
            continue;
        }

        if let Some((level, heading)) = parse_heading(trimmed) {
            blocks.push(MdBlock::Heading {
                level,
                spans: parse_inline(heading),
            });
            index += 1;
            continue;
        }

        if is_rule(trimmed) {
            blocks.push(MdBlock::Rule);
            index += 1;
            continue;
        }

        if trimmed.starts_with('>') {
            let mut quote_lines = Vec::new();
            let mut alert = None;
            while index < lines.len() {
                let Some(line) = lines[index].trim_start().strip_prefix('>') else {
                    break;
                };
                let line = line.trim_start();
                if quote_lines.is_empty()
                    && let Some(kind) = parse_alert(line)
                {
                    alert = Some(kind);
                    index += 1;
                    continue;
                }
                quote_lines.push(parse_inline(line));
                index += 1;
            }
            blocks.push(MdBlock::Quote {
                alert,
                lines: quote_lines,
            });
            continue;
        }

        if let Some((ordered, start, _, base_indent)) = list_line(lines[index]) {
            let mut items = Vec::new();
            while index < lines.len() {
                let Some((item_ordered, item_start, content, indent)) = list_line(lines[index]) else {
                    break;
                };
                if indent < base_indent || (indent == base_indent && item_ordered != ordered) {
                    break;
                }
                let (checked, content) = if let Some(content) = content.strip_prefix("[ ] ") {
                    (Some(false), content)
                } else if let Some(content) = content
                    .strip_prefix("[x] ")
                    .or_else(|| content.strip_prefix("[X] "))
                {
                    (Some(true), content)
                } else {
                    (None, content)
                };
                items.push(MdListItem {
                    indent,
                    ordered: item_ordered,
                    start: item_start,
                    checked,
                    spans: parse_inline(content),
                });
                index += 1;
            }
            blocks.push(MdBlock::List {
                ordered,
                start,
                items,
            });
            continue;
        }

        if index + 1 < lines.len()
            && trimmed.contains('|')
            && let Some(alignments) = parse_table_alignments(lines[index + 1])
        {
            let headers = table_cells(trimmed)
                .into_iter()
                .map(parse_inline)
                .collect();
            index += 2;
            let mut rows = Vec::new();
            while index < lines.len() && !lines[index].trim().is_empty() && lines[index].contains('|')
            {
                rows.push(
                    table_cells(lines[index])
                        .into_iter()
                        .map(parse_inline)
                        .collect(),
                );
                index += 1;
            }
            blocks.push(MdBlock::Table {
                headers,
                alignments,
                rows,
            });
            continue;
        }

        let spans = parse_inline(trimmed);
        if let [MdInline::Image { alt, url }] = spans.as_slice() {
            blocks.push(MdBlock::Image {
                alt: alt.clone(),
                url: url.clone(),
            });
            index += 1;
            continue;
        }

        let mut paragraph = vec![trimmed];
        index += 1;
        while index < lines.len()
            && !lines[index].trim().is_empty()
            && !starts_special_block(lines[index])
        {
            if index + 1 < lines.len()
                && lines[index].contains('|')
                && parse_table_alignments(lines[index + 1]).is_some()
            {
                break;
            }
            paragraph.push(lines[index].trim());
            index += 1;
        }
        blocks.push(MdBlock::Paragraph(parse_inline(&paragraph.join("\n"))));
    }

    blocks
}

fn parse_alert(line: &str) -> Option<MdAlertKind> {
    match line.to_ascii_uppercase().as_str() {
        "[!NOTE]" => Some(MdAlertKind::Note),
        "[!TIP]" => Some(MdAlertKind::Tip),
        "[!IMPORTANT]" => Some(MdAlertKind::Important),
        "[!WARNING]" => Some(MdAlertKind::Warning),
        "[!CAUTION]" => Some(MdAlertKind::Caution),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_frontmatter_headings_inline_spans_and_gfm_blocks() {
        let markdown = "---\ntitle: Demo\n---\n# One\n## Two\n### Three\n#### Four\n##### Five\n###### Six\n\n**bold** *italic* ~~strike~~ `code` [link](url)\n\n![alt](img.png)\n\n```rust\nlet x = 1;\n```\n\n| A | B |\n|:---:|---:|\n| x | y |\n\n- [x] done\n- [ ] todo\n\n> [!NOTE]\n> hello\n";
        let blocks = parse_markdown(markdown);

        assert!(matches!(&blocks[0], MdBlock::Frontmatter(fields) if fields[0] == ("title".into(), "Demo".into())));
        for expected_level in 1..=6 {
            assert!(blocks.iter().any(|block| {
                matches!(block, MdBlock::Heading { level, .. } if *level == expected_level)
            }));
        }
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::Paragraph(spans)
                if spans.iter().any(|span| matches!(span, MdInline::Bold(_)))
                    && spans.iter().any(|span| matches!(span, MdInline::Italic(_)))
                    && spans.iter().any(|span| matches!(span, MdInline::Strike(_)))
                    && spans.iter().any(|span| matches!(span, MdInline::Code(_)))
                    && spans.iter().any(|span| matches!(span, MdInline::Link { .. })))
        }));
        assert!(blocks.iter().any(
            |block| matches!(block, MdBlock::Image { alt, url } if alt == "alt" && url == "img.png")
        ));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::CodeBlock { lang: Some(language), code }
                if language == "rust" && code.contains("let x"))
        }));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::Table { headers, alignments, rows }
                if headers.len() == 2
                    && alignments == &[MdAlign::Center, MdAlign::Right]
                    && rows.len() == 1)
        }));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::List { items, .. }
                if items.len() == 2 && items[0].checked == Some(true) && items[1].checked == Some(false))
        }));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::Quote { alert: Some(MdAlertKind::Note), lines }
                if lines.len() == 1)
        }));
    }

    #[test]
    fn horizontal_rules_do_not_swallow_document_as_frontmatter() {
        let markdown = "---\n\n# Real Heading\n\nNormal paragraph text.\n\n---\n";
        let blocks = parse_markdown(markdown);
        assert!(matches!(blocks.first(), Some(MdBlock::Rule)));
        assert!(blocks
            .iter()
            .any(|b| matches!(b, MdBlock::Heading { level: 1, .. })));
    }

    #[test]
    fn parses_variable_fences_bom_nested_lists_and_paired_link_parentheses() {
        let tick = char::from(96).to_string();
        let markdown = format!(
            "\u{feff}---\ntitle: BOM\n---\n\n{tick}{tick}{tick}{tick}rust\ninside {tick}{tick}{tick} remains code\n{tick}{tick}{tick}{tick}{tick}\n\n~~~~text\ninside ~~~ remains code\n~~~~~\n\n- parent\n  - child\n    1. grandchild\n\n[Rust](https://en.wikipedia.org/wiki/Rust_(programming_language))\n![local](images/diagram%20one.png?size=2#preview)\n"
        );
        let blocks = parse_markdown(&markdown);
        assert!(matches!(&blocks[0], MdBlock::Frontmatter(fields) if fields[0].0 == "title"));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::CodeBlock { lang: Some(lang), code }
                if lang == "rust" && code == &format!("inside {tick}{tick}{tick} remains code"))
        }));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::CodeBlock { lang: Some(lang), code }
                if lang == "text" && code == "inside ~~~ remains code")
        }));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::List { items, .. }
                if items.len() == 3
                    && items.iter().map(|item| item.indent).collect::<Vec<_>>() == [0, 2, 4]
                    && items.iter().map(|item| item.ordered).collect::<Vec<_>>() == [false, false, true]
                    && items[2].spans == vec![MdInline::Text("grandchild".into())])
        }));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::Paragraph(spans)
                if spans.iter().any(|span| matches!(span, MdInline::Link { url, .. }
                    if url == "https://en.wikipedia.org/wiki/Rust_(programming_language)")))
        }));
        assert!(blocks.iter().any(|block| {
            matches!(block, MdBlock::Image { url, .. } if url == "images/diagram one.png")
        }));
        assert_eq!(normalize_local_relative_url("../secret#x"), None);
        assert_eq!(normalize_local_relative_url("//server/share#x"), None);
    }

    #[test]
    fn preview_loading_decodes_utf16_and_detects_binary_files() {
        let directory = tempfile::tempdir().unwrap();
        let powershell = directory.path().join("script.ps1");
        fs::write(&powershell, [0xff, 0xfe, b'$', 0, b'x', 0, b'=', 0, b'1', 0]).unwrap();
        match load_file_preview(&powershell).unwrap() {
            LoadedPreview::Text { raw, language, .. } => {
                assert_eq!(raw, "$x=1");
                assert_eq!(language.as_deref(), Some("PowerShell"));
            }
            _ => panic!("expected decoded text"),
        }

        let nul_file = directory.path().join("blob.txt");
        fs::write(&nul_file, b"abc\0def").unwrap();
        assert!(matches!(
            load_file_preview(&nul_file),
            Ok(LoadedPreview::Binary { .. })
        ));

        let document = directory.path().join("report.pdf");
        fs::write(&document, b"%PDF-1.7").unwrap();
        assert!(matches!(
            load_file_preview(&document),
            Ok(LoadedPreview::Binary { .. })
        ));

        let image_path = directory.path().join("sample.png");
        image::RgbaImage::from_pixel(2, 3, image::Rgba([12, 34, 56, 255]))
            .save(&image_path)
            .unwrap();
        assert!(matches!(
            load_file_preview(&image_path),
            Ok(LoadedPreview::Image {
                width: Some(2),
                height: Some(3),
                ..
            })
        ));
    }

    #[test]
    fn cjk_text_truncates_only_at_utf8_boundaries() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("large.txt");
        fs::write(&path, "界".repeat(MAX_TEXT_PREVIEW_BYTES / 3 + 8)).unwrap();
        match load_file_preview(&path).unwrap() {
            LoadedPreview::Text {
                raw, truncated, ..
            } => {
                assert!(truncated);
                assert!(!raw.contains('�'));
                assert!(raw.ends_with('界'));
            }
            _ => panic!("expected text"),
        }
    }
}
