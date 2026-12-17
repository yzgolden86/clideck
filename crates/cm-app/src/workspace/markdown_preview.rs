use super::{clipboard_media::is_image_path, file_explorer::{classify_path, ExplorerFileKind}};
use std::{fs::{self, File}, io::Read, path::Path};
pub(crate) const MAX_TEXT_PREVIEW_BYTES: usize = 512 * 1024;
#[derive(Clone, Debug, PartialEq, Eq)] pub(crate) enum MdAlertKind { Note, Tip, Important, Warning, Caution }
#[derive(Clone, Debug, PartialEq, Eq)] pub(crate) enum MdAlign { Left, Center, Right }
#[derive(Clone, Debug, PartialEq, Eq)] pub(crate) enum MdInline { Text(String), Bold(String), Italic(String), Strike(String), Code(String), Link { text: String, url: String }, Image { alt: String, url: String } }
#[derive(Clone, Debug, PartialEq, Eq)] pub(crate) struct MdListItem { pub checked: Option<bool>, pub spans: Vec<MdInline> }
#[derive(Clone, Debug, PartialEq, Eq)] pub(crate) enum MdBlock { Frontmatter(Vec<(String, String)>), Heading { level: u8, spans: Vec<MdInline> }, Paragraph(Vec<MdInline>), CodeBlock { lang: Option<String>, code: String }, Quote { alert: Option<MdAlertKind>, lines: Vec<Vec<MdInline>> }, List { ordered: bool, start: usize, items: Vec<MdListItem> }, Table { headers: Vec<Vec<MdInline>>, alignments: Vec<MdAlign>, rows: Vec<Vec<Vec<MdInline>>> }, Image { alt: String, url: String }, Rule }
#[derive(Clone, Debug, PartialEq, Eq)] pub(crate) enum LoadedPreview { Image { width: Option<u32>, height: Option<u32>, size_bytes: u64 }, Markdown { raw: String, blocks: Vec<MdBlock>, truncated: bool, size_bytes: u64 }, Text { raw: String, language: Option<String>, line_count: usize, truncated: bool, size_bytes: u64 }, Binary { size_bytes: u64 } }

pub(crate) fn load_file_preview(path: &Path) -> Result<LoadedPreview, String> {
 let size_bytes = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?.len();
 if is_image_path(path) { let dimensions = image::image_dimensions(path).ok(); return Ok(LoadedPreview::Image { width: dimensions.map(|d| d.0), height: dimensions.map(|d| d.1), size_bytes }); }
 let mut bytes = Vec::new(); File::open(path).and_then(|f| f.take(MAX_TEXT_PREVIEW_BYTES as u64).read_to_end(&mut bytes)).map_err(|e| format!("{}: {e}", path.display()))?;
 let truncated = size_bytes > MAX_TEXT_PREVIEW_BYTES as u64;
 let raw = if bytes.starts_with(&[0xff,0xfe]) || bytes.starts_with(&[0xfe,0xff]) { let le = bytes[0] == 0xff; let words: Vec<u16> = bytes[2..].chunks_exact(2).map(|c| if le { u16::from_le_bytes([c[0],c[1]]) } else { u16::from_be_bytes([c[0],c[1]]) }).collect(); let mut words = words; if truncated && words.last().is_some_and(|w| (0xd800..=0xdbff).contains(w)) { words.pop(); } String::from_utf16_lossy(&words) } else {
  if bytes.iter().take(8192).any(|b| *b == 0) { return Ok(LoadedPreview::Binary { size_bytes }); }
  if truncated { if let Err(e) = std::str::from_utf8(&bytes) { if e.error_len().is_none() { bytes.truncate(e.valid_up_to()); } else { // Preserve invalid interior bytes while removing an incomplete trailing sequence.
    let tail = bytes.len().saturating_sub(3); for i in tail..bytes.len() { if let Err(end) = std::str::from_utf8(&bytes[i..]) { if end.valid_up_to() == 0 && end.error_len().is_none() { bytes.truncate(i); break; } } }
  } } }
  String::from_utf8_lossy(&bytes).into_owned()
 };
 if classify_path(path, false) == ExplorerFileKind::Markdown { let blocks = parse_markdown(&raw); Ok(LoadedPreview::Markdown { raw, blocks, truncated, size_bytes }) } else { let line_count = raw.lines().count(); let language = language(path).map(str::to_owned); Ok(LoadedPreview::Text { raw, language, line_count, truncated, size_bytes }) }
}
fn language(path: &Path) -> Option<&'static str> { Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() { "rs" => "Rust", "toml" => "TOML", "json" | "jsonc" => "JSON", "yaml" | "yml" => "YAML", "ts" | "tsx" => "TypeScript", "js" | "jsx" => "JavaScript", "py" => "Python", "ps1" => "PowerShell", "sh" => "Shell", "cmd" | "bat" => "Batch", "c" | "h" => "C", "cpp" | "hpp" => "C++", "go" => "Go", "java" => "Java", "kt" => "Kotlin", "css" => "CSS", "html" => "HTML", "xml" => "XML", "sql" => "SQL", "lua" => "Lua", _ => return None }) }
fn inline(mut s: &str) -> Vec<MdInline> {
 let mut out = Vec::new(); let mut text = String::new();
 while !s.is_empty() {
  let mut found = None;
  for (prefix, kind) in [("![",0), ("[",1), ("**",2), ("__",2), ("~~",3), ("`",4), ("*",5), ("_",5)] {
   if let Some(rest) = s.strip_prefix(prefix) {
    if kind <= 1 { if let Some(mid) = rest.find("](") { if let Some(end) = rest[mid+2..].find(')') { let label = rest[..mid].to_owned(); let url = rest[mid+2..mid+2+end].to_owned(); let item = if kind == 0 { MdInline::Image { alt: label, url } } else { MdInline::Link { text: label, url } }; found = Some((prefix.len()+mid+2+end+1, item)); break; } } }
    else if let Some(end) = rest.find(prefix) { if end > 0 { let value = rest[..end].to_owned(); let item = match kind { 2 => MdInline::Bold(value), 3 => MdInline::Strike(value), 4 => MdInline::Code(value), _ => MdInline::Italic(value) }; found = Some((prefix.len()*2+end, item)); break; } }
   }
  }
  if let Some((len, item)) = found { if !text.is_empty() { out.push(MdInline::Text(std::mem::take(&mut text))); } out.push(item); s = &s[len..]; } else { let c = s.chars().next().unwrap(); text.push(c); s = &s[c.len_utf8()..]; }
 }
 if !text.is_empty() { out.push(MdInline::Text(text)); } out
}
fn list_line(s: &str) -> Option<(bool, usize, &str)> { let s = s.trim_start(); for p in ["- ", "* ", "+ "] { if let Some(rest) = s.strip_prefix(p) { return Some((false, 1, rest)); } } let n = s.bytes().take_while(u8::is_ascii_digit).count(); if n > 0 { let start = s[..n].parse().ok()?; let rest = s[n..].strip_prefix(". ").or_else(|| s[n..].strip_prefix(") "))?; return Some((true,start,rest)); } None }
fn cells(s: &str) -> Vec<&str> { s.trim().trim_matches('|').split('|').map(str::trim).collect() }
fn table_align(s: &str) -> Option<Vec<MdAlign>> { cells(s).into_iter().map(|c| { let d = c.trim_matches(':'); if d.len() < 3 || !d.bytes().all(|b| b == b'-') { return None; } Some(if c.starts_with(':') && c.ends_with(':') { MdAlign::Center } else if c.ends_with(':') { MdAlign::Right } else { MdAlign::Left }) }).collect() }
fn rule(s: &str) -> bool { let x: String = s.trim().chars().filter(|c| !c.is_whitespace()).collect(); x.len() >= 3 && (x.chars().all(|c| c == '-') || x.chars().all(|c| c == '*') || x.chars().all(|c| c == '_')) }
fn heading(s: &str) -> Option<(u8, &str)> { let s = s.trim_start(); let n = s.bytes().take_while(|b| *b == b'#').count(); if (1..=6).contains(&n) && s.as_bytes().get(n) == Some(&b' ') { Some((n as u8, s[n+1..].trim())) } else { None } }
fn special(s: &str) -> bool { let t = s.trim(); t.starts_with("```") || t.starts_with("~~~") || t.starts_with('>') || heading(s).is_some() || list_line(s).is_some() || rule(s) }
pub(crate) fn parse_markdown(raw: &str) -> Vec<MdBlock> {
 let lines: Vec<&str> = raw.lines().collect(); let mut i = 0; let mut out = Vec::new();
 if lines.first().is_some_and(|s| s.trim() == "---") { if let Some(end) = lines.iter().skip(1).position(|s| s.trim() == "---") { let fields = lines[1..end+1].iter().filter_map(|s| s.split_once(':').map(|(k,v)| (k.trim().to_owned(), v.trim().to_owned()))).collect(); out.push(MdBlock::Frontmatter(fields)); i = end+2; } }
 while i < lines.len() { let s = lines[i].trim(); if s.is_empty() { i+=1; continue; }
  if s.starts_with("```") || s.starts_with("~~~") { let marker = &s[..3]; let info = s[3..].trim(); let lang = if info.is_empty() { None } else { Some(info.to_owned()) }; i+=1; let start = i; while i < lines.len() && !lines[i].trim().starts_with(marker) { i+=1; } let code = lines[start..i].join("\n"); if i < lines.len() { i+=1; } out.push(MdBlock::CodeBlock { lang, code }); continue; }
  if let Some((level, text)) = heading(s) { out.push(MdBlock::Heading { level, spans: inline(text) }); i+=1; continue; }
  if rule(s) { out.push(MdBlock::Rule); i+=1; continue; }
  if s.starts_with('>') { let mut quote = Vec::new(); let mut alert = None; while i < lines.len() { let Some(line) = lines[i].trim_start().strip_prefix('>') else { break }; let line = line.trim_start(); if quote.is_empty() && alert.is_none() { alert = match line.to_ascii_uppercase().as_str() { "[!NOTE]" => Some(MdAlertKind::Note), "[!TIP]" => Some(MdAlertKind::Tip), "[!IMPORTANT]" => Some(MdAlertKind::Important), "[!WARNING]" => Some(MdAlertKind::Warning), "[!CAUTION]" => Some(MdAlertKind::Caution), _ => None }; if alert.is_some() { i+=1; continue; } } quote.push(inline(line)); i+=1; } out.push(MdBlock::Quote { alert, lines: quote }); continue; }
  if let Some((ordered,start,_)) = list_line(s) { let mut items = Vec::new(); while i < lines.len() { let Some((ord,_,text)) = list_line(lines[i]) else { break }; if ord != ordered { break; } let (checked,text) = if let Some(t) = text.strip_prefix("[ ] ") { (Some(false),t) } else if let Some(t) = text.strip_prefix("[x] ").or_else(|| text.strip_prefix("[X] ")) { (Some(true),t) } else { (None,text) }; items.push(MdListItem { checked, spans: inline(text) }); i+=1; } out.push(MdBlock::List { ordered, start, items }); continue; }
  if i+1 < lines.len() && s.contains('|') { if let Some(alignments) = table_align(lines[i+1]) { let headers = cells(s).into_iter().map(inline).collect(); i+=2; let mut rows = Vec::new(); while i < lines.len() && !lines[i].trim().is_empty() && lines[i].contains('|') { rows.push(cells(lines[i]).into_iter().map(inline).collect()); i+=1; } out.push(MdBlock::Table { headers, alignments, rows }); continue; } }
  let spans = inline(s); if let [MdInline::Image { alt, url }] = spans.as_slice() { out.push(MdBlock::Image { alt: alt.clone(), url: url.clone() }); i+=1; continue; }
  let mut paragraph = vec![s]; i+=1; while i < lines.len() && !lines[i].trim().is_empty() && !special(lines[i]) { if i+1 < lines.len() && lines[i].contains('|') && table_align(lines[i+1]).is_some() { break; } paragraph.push(lines[i].trim()); i+=1; } out.push(MdBlock::Paragraph(inline(&paragraph.join("\n"))));
 }
 out
}

#[cfg(test)]
mod tests {
 use super::*;
 #[test] fn parses_common_markdown_blocks() {
  let blocks = parse_markdown("---\ntitle: Demo\n---\n# One\n## Two\n### Three\n#### Four\n\n**bold** *italic* `code` [link](url)\n\n![alt](img.png)\n\n```rust\nlet x = 1;\n```\n\n| A | B |\n|:---|---:|\n| x | y |\n\n- [x] done\n\n> [!NOTE]\n> hello\n");
  assert!(matches!(&blocks[0], MdBlock::Frontmatter(v) if v[0] == ("title".into(), "Demo".into())));
  for level in 1..=4 { assert!(blocks.iter().any(|b| matches!(b, MdBlock::Heading { level: got, .. } if *got == level))); }
  assert!(blocks.iter().any(|b| matches!(b, MdBlock::Paragraph(spans) if spans.iter().any(|s| matches!(s, MdInline::Bold(_))) && spans.iter().any(|s| matches!(s, MdInline::Italic(_))) && spans.iter().any(|s| matches!(s, MdInline::Code(_))) && spans.iter().any(|s| matches!(s, MdInline::Link { .. })) )));
  assert!(blocks.iter().any(|b| matches!(b, MdBlock::Image { alt, url } if alt == "alt" && url == "img.png")));
  assert!(blocks.iter().any(|b| matches!(b, MdBlock::CodeBlock { lang: Some(l), code } if l == "rust" && code.contains("let x"))));
  assert!(blocks.iter().any(|b| matches!(b, MdBlock::Table { headers, alignments, rows } if headers.len() == 2 && alignments == &[MdAlign::Center, MdAlign::Right] && rows.len() == 1)));
  assert!(blocks.iter().any(|b| matches!(b, MdBlock::List { items, .. } if items[0].checked == Some(true))));
  assert!(blocks.iter().any(|b| matches!(b, MdBlock::Quote { alert: Some(MdAlertKind::Note), lines } if lines.len() == 1)));
 }
 #[test] fn safe_cjk_truncation_and_utf16_binary() {
  let t = tempfile::tempdir().unwrap(); let p = t.path().join("large.txt");
  fs::write(&p, "界".repeat(MAX_TEXT_PREVIEW_BYTES / 3 + 8)).unwrap();
  match load_file_preview(&p).unwrap() { LoadedPreview::Text { raw, truncated, .. } => { assert!(truncated); assert!(!raw.contains('�')); }, _ => panic!("expected text") }
  let p = t.path().join("script.ps1"); fs::write(&p, [0xff,0xfe, b'$' ,0, b'x',0, b'=',0, b'1',0]).unwrap();
  match load_file_preview(&p).unwrap() { LoadedPreview::Text { raw, language, .. } => { assert_eq!(raw, "$x=1"); assert_eq!(language.as_deref(), Some("PowerShell")); }, _ => panic!("expected decoded text") }
  let p = t.path().join("blob.txt"); fs::write(&p, b"abc\0def").unwrap(); assert!(matches!(load_file_preview(&p), Ok(LoadedPreview::Binary { .. })));
 }
}
