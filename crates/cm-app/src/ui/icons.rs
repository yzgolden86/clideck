//! Embedded, font-free SVG masks and high-DPI CliDeck brand PNG.
//! GPUI requires an explicit `.text_color(...)` tint on each `Svg` element.
use cm_core::presets::find_preset;
use gpui::{AssetSource, Hsla, Img, SharedString, Svg, img, prelude::*, px, svg};
use std::borrow::Cow;

pub(crate) const BRAND_LOGO_PATH: &str = "brand/clideck.png";
const BRAND_LOGO_PNG: &[u8] = include_bytes!("../../../../assets/clideck-128.png");

macro_rules! define_icons {
    ($($name:ident, $size:literal, $body:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub(crate) enum Icon { $($name,)* }
        impl Icon {
            pub const ALL: &'static [Self] = &[$(Self::$name,)*];
            pub fn path(self) -> &'static str { match self {
                $(Self::$name => concat!("icons/", stringify!($name), ".svg"),)*
            }}
            fn source(self) -> &'static str { match self {
                $(Self::$name => concat!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"", $size,
                    "\" height=\"", $size, "\" viewBox=\"0 0 ", $size, " ", $size,
                    "\" fill=\"none\" stroke=\"#000000\" stroke-width=\"1.65\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
                    $body, "</svg>"),)*
            }}
        }
    }
}

define_icons! {
    Folder, "24", r##"<path d="M3 7a2 2 0 0 1 2-2h4.6l2 2H19a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" fill="#000000" fill-opacity="0.14"/>"##;
    FolderOpen, "24", r##"<path d="M3 10.5V7a2 2 0 0 1 2-2h4.6l2 2H19a2 2 0 0 1 2 2v1.5M3.2 11h17.6l-2.3 7.8a1.8 1.8 0 0 1-1.7 1.2H6.2a1.8 1.8 0 0 1-1.7-1.2Z" fill="#000000" fill-opacity="0.14"/>"##;
    FolderPlus, "24", r#"<path d="M3 7a2 2 0 0 1 2-2h4.6l2 2H19a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Zm9 4v6m-3-3h6"/>"#;
    ChevronRight, "24", r#"<path d="m9 6 6 6-6 6"/>"#;
    ChevronDown, "24", r#"<path d="m6 9 6 6 6-6"/>"#;
    Plus, "24", r#"<path d="M12 5v14M5 12h14"/>"#;
    Minus, "24", r#"<path d="M5 12h14"/>"#;
    Search, "24", r#"<circle cx="10.5" cy="10.5" r="6.5"/><path d="m16 16 5 5"/>"#;
    X, "24", r#"<path d="m6 6 12 12M6 18 18 6"/>"#;
    Terminal, "24", r#"<rect x="3" y="4" width="18" height="16" rx="3"/><path d="m7.5 9.5 3 2.5-3 2.5m5.5 0h3.5"/>"#;
    SplitHorizontal, "24", r##"<rect x="3" y="4" width="18" height="16" rx="2.5"/><rect x="5" y="6" width="5.5" height="12" rx="1" fill="#000000" fill-opacity="0.26" stroke="none"/><path d="M12 4v16"/>"##;
    SplitVertical, "24", r##"<rect x="3" y="4" width="18" height="16" rx="2.5"/><rect x="5" y="6" width="14" height="4.5" rx="1" fill="#000000" fill-opacity="0.26" stroke="none"/><path d="M3 12h18"/>"##;
    ExternalLink, "24", r#"<path d="M14 3h7v7m0-7L10 14m0-10H5a2 2 0 0 0-2 2v13a2 2 0 0 0 2 2h13a2 2 0 0 0 2-2v-5"/>"#;
    Maximize, "24", r#"<path d="M8 3H3v5m13-5h5v5M3 16v5h5m13-5v5h-5"/>"#;
    Minimize, "24", r#"<path d="M3 8h5V3m8 0v5h5M8 21v-5H3m18 0h-5v5"/>"#;
    Settings, "24", r#"<path d="m9 3-.6 2.6-2.3 1.3-2.5-.7L2 9l1.9 1.9v2.2L2 15l1.6 2.8 2.5-.7 2.3 1.3L9 21h6l.6-2.6 2.3-1.3 2.5.7L22 15l-1.9-1.9v-2.2L22 9l-1.6-2.8-2.5.7-2.3-1.3L15 3Z"/><circle cx="12" cy="12" r="3"/>"#;
    Command, "24", r#"<path d="M8 8V5a3 3 0 1 0-3 3h14a3 3 0 1 0-3-3v14a3 3 0 1 0 3-3H5a3 3 0 1 0 3 3Z"/>"#;
    Pin, "24", r#"<path d="m15 3 6 6-4 1-3 5v3l-8-8h3l5-3Zm-4 10-7 7"/>"#;
    GitBranch, "24", r#"<circle cx="6" cy="5" r="2"/><circle cx="6" cy="19" r="2"/><circle cx="18" cy="5" r="2"/><path d="M6 7v10m12-10a8 8 0 0 1-8 8H6"/>"#;
    AlertTriangle, "24", r#"<path d="m12 3 10 18H2Zm0 6v5m0 3v.1"/>"#;
    PanelLeftClose, "24", r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M9 4v16m6.5-11.5L12 12l3.5 3.5"/>"#;
    PanelLeftOpen, "24", r#"<rect x="3" y="4" width="18" height="16" rx="2.5"/><path d="M9 4v16m3.5-11.5L16 12l-3.5 3.5"/>"#;
    Link, "24", r#"<path d="m10 13 4-4m-7 6-1 1a4 4 0 0 0 6 6l4-4a4 4 0 0 0 0-6m1-3 1-1a4 4 0 0 0-6-6L8 6a4 4 0 0 0 0 6"/>"#;
    Check, "24", r#"<path d="m5 12 4 4L19 6"/>"#;
    Copy, "24", r#"<rect x="8" y="8" width="13" height="13" rx="2"/><path d="M16 8V3H3v13h5"/>"#;
    Trash, "24", r#"<path d="M3 6h18M9 6V3h6v3M5 6l1 15h12l1-15M10 10v7m4-7v7"/>"#;
    Edit, "24", r#"<path d="m16 3 5 5L9 20l-6 1 1-6Zm-2 2 5 5"/>"#;
    RotateCw, "24", r#"<path d="M20 10a8 8 0 1 0-1 8m1-15v7h-7"/>"#;
    FolderSearch, "24", r#"<path d="M10 20H3V7a2 2 0 0 1 2-2h5l2 2h7a2 2 0 0 1 2 2v2"/><circle cx="16" cy="16" r="4"/><path d="m19 19 3 3"/>"#;
    ArrowUp, "24", r#"<path d="M12 20V4m-7 7 7-7 7 7"/>"#;
    ArrowDown, "24", r#"<path d="M12 4v16m-7-7 7 7 7-7"/>"#;
    Move, "24", r#"<path d="M12 3v18M3 12h18M9 6l3-3 3 3M9 18l3 3 3-3M6 9l-3 3 3 3m12-6 3 3-3 3"/>"#;
    Palette, "24", r##"<path d="M12 3a9 9 0 1 0 0 18h1a2 2 0 0 0 1-3 2 2 0 0 1 2-3h2a3 3 0 0 0 3-3 9 9 0 0 0-9-9Z" fill="#000000" fill-opacity="0.14"/><circle cx="7.5" cy="11" r="1.2" fill="#000000" stroke="none"/><circle cx="10.5" cy="7.5" r="1.2" fill="#000000" stroke="none"/><circle cx="15" cy="8.5" r="1.2" fill="#000000" stroke="none"/>"##;
    Sliders, "24", r##"<path d="M4 6h16M4 12h16M4 18h16"/><circle cx="9" cy="6" r="2" fill="#000000"/><circle cx="15" cy="12" r="2" fill="#000000"/><circle cx="11" cy="18" r="2" fill="#000000"/>"##;
    Keyboard, "24", r##"<rect x="2.5" y="5" width="19" height="14" rx="2.5" fill="#000000" fill-opacity="0.12"/><path d="M6.5 9.5h1m3 0h1m3 0h1m3 0h1M6.5 13h1m3 0h1m3 0h1m3 0h1M8 16h8"/>"##;
    Database, "24", r##"<ellipse cx="12" cy="6" rx="8" ry="3" fill="#000000" fill-opacity="0.15"/><path d="M4 6v12c0 1.66 3.58 3 8 3s8-1.34 8-3V6M4 12c0 1.66 3.58 3 8 3s8-1.34 8-3"/>"##;
    Sun, "24", r#"<circle cx="12" cy="12" r="4"/><path d="M12 2v2.5M12 19.5V22M4.9 4.9l1.8 1.8m10.6 10.6 1.8 1.8M2 12h2.5M19.5 12H22M4.9 19.1l1.8-1.8m10.6-10.6 1.8-1.8"/>"#;
    Moon, "24", r##"<path d="M19.5 14.5A8 8 0 0 1 9.5 4.5a8.5 8.5 0 1 0 10 10Z" fill="#000000" fill-opacity="0.15"/>"##;
    Image, "24", r##"<rect x="3" y="4" width="18" height="16" rx="2.5" fill="#000000" fill-opacity="0.12"/><circle cx="8.5" cy="9.5" r="1.5" fill="#000000" stroke="none"/><path d="m21 15-4.5-4.5a1.5 1.5 0 0 0-2.1 0L7 18"/>"##;
    Bot, "24", r##"<rect x="4" y="8" width="16" height="12" rx="3" fill="#000000" fill-opacity="0.14"/><path d="M12 4v4M9 13v2m6-2v2M2 14h2m16 0h2"/><circle cx="12" cy="3.5" r="1"/>"##;
    Zap, "24", r##"<path d="M13 2 4 14h7l-1 8 9-12h-7Z" fill="#000000" fill-opacity="0.16"/>"##;
    Merge, "24", r#"<path d="M8 6h8M4 12h16M8 18h8M6 9l-3 3 3 3m12-6 3 3-3 3"/>"#;
    Timeline, "24", r##"<circle cx="6" cy="6" r="2" fill="#000000" fill-opacity="0.18"/><circle cx="6" cy="12" r="2" fill="#000000" fill-opacity="0.18"/><circle cx="6" cy="18" r="2" fill="#000000" fill-opacity="0.18"/><path d="M6 8v2m0 4v2m5-10h9m-9 6h7m-7 6h9"/>"##;
    WinMinimize, "16", r#"<path d="M3 8.5h10" stroke-width="1.2"/>"#;
    WinMaximize, "16", r#"<path d="M3.5 3.5h9v9h-9Z" stroke-width="1.2"/>"#;
    WinRestore, "16", r#"<path d="M5.5 5.5v-3h8v8h-3m-8-5h8v8h-8Z" stroke-width="1.2"/>"#;
    WinClose, "16", r#"<path d="m3.5 3.5 9 9m-9 0 9-9" stroke-width="1.2"/>"#;
    CliClaude, "24", r#"<path d="M12 3v18M3 12h18M5.6 5.6l12.8 12.8m0-12.8L5.6 18.4M8.6 3.7l6.8 16.6m-11.7-11 16.6 5.4M3.7 15.4l16.6-6.8M8.6 20.3l6.8-16.6" stroke-width="2.2"/>"#;
    CliCodex, "24", r#"<path d="M12 3 4.2 7.5v9L12 21l7.8-4.5v-9ZM12 3v9l7.8 4.5M4.2 7.5 12 12v9m7.8-13.5L12 12l-7.8 4.5" stroke-width="2"/><path d="m8 9.7 4-2.3 4 2.3v4.6l-4 2.3-4-2.3Z"/>"#;
    CliGemini, "24", r##"<path d="M12 3c1.2 5.8 3.2 7.8 9 9-5.8 1.2-7.8 3.2-9 9-1.2-5.8-3.2-7.8-9-9 5.8-1.2 7.8-3.2 9-9Z" fill="#000000" stroke="none"/>"##;
    CliAgy, "24", r#"<path d="m4 19 8-15 8 15M8 14h8" stroke-width="2.5"/><path d="M3 14C3 4 19 3 21 10m0 0-3-2m3 2-1-4"/>"#;
    CliOpencode, "24", r#"<path d="M4 4h16v16H4Zm4 4h8v8H8Zm-4 8 4-4m8 0 4-4" stroke-width="2.2"/>"#;
    CliKimi, "24", r##"<path d="M16 4A8.5 8.5 0 1 0 20 16a8 8 0 0 1-4-12Z" fill="#000000" stroke="none"/><path d="m18 3 .8 2.2L21 6l-2.2.8L18 9l-.8-2.2L15 6l2.2-.8Z" fill="#000000" stroke="none"/>"##;
    CliQwen, "24", r##"<path d="m12 3 2.6 5.2 5.9-2-2 5.8 2.5 4.2-5.5.1L12 21l-2.6-4.7-5.6-.1L6.5 12l-2-5.8 5.9 2Z" stroke-width="1.9"/><path d="m12 8 4 4-4 4-4-4Z" fill="#000000"/>"##;
    CliPi, "24", r#"<path d="M4 7c3-2 10 0 16-1M9 7 7 20m9-13-1 10c0 3 3 3 5 1" stroke-width="2.6"/>"#;
    CliCopilot, "24", r#"<path d="M5 8V5l7-2 7 2v3M3 10c0-2 8-3 9 1 1-4 9-3 9-1v6c0 3-7 4-9 1-2 3-9 2-9-1Z"/><path d="M7 11v4m10-4v4M8 21h8" stroke-width="2"/>"#;
    CliGrok, "24", r#"<path d="M19 8a8 8 0 1 0-4 12M4 20 20 4m-9 9h8l-8 8" stroke-width="2.3"/>"#;
    CliDeepseek, "24", r##"<path d="M3 12c5 4 6-8 11-5 2 1 3 3 7-2-1 6-2 12-8 14-5 2-8-2-10-7Z" fill="#000000" stroke="none"/><path d="m12 12 3 1m3-5 2-5"/>"##;
    CliShell, "24", r#"<path d="m5 8 4.5 4L5 16m6.5 0h7.5" stroke-width="2.2"/>"#;
}

pub struct EmbeddedAssets;
impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if path == BRAND_LOGO_PATH {
            return Ok(Some(Cow::Borrowed(BRAND_LOGO_PNG)));
        }
        Ok(Icon::ALL
            .iter()
            .find(|i| i.path() == path)
            .map(|i| Cow::Borrowed(i.source().as_bytes())))
    }
    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let mut items: Vec<SharedString> = Icon::ALL
            .iter()
            .filter(|i| i.path().starts_with(path))
            .map(|i| i.path().into())
            .collect();
        if BRAND_LOGO_PATH.starts_with(path) {
            items.push(BRAND_LOGO_PATH.into());
        }
        Ok(items)
    }
}

pub(crate) fn icon(mark: Icon, size: f32, color: Hsla) -> Svg {
    svg()
        .path(mark.path())
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .text_color(color)
}

pub(crate) fn clideck_logo(size: f32) -> Img {
    img(BRAND_LOGO_PATH)
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
}

pub(crate) fn cli_icon_for(cli_tool: &str) -> Icon {
    match find_preset(cli_tool).map(|p| p.id) {
        Some("claude") => Icon::CliClaude,
        Some("codex") => Icon::CliCodex,
        Some("gemini") => Icon::CliGemini,
        Some("agy") => Icon::CliAgy,
        Some("opencode") => Icon::CliOpencode,
        Some("kimi") => Icon::CliKimi,
        Some("qwen") => Icon::CliQwen,
        Some("pi") => Icon::CliPi,
        Some("copilot") => Icon::CliCopilot,
        Some("grok") => Icon::CliGrok,
        Some("dsh-tui") => Icon::CliDeepseek,
        _ => Icon::CliShell,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_icon_is_embedded_font_free_and_uses_an_explicit_viewbox() {
        let assets = EmbeddedAssets;
        assert_eq!(assets.list("icons/").unwrap().len(), Icon::ALL.len());
        for mark in Icon::ALL {
            let bytes = assets.load(mark.path()).unwrap().unwrap();
            let svg = std::str::from_utf8(&bytes).unwrap();
            assert!(svg.starts_with("<svg"), "{mark:?}");
            assert!(svg.contains("viewBox=\"0 0 ") && svg.contains("xmlns="));
            assert!(svg.contains("width=") && svg.contains("height="));
            assert!(svg.contains("#000000") && !svg.contains("<text"));
        }
        let png = assets.load(BRAND_LOGO_PATH).unwrap().unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(assets.load("icons/missing.svg").unwrap().is_none());
    }
    #[test]
    fn brands_match_presets_including_windows_paths_and_legacy_aliases() {
        use cm_core::presets::CLI_PRESETS;
        let marks: Vec<_> = CLI_PRESETS.iter().map(|p| cli_icon_for(p.command)).collect();
        for (index, mark) in marks.iter().enumerate() {
            assert!(!marks[..index].contains(mark));
        }
        assert_eq!(cli_icon_for(r"C:\tools\codex.cmd"), Icon::CliCodex);
        assert_eq!(cli_icon_for("deepseek-harness"), Icon::CliDeepseek);
        assert_eq!(cli_icon_for("unknown-tool"), Icon::CliShell);
    }
}
