//! Pure grid geometry, batching and wire encoders shared by painting and input.
use cm_terminal::{CellSnapshot, ColorSnapshot};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct GridMetrics {
    pub width: f32,
    pub height: f32,
    pub columns: u16,
    pub rows: u16,
}
impl GridMetrics {
    pub fn new(width: f32, height: f32, cell_width: f32, cell_height: f32) -> Self {
        let cell_width = cell_width.max(1.);
        let cell_height = cell_height.max(1.);
        Self { width: cell_width, height: cell_height,
            columns: ((width / cell_width).floor() as u16).clamp(20, 32767),
            rows: ((height / cell_height).floor() as u16).clamp(4, 32767) }
    }
    pub fn cell(self, x: f32, y: f32) -> (usize, usize) {
        ((x / self.width).floor().max(0.) as usize,
            (y / self.height).floor().max(0.) as usize)
    }
    pub fn clamped_cell(self, x: f32, y: f32) -> (usize, usize) {
        let (col, row) = self.cell(x, y);
        (col.min(self.columns as usize - 1), row.min(self.rows as usize - 1))
    }
}

pub(super) fn colors(cell: &CellSnapshot) -> (Option<ColorSnapshot>, Option<ColorSnapshot>) {
    if cell.inverse { (cell.background, cell.foreground) } else { (cell.foreground, cell.background) }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BackgroundRun {
    pub start: usize,
    pub end: usize,
    pub color: Option<ColorSnapshot>,
    pub ansi: Option<u8>,
    pub inverse: bool,
}
pub(super) fn background_runs(cells: &[CellSnapshot]) -> Vec<BackgroundRun> {
    let mut runs: Vec<BackgroundRun> = Vec::new();
    for (index, cell) in cells.iter().enumerate() {
        let color = colors(cell).1;
        let ansi = if cell.inverse {
            cell.fg_ansi
        } else {
            cell.bg_ansi
        };
        if let Some(last) = runs
            .last_mut()
            .filter(|r| r.color == color && r.ansi == ansi && r.inverse == cell.inverse)
        {
            last.end = index + 1;
        } else {
            runs.push(BackgroundRun {
                start: index,
                end: index + 1,
                color,
                ansi,
                inverse: cell.inverse,
            });
        }
    }
    runs
}

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct KeyModifiers { pub control: bool, pub alt: bool, pub shift: bool }

pub(super) fn encode_key(key: &str, m: KeyModifiers, app_cursor: bool) -> Option<Vec<u8>> {
    let modifier = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.control);
    let final_char = match key { "up" => Some('A'), "down" => Some('B'), "right" => Some('C'),
        "left" => Some('D'), "home" => Some('H'), "end" => Some('F'), _ => None };
    if let Some(final_char) = final_char {
        return Some(if modifier > 1 { format!("\x1b[1;{modifier}{final_char}") }
            else if app_cursor { format!("\x1bO{final_char}") }
            else { format!("\x1b[{final_char}") }.into_bytes());
    }
    let tilde = match key { "insert" => Some(2), "delete" => Some(3), "pageup" => Some(5),
        "pagedown" => Some(6), "f5" => Some(15), "f6" => Some(17), "f7" => Some(18),
        "f8" => Some(19), "f9" => Some(20), "f10" => Some(21), "f11" => Some(23), "f12" => Some(24), _ => None };
    if let Some(code) = tilde {
        return Some(if modifier > 1 { format!("\x1b[{code};{modifier}~") }
            else { format!("\x1b[{code}~") }.into_bytes());
    }
    if let Some(code) = match key { "f1" => Some('P'), "f2" => Some('Q'), "f3" => Some('R'), "f4" => Some('S'), _ => None } {
        return Some(if modifier > 1 { format!("\x1b[1;{modifier}{code}") }
            else { format!("\x1bO{code}") }.into_bytes());
    }
    let mut bytes = match key {
        "enter" => vec![b'\r'], "tab" if m.shift => b"\x1b[Z".to_vec(), "tab" => vec![b'\t'],
        "backspace" => vec![if m.control { 8 } else { 127 }], "escape" => vec![27],
        "space" if m.control => vec![0],
        _ if m.control && key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => vec![key.as_bytes()[0].to_ascii_uppercase() - b'@'],
        _ if m.control && matches!(key, "[" | "\\" | "]" | "^" | "_") => vec![key.as_bytes()[0] & 0x1f],
        _ if m.alt && key.chars().count() == 1 => key.as_bytes().to_vec(),
        _ => return None,
    };
    if m.alt { bytes.insert(0, 27); }
    Some(bytes)
}

pub(super) fn mouse_sequence(button: u8, column: usize, row: usize, release: bool,
    sgr: bool, modifiers: KeyModifiers) -> Vec<u8> {
    let code = button + 4 * u8::from(modifiers.shift) + 8 * u8::from(modifiers.alt)
        + 16 * u8::from(modifiers.control);
    if sgr { format!("\x1b[<{code};{};{}{}", column + 1, row + 1, if release { 'm' } else { 'M' }).into_bytes() }
    else { vec![27, b'[', b'M', 32 + if release { 3 } else { code },
        33 + column.min(222) as u8, 33 + row.min(222) as u8] }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cell(color: Option<ColorSnapshot>) -> CellSnapshot {
        CellSnapshot {
            character: 'a',
            combining: vec![],
            wide: false,
            foreground: None,
            background: color,
            fg_ansi: None,
            bg_ansi: None,
            wide_char_spacer: false,
            bold: false,
            italic: false,
            underline: false,
            inverse: false,
        }
    }
    #[test]
    fn grid_floor_clamp_and_pixel_mapping_at_fractional_cell_boundaries() {
        let g = GridMetrics::new(807., 408., 8.25, 18.5);
        assert_eq!((g.columns, g.rows), (97, 22));
        assert_eq!(g.clamped_cell(16.49, 18.5), (1, 1));
        assert_eq!(g.clamped_cell(-100., -1.), (0, 0));
        assert_eq!(g.clamped_cell(9999., 9999.), (96, 21));
        assert_eq!((GridMetrics::new(1., 0., 8., 18.).columns, GridMetrics::new(1., 0., 8., 18.).rows), (20, 4));
    }
    #[test]
    fn adjacent_backgrounds_merge_but_inverse_and_color_boundaries_remain() {
        let red = Some(ColorSnapshot { r: 255, g: 0, b: 0 });
        let mut inverse = cell(None); inverse.inverse = true;
        let runs = background_runs(&[cell(None), cell(None), cell(red), cell(red), inverse]);
        assert_eq!(runs.iter().map(|r| (r.start, r.end)).collect::<Vec<_>>(), [(0,2), (2,4), (4,5)]);
        assert!(background_runs(&[]).is_empty());
    }
    #[test]
    fn application_cursors_modifiers_function_keys_and_all_control_letters() {
        let m = KeyModifiers::default();
        assert_eq!(encode_key("up", m, false).unwrap(), b"\x1b[A");
        assert_eq!(encode_key("up", m, true).unwrap(), b"\x1bOA");
        assert_eq!(encode_key("right", KeyModifiers { control: true, shift: true, ..m }, true).unwrap(), b"\x1b[1;6C");
        for c in b'a'..=b'z' { assert_eq!(encode_key(&(c as char).to_string(), KeyModifiers { control: true, ..m }, false), Some(vec![c - b'a' + 1])); }
        for n in 1..=12 { assert!(encode_key(&format!("f{n}"), m, false).unwrap().starts_with(b"\x1b")); }
        assert_eq!(encode_key("tab", KeyModifiers { shift: true, ..m }, false).unwrap(), b"\x1b[Z");
        assert_eq!(encode_key("space", KeyModifiers { control: true, ..m }, false).unwrap(), [0]);
        assert!(encode_key("中", m, false).is_none());
    }
    #[test]
    fn sgr_mouse_coordinates_are_one_based_and_release_is_lowercase() {
        assert_eq!(mouse_sequence(0, 2, 3, false, true, KeyModifiers::default()), b"\x1b[<0;3;4M");
        assert_eq!(mouse_sequence(0, 2, 3, true, true, KeyModifiers::default()), b"\x1b[<0;3;4m");
        assert_eq!(mouse_sequence(64, 0, 0, false, true, KeyModifiers::default()), b"\x1b[<64;1;1M");
    }
}
