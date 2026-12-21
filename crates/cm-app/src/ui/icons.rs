//! Embedded Fluent UI PNGs, font-free SVG masks, and high-DPI CliDeck brand assets.
//! GPUI requires an explicit `.text_color(...)` tint on each `Svg` element.
use super::theme::Theme;
use cm_core::presets::find_preset;
use gpui::{
    AnyElement, AssetSource, BoxShadow, FontWeight, Hsla, Img, SharedString, Svg, div, hsla, img,
    point, prelude::*, px, rgb, svg,
};
use std::borrow::Cow;

pub(crate) const BRAND_LOGO_PATH: &str = "brand/clideck.png";
const BRAND_LOGO_PNG: &[u8] = include_bytes!("../../../../assets/clideck-128.png");
pub(crate) const BRAND_LOGO_SM_PATH: &str = "brand/clideck-sm.png";
const BRAND_LOGO_SM_PNG: &[u8] = include_bytes!("../../../../assets/clideck-48.png");

/// Multi-color gradient brand PNGs supersampled to 36x36 for crisp DirectX 11 sampling.
/// Monochrome brands render via pure vector SVG (`svg()`) directly at target device pixels.
const BRAND_PNG_ASSETS: &[(&str, &[u8])] = &[
    (
        "brands/antigravity.png",
        include_bytes!("../../../../assets/brands/antigravity.png"),
    ),
    (
        "brands/kimi-dark.png",
        include_bytes!("../../../../assets/brands/kimi-dark.png"),
    ),
    (
        "brands/kimi-light.png",
        include_bytes!("../../../../assets/brands/kimi-light.png"),
    ),
];

const UI_PNG_ASSETS: &[(&str, &[u8])] = &[
    (
        "ui/folder.png",
        include_bytes!("../../../../assets/ui/folder.png"),
    ),
    (
        "ui/folder-open.png",
        include_bytes!("../../../../assets/ui/folder-open.png"),
    ),
    (
        "ui/folder-plus.png",
        include_bytes!("../../../../assets/ui/folder-plus.png"),
    ),
    (
        "ui/folder-search.png",
        include_bytes!("../../../../assets/ui/folder-search.png"),
    ),
    (
        "ui/paperclip.png",
        include_bytes!("../../../../assets/ui/paperclip.png"),
    ),
    (
        "ui/timeline.png",
        include_bytes!("../../../../assets/ui/timeline.png"),
    ),
    ("ui/file.png", include_bytes!("../../../../assets/ui/file.png")),
    (
        "ui/file-text.png",
        include_bytes!("../../../../assets/ui/file-text.png"),
    ),
    (
        "ui/file-code.png",
        include_bytes!("../../../../assets/ui/file-code.png"),
    ),
    (
        "ui/image.png",
        include_bytes!("../../../../assets/ui/image.png"),
    ),
    (
        "ui/bookmark.png",
        include_bytes!("../../../../assets/ui/bookmark.png"),
    ),
    (
        "ui/command.png",
        include_bytes!("../../../../assets/ui/command.png"),
    ),
    ("ui/sun.png", include_bytes!("../../../../assets/ui/sun.png")),
    ("ui/moon.png", include_bytes!("../../../../assets/ui/moon.png")),
    (
        "ui/settings.png",
        include_bytes!("../../../../assets/ui/settings.png"),
    ),
    (
        "ui/palette.png",
        include_bytes!("../../../../assets/ui/palette.png"),
    ),
    (
        "ui/database.png",
        include_bytes!("../../../../assets/ui/database.png"),
    ),
    ("ui/bot.png", include_bytes!("../../../../assets/ui/bot.png")),
    ("ui/cpu.png", include_bytes!("../../../../assets/ui/cpu.png")),
    (
        "ui/terminal.png",
        include_bytes!("../../../../assets/ui/terminal.png"),
    ),
    (
        "ui/history.png",
        include_bytes!("../../../../assets/ui/history.png"),
    ),
    ("ui/link.png", include_bytes!("../../../../assets/ui/link.png")),
    ("ui/zap.png", include_bytes!("../../../../assets/ui/zap.png")),
    ("ui/pin.png", include_bytes!("../../../../assets/ui/pin.png")),
    (
        "ui/git-branch.png",
        include_bytes!("../../../../assets/ui/git-branch.png"),
    ),
    (
        "ui/alert-triangle.png",
        include_bytes!("../../../../assets/ui/alert-triangle.png"),
    ),
    (
        "ui/globe.png",
        include_bytes!("../../../../assets/ui/globe.png"),
    ),
    (
        "ui/trash.png",
        include_bytes!("../../../../assets/ui/trash.png"),
    ),
    (
        "ui/rotate-cw.png",
        include_bytes!("../../../../assets/ui/rotate-cw.png"),
    ),
    (
        "ui/split-horizontal.png",
        include_bytes!("../../../../assets/ui/split-horizontal.png"),
    ),
    (
        "ui/split-vertical.png",
        include_bytes!("../../../../assets/ui/split-vertical.png"),
    ),
    (
        "ui/search.png",
        include_bytes!("../../../../assets/ui/search.png"),
    ),
    (
        "ui/external-link.png",
        include_bytes!("../../../../assets/ui/external-link.png"),
    ),
    ("ui/copy.png", include_bytes!("../../../../assets/ui/copy.png")),
    (
        "ui/clipboard.png",
        include_bytes!("../../../../assets/ui/clipboard.png"),
    ),
    (
        "ui/select-all.png",
        include_bytes!("../../../../assets/ui/select-all.png"),
    ),
    ("ui/edit.png", include_bytes!("../../../../assets/ui/edit.png")),
    ("ui/play.png", include_bytes!("../../../../assets/ui/play.png")),
    (
        "ui/keyboard.png",
        include_bytes!("../../../../assets/ui/keyboard.png"),
    ),
    (
        "ui/sliders.png",
        include_bytes!("../../../../assets/ui/sliders.png"),
    ),
    ("ui/merge.png", include_bytes!("../../../../assets/ui/merge.png")),
    ("ui/eye.png", include_bytes!("../../../../assets/ui/eye.png")),
    ("ui/move.png", include_bytes!("../../../../assets/ui/move.png")),
    (
        "ui/panel-left-close.png",
        include_bytes!("../../../../assets/ui/panel-left-close.png"),
    ),
    (
        "ui/panel-left-open.png",
        include_bytes!("../../../../assets/ui/panel-left-open.png"),
    ),
    (
        "ui/maximize.png",
        include_bytes!("../../../../assets/ui/maximize.png"),
    ),
    (
        "ui/minimize.png",
        include_bytes!("../../../../assets/ui/minimize.png"),
    ),
];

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
                    "\" fill=\"none\" stroke=\"#000000\" stroke-width=\"1.78\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
                    $body, "</svg>"),)*
            }}
        }
    }
}

define_icons! {
    Bookmark, "24", r##"<path d="M6.25 4.25A1.75 1.75 0 0 1 8 2.5h8a1.75 1.75 0 0 1 1.75 1.75v17.25L12 17.5l-5.75 4Z" fill="#000000" fill-opacity="0.24"/>"##;
    Folder, "24", r##"<path d="M3.5 7.4A2.4 2.4 0 0 1 5.9 5h3.55a2 2 0 0 1 1.48.66l1.12 1.24h6.05a2.4 2.4 0 0 1 2.4 2.4v7.9a2.4 2.4 0 0 1-2.4 2.4H5.9a2.4 2.4 0 0 1-2.4-2.4Z" fill="#000000" fill-opacity="0.28"/>"##;
    FolderOpen, "24", r##"<path d="M3.5 9.8V7.3A2.3 2.3 0 0 1 5.8 5h3.6a1.9 1.9 0 0 1 1.42.63l1.08 1.22h6.3a2.3 2.3 0 0 1 2.3 2.3v.65" fill="#000000" fill-opacity="0.23"/><path d="M3.2 10.9a1.4 1.4 0 0 1 1.37-1.1h14.86a1.4 1.4 0 0 1 1.35 1.74l-1.56 6.3a2 2 0 0 1-1.94 1.56H6.72a2 2 0 0 1-1.94-1.56Z" fill="#000000" fill-opacity="0.30"/>"##;
    FolderPlus, "24", r##"<path d="M3.5 7.4A2.3 2.3 0 0 1 5.8 5.1h3.6l1.9 2.1h6.9a2.3 2.3 0 0 1 2.3 2.3v7.8a2.3 2.3 0 0 1-2.3 2.3H5.8a2.3 2.3 0 0 1-2.3-2.3Z" fill="#000000" fill-opacity="0.27"/><path d="M12 11v5.5m-2.75-2.75h5.5"/>"##;
    ChevronRight, "24", r#"<path d="m9.5 6.8 5.2 5.2-5.2 5.2"/>"#;
    ChevronLeft, "24", r#"<path d="m14.5 6.8-5.2 5.2 5.2 5.2"/>"#;
    File, "24", r##"<path d="M6 3.75h7.5L18.25 8.5v11A1.75 1.75 0 0 1 16.5 21.25h-10.5A1.75 1.75 0 0 1 4.25 19.5V5.5A1.75 1.75 0 0 1 6 3.75Z" fill="#000000" fill-opacity="0.25"/><path d="M13.25 3.75V8.5h4.75"/>"##;
    FileText, "24", r##"<path d="M6 3.75h7.5L18.25 8.5v11A1.75 1.75 0 0 1 16.5 21.25h-10.5A1.75 1.75 0 0 1 4.25 19.5V5.5A1.75 1.75 0 0 1 6 3.75Z" fill="#000000" fill-opacity="0.25"/><path d="M13.25 3.75V8.5h4.75M8 12.25h8M8 15.5h5.5"/>"##;
    FileCode, "24", r##"<path d="M6 3.75h7.5L18.25 8.5v11A1.75 1.75 0 0 1 16.5 21.25h-10.5A1.75 1.75 0 0 1 4.25 19.5V5.5A1.75 1.75 0 0 1 6 3.75Z" fill="#000000" fill-opacity="0.25"/><path d="M13.25 3.75V8.5h4.75m-8.1 4.1-2.15 2.15 2.15 2.15m4.2-4.3 2.15 2.15-2.15 2.15"/>"##;
    ChevronDown, "24", r#"<path d="m6.8 9.5 5.2 5.2 5.2-5.2"/>"#;
    ChevronUp, "24", r#"<path d="m6.8 14.5 5.2-5.2 5.2 5.2"/>"#;
    History, "24", r##"<path d="M3.75 12a8.25 8.25 0 1 0 2.4-5.85L3.75 8.5"/><path d="M3.75 4.25V8.5H8"/><path d="M12 7.75V12l2.9 1.7"/>"##;
    Cpu, "24", r##"<rect x="5.5" y="5.5" width="13" height="13" rx="2.6" fill="#000000" fill-opacity="0.10"/><rect x="9.5" y="9.5" width="5" height="5" rx="1" fill="#000000" fill-opacity="0.22" stroke="none"/><path d="M9.5 3v2.5m5-2.5v2.5m-5 13V21m5-2.5V21M3 9.5h2.5M3 14.5h2.5m13-5H21m-2.5 5H21"/>"##;
    Plus, "24", r#"<path d="M12 5v14M5 12h14" stroke-width="2.05"/>"#;
    Minus, "24", r#"<path d="M5.5 12h13" stroke-width="2.05"/>"#;
    Play, "24", r##"<path d="M7.4 5.6a1.4 1.4 0 0 1 2.1-1.2l9.4 6.2a1.4 1.4 0 0 1 0 2.4l-9.4 6.2a1.4 1.4 0 0 1-2.1-1.2Z" fill="#000000" fill-opacity="0.27"/>"##;
    Search, "24", r##"<circle cx="10.2" cy="10.2" r="5.6" fill="#000000" fill-opacity="0.25"/><path d="m14.4 14.4 5.1 5.1"/>"##;
    X, "24", r#"<path d="m6.75 6.75 10.5 10.5m0-10.5-10.5 10.5"/>"#;
    Terminal, "24", r##"<rect x="3.25" y="4.5" width="17.5" height="15" rx="3.4" fill="#000000" fill-opacity="0.26"/><path d="m7.75 9.6 2.9 2.4-2.9 2.4m4.75.1h3.75" stroke-width="1.78"/>"##;
    SplitHorizontal, "24", r##"<rect x="4" y="4.25" width="16" height="15.5" rx="3" fill="#000000" fill-opacity="0.23"/><rect x="6" y="6.25" width="4.8" height="11.5" rx="1.1" fill="#000000" fill-opacity="0.30" stroke="none"/><path d="M12 4.75v14.5"/>"##;
    SplitVertical, "24", r##"<rect x="4" y="4.25" width="16" height="15.5" rx="3" fill="#000000" fill-opacity="0.23"/><rect x="6" y="6.25" width="12" height="4.8" rx="1.1" fill="#000000" fill-opacity="0.30" stroke="none"/><path d="M4.75 12h14.5"/>"##;
    ExternalLink, "24", r##"<rect x="4.5" y="6.5" width="13" height="13" rx="2.4" fill="#000000" fill-opacity="0.25" stroke="none"/><path d="M14.5 4.25h5.25V9.5m0-5.25-9.25 9.25m-.5-6.75H6.5a2 2 0 0 0-2 2v8.75a2 2 0 0 0 2 2h8.75a2 2 0 0 0 2-2V14"/>"##;
    Maximize, "24", r#"<path d="M8.5 4.75H5.25a.5.5 0 0 0-.5.5V8.5m10.75-3.75h3.25a.5.5 0 0 1 .5.5V8.5M4.75 15.5v3.25a.5.5 0 0 0 .5.5H8.5m10.75-3.75v3.25a.5.5 0 0 1-.5.5H15.5"/>"#;
    Minimize, "24", r#"<path d="M4.75 8.25H8a.5.5 0 0 0 .5-.5V4.75m7 0v3a.5.5 0 0 0 .5.5h3.25M8.5 19.25V16a.5.5 0 0 0-.5-.5H4.75m14.5 0H16a.5.5 0 0 0-.5.5v3.25"/>"#;
    Settings, "24", r##"<path d="m9.2 3.4-.55 2.4-2.2 1.25-2.35-.65L2.5 9.1l1.8 1.8v2.2l-1.8 1.8 1.6 2.7 2.35-.65 2.2 1.25.55 2.4h5.6l.55-2.4 2.2-1.25 2.35.65 1.6-2.7-1.8-1.8v-2.2l1.8-1.8-1.6-2.7-2.35.65-2.2-1.25-.55-2.4Z" fill="#000000" fill-opacity="0.25"/><circle cx="12" cy="12" r="2.9"/>"##;
    Command, "24", r#"<path d="M8 8V5.5a2.5 2.5 0 1 0-2.5 2.5h13A2.5 2.5 0 1 0 16 5.5v13a2.5 2.5 0 1 0 2.5-2.5h-13A2.5 2.5 0 1 0 8 18.5Z"/>"#;
    Pin, "24", r##"<path d="m14.8 3.2 6 6-3.8 1.1-2.9 4.7v2.8l-7.9-7.9h2.8l4.7-2.9Z" fill="#000000" fill-opacity="0.20"/><path d="m10.5 13.5-6.5 6.5"/>"##;
    GitBranch, "24", r#"<circle cx="6" cy="5.5" r="2"/><circle cx="6" cy="18.5" r="2"/><circle cx="18" cy="5.5" r="2"/><path d="M6 7.5v9m12-9a8 8 0 0 1-8 8H6"/>"#;
    AlertTriangle, "24", r##"<path d="M10.4 4.2a1.8 1.8 0 0 1 3.2 0l7.4 13.2a1.8 1.8 0 0 1-1.6 2.6H4.6A1.8 1.8 0 0 1 3 17.4Z" fill="#000000" fill-opacity="0.16"/><path d="M12 9.5v4.2"/><circle cx="12" cy="16.8" r="1" fill="#000000" stroke="none"/>"##;
    PanelLeftClose, "24", r##"<rect x="3" y="4" width="18" height="16" rx="3" fill="#000000" fill-opacity="0.25"/><rect x="4.8" y="5.8" width="4.4" height="12.4" rx="1.2" fill="#000000" fill-opacity="0.32" stroke="none"/><path d="M10.5 4v16m5.2-11-3 3 3 3"/>"##;
    PanelLeftOpen, "24", r##"<rect x="3" y="4" width="18" height="16" rx="3" fill="#000000" fill-opacity="0.25"/><rect x="4.8" y="5.8" width="4.4" height="12.4" rx="1.2" fill="#000000" fill-opacity="0.32" stroke="none"/><path d="M10.5 4v16m3-11 3 3-3 3"/>"##;
    Link, "24", r#"<path d="m10 13 4-4m-7 6-1 1a4 4 0 0 0 6 6l4-4a4 4 0 0 0 0-6m1-3 1-1a4 4 0 0 0-6-6L8 6a4 4 0 0 0 0 6"/>"#;
    Globe, "24", r##"<circle cx="12" cy="12" r="9" fill="#000000" fill-opacity="0.24"/><ellipse cx="12" cy="12" rx="4" ry="9"/><path d="M3.5 9h17M3.5 15h17"/>"##;
    Paperclip, "24", r#"<path d="m14.8 7.2-5.9 5.9a2.1 2.1 0 1 0 3 3l6.4-6.4a4.2 4.2 0 1 0-6-6l-6.6 6.6a6.3 6.3 0 1 0 8.9 8.9l5.4-5.4"/>"#;
    Eye, "24", r##"<path d="M2.5 12s3.5-6.25 9.5-6.25S21.5 12 21.5 12s-3.5 6.25-9.5 6.25S2.5 12 2.5 12Z" fill="#000000" fill-opacity="0.25"/><circle cx="12" cy="12" r="2.75"/>"##;
    Check, "24", r#"<path d="m5.25 12.5 4.1 4.1L18.75 7.2" stroke-width="2.1"/>"#;
    Copy, "24", r##"<rect x="8.75" y="8.75" width="11.5" height="11.5" rx="2.3" fill="#000000" fill-opacity="0.26"/><path d="M15.25 8.75V5.75a2 2 0 0 0-2-2h-7.5a2 2 0 0 0-2 2v7.5a2 2 0 0 0 2 2h3"/>"##;
    Clipboard, "24", r##"<rect x="5.25" y="5.25" width="13.5" height="15.5" rx="2.4" fill="#000000" fill-opacity="0.26"/><rect x="8.75" y="3.25" width="6.5" height="3.25" rx="1.1" fill="#000000" fill-opacity="0.32"/><path d="M9 12h6m-6 3.75h4"/>"##;
    SelectAll, "24", r##"<rect x="4" y="4" width="16" height="16" rx="2.5" stroke-dasharray="3 2.5"/><rect x="8" y="8" width="8" height="8" rx="1.2" fill="#000000" fill-opacity="0.32"/>"##;
    Trash, "24", r##"<path d="M5.5 6.5h13l-.9 13a2 2 0 0 1-2 1.8H8.4a2 2 0 0 1-2-1.8Z" fill="#000000" fill-opacity="0.16"/><path d="M3.5 6.5h17M9 6.5V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2.5M10 11v6m4-6v6"/>"##;
    Edit, "24", r##"<path d="m15.8 3.6 4.6 4.6L9.2 19.4l-5.2 1 1-5.2Z" fill="#000000" fill-opacity="0.27"/><path d="m13.8 5.6 4.6 4.6"/>"##;
    RotateCw, "24", r#"<path d="M20 10a8 8 0 1 0-1.2 8.2M20 4.5V10h-5.5"/>"#;
    FolderSearch, "24", r##"<path d="M10.5 19.5H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h4.4l2 2H19a2 2 0 0 1 2 2v1.5" fill="#000000" fill-opacity="0.14"/><circle cx="16" cy="16" r="3.6" fill="#000000" fill-opacity="0.16"/><path d="m18.8 18.8 2.7 2.7"/>"##;
    ArrowUp, "24", r#"<path d="M12 19.5v-15m-6 6 6-6 6 6"/>"#;
    ArrowDown, "24", r#"<path d="M12 4.5v15m-6-6 6 6 6-6"/>"#;
    Move, "24", r##"<rect x="8.5" y="8.5" width="7" height="7" rx="1.5" fill="#000000" fill-opacity="0.18" stroke="none"/><path d="M12 3.5v17M3.5 12h17M9.2 6.3 12 3.5l2.8 2.8M9.2 17.7 12 20.5l2.8-2.8M6.3 9.2 3.5 12l2.8 2.8m11.4-5.6L20.5 12l-2.8 2.8"/>"##;
    Palette, "24", r##"<path d="M12 3a9 9 0 1 0 0 18h1a2 2 0 0 0 1-3 2 2 0 0 1 2-3h2a3 3 0 0 0 3-3 9 9 0 0 0-9-9Z" fill="#000000" fill-opacity="0.16"/><circle cx="7.5" cy="11" r="1.2" fill="#000000" stroke="none"/><circle cx="10.5" cy="7.5" r="1.2" fill="#000000" stroke="none"/><circle cx="15" cy="8.5" r="1.2" fill="#000000" stroke="none"/>"##;
    Sliders, "24", r##"<path d="M4 6h16M4 12h16M4 18h16"/><circle cx="9" cy="6" r="2" fill="#000000"/><circle cx="15" cy="12" r="2" fill="#000000"/><circle cx="11" cy="18" r="2" fill="#000000"/>"##;
    Keyboard, "24", r##"<rect x="2.5" y="5" width="19" height="14" rx="2.5" fill="#000000" fill-opacity="0.27"/><path d="M6.5 9.5h1m3 0h1m3 0h1m3 0h1M6.5 13h1m3 0h1m3 0h1m3 0h1M8 16h8"/>"##;
    Database, "24", r##"<ellipse cx="12" cy="6" rx="8" ry="3" fill="#000000" fill-opacity="0.18"/><path d="M4 6v12c0 1.66 3.58 3 8 3s8-1.34 8-3V6M4 12c0 1.66 3.58 3 8 3s8-1.34 8-3"/>"##;
    Sun, "24", r##"<circle cx="12" cy="12" r="4" fill="#000000" fill-opacity="0.18"/><path d="M12 2.5v2.3M12 19.2v2.3M5.3 5.3l1.6 1.6m10.2 10.2 1.6 1.6M2.5 12h2.3M19.2 12h2.3M5.3 18.7l1.6-1.6m10.2-10.2 1.6-1.6"/>"##;
    Moon, "24", r##"<path d="M19.5 14.5A8 8 0 0 1 9.5 4.5a8.5 8.5 0 1 0 10 10Z" fill="#000000" fill-opacity="0.18"/>"##;
    Image, "24", r##"<rect x="3" y="4" width="18" height="16" rx="2.8" fill="#000000" fill-opacity="0.14"/><circle cx="8.5" cy="9.5" r="1.5" fill="#000000" stroke="none"/><path d="m21 15-4.5-4.5a1.5 1.5 0 0 0-2.1 0L7 18"/>"##;
    Bot, "24", r##"<rect x="4" y="8" width="16" height="12" rx="3.2" fill="#000000" fill-opacity="0.16"/><path d="M12 4v4M9 13v2m6-2v2M2 14h2m16 0h2"/><circle cx="12" cy="3.5" r="1"/>"##;
    Zap, "24", r##"<path d="M13 2 4 14h7l-1 8 9-12h-7Z" fill="#000000" fill-opacity="0.20"/>"##;
    Merge, "24", r#"<path d="M8 6h8M4 12h16M8 18h8M6 9l-3 3 3 3m12-6 3 3-3 3"/>"#;
    Timeline, "24", r##"<circle cx="6.5" cy="6.5" r="1.5" fill="#000000" fill-opacity="0.16"/><circle cx="6.5" cy="12" r="1.5" fill="#000000" fill-opacity="0.16"/><circle cx="6.5" cy="17.5" r="1.5" fill="#000000" fill-opacity="0.16"/><path d="M6.5 8v2.5m0 3V16m4.75-9.5h8m-8 5.5h6.5m-6.5 5.5h8"/>"##;
    MoreHorizontal, "24", r##"<circle cx="6.25" cy="12" r="1.75" fill="#000000" stroke="none"/><circle cx="12" cy="12" r="1.75" fill="#000000" stroke="none"/><circle cx="17.75" cy="12" r="1.75" fill="#000000" stroke="none"/>"##;
    WinMinimize, "16", r#"<path d="M3 8.5h10" stroke-width="1.25"/>"#;
    WinMaximize, "16", r#"<path d="M3.5 3.5h9v9h-9Z" stroke-width="1.25"/>"#;
    WinRestore, "16", r#"<path d="M5.5 5.5v-3h8v8h-3m-8-5h8v8h-8Z" stroke-width="1.25"/>"#;
    WinClose, "16", r#"<path d="m3.5 3.5 9 9m-9 0 9-9" stroke-width="1.25"/>"#;
    // Authentic MIT-licensed AI agent brand marks (from @lobehub/icons), inset to 20/24 safe area for visual parity.
    CliClaude, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M4.709 15.955l4.72-2.647.08-.23-.08-.128H9.2l-.79-.048-2.698-.073-2.339-.097-2.266-.122-.571-.121L0 11.784l.055-.352.48-.321.686.06 1.52.103 2.278.158 1.652.097 2.449.255h.389l.055-.157-.134-.098-.103-.097-2.358-1.596-2.552-1.688-1.336-.972-.724-.491-.364-.462-.158-1.008.656-.722.881.06.225.061.893.686 1.908 1.476 2.491 1.833.365.304.145-.103.019-.073-.164-.274-1.355-2.446-1.446-2.49-.644-1.032-.17-.619a2.97 2.97 0 01-.104-.729L6.283.134 6.696 0l.996.134.42.364.62 1.414 1.002 2.229 1.555 3.03.456.898.243.832.091.255h.158V9.01l.128-1.706.237-2.095.23-2.695.08-.76.376-.91.747-.492.584.28.48.685-.067.444-.286 1.851-.559 2.903-.364 1.942h.212l.243-.242.985-1.306 1.652-2.064.73-.82.85-.904.547-.431h1.033l.76 1.129-.34 1.166-1.064 1.347-.881 1.142-1.264 1.7-.79 1.36.073.11.188-.02 2.856-.606 1.543-.28 1.841-.315.833.388.091.395-.328.807-1.969.486-2.309.462-3.439.813-.042.03.049.061 1.549.146.662.036h1.622l3.02.225.79.522.474.638-.079.485-1.215.62-1.64-.389-3.829-.91-1.312-.329h-.182v.11l1.093 1.068 2.006 1.81 2.509 2.33.127.578-.322.455-.34-.049-2.205-1.657-.851-.747-1.926-1.62h-.128v.17l.444.649 2.345 3.521.122 1.08-.17.353-.608.213-.668-.122-1.374-1.925-1.415-2.167-1.143-1.943-.14.08-.674 7.254-.316.37-.729.28-.607-.461-.322-.747.322-1.476.389-1.924.315-1.53.286-1.9.17-.632-.012-.042-.14.018-1.434 1.967-2.18 2.945-1.726 1.845-.414.164-.717-.37.067-.662.401-.589 2.388-3.036 1.44-1.882.93-1.086-.006-.158h-.055L4.132 18.56l-1.13.146-.487-.456.061-.746.231-.243 1.908-1.312-.006.006z"/></g>"##;
    CliCodex, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z"/></g>"##;
    CliAgy, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"/></g>"##;
    CliWorkbuddy, "24", r##"<g fill="#000000" stroke="none"><path d="M5.2 4.5A2.7 2.7 0 0 0 2.5 7.2v9.6a2.7 2.7 0 0 0 2.7 2.7h13.6a2.7 2.7 0 0 0 2.7-2.7V7.2a2.7 2.7 0 0 0-2.7-2.7H5.2Zm1.9 4.3 2.5 6.4h1.6l1.3-3.5 1.3 3.5h1.6l2.5-6.4h-1.8l-1.5 4.2-1.3-3.5h-1.6l-1.3 3.5-1.5-4.2H7.1Z"/></g>"##;
    CliHermes, "24", r##"<g fill="#000000" stroke="none"><path d="M20.8 4.2c-4.4.4-8.1 2.2-10.7 5.2L6.6 5.9 5 7.5l3.6 3.6c-.9 1.6-1.5 3.4-1.8 5.4l-2.6 2.6 1.5 1.5 2.7-2.7c1.9-.3 3.7-.9 5.3-1.8l3.5 3.5 1.6-1.6-3.4-3.4c2.9-2.6 4.7-6.2 5.4-10.4Zm-6.6 8.3c-1.5 1.5-3.4 2.4-5.4 2.8.4-2 1.3-3.9 2.8-5.4 1.8-1.8 4.1-2.9 6.7-3.4-.5 2.6-1.6 4.9-4.1 6Z"/></g>"##;
    CliOpencode, "24", r##"<g transform="translate(2 2) scale(0.8333)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M16 6H8v12h8V6zm4 16H4V2h16v20z"/></g>"##;
    CliKimi, "24", r##"<g transform="translate(1.8 2) scale(0.85)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M21.846 0a1.923 1.923 0 110 3.846H20.15a.226.226 0 01-.227-.226V1.923C19.923.861 20.784 0 21.846 0z"/><path d="M11.065 11.199l7.257-7.2c.137-.136.06-.41-.116-.41H14.3a.164.164 0 00-.117.051l-7.82 7.756c-.122.12-.302.013-.302-.179V3.82c0-.127-.083-.23-.185-.23H3.186c-.103 0-.186.103-.186.23V19.77c0 .128.083.23.186.23h2.69c.103 0 .186-.102.186-.23v-3.25c0-.069.025-.135.069-.178l2.424-2.406a.158.158 0 01.205-.023l6.484 4.772a7.677 7.677 0 003.453 1.283c.108.012.2-.095.2-.23v-3.06c0-.117-.07-.212-.164-.227a5.028 5.028 0 01-2.027-.807l-5.613-4.064c-.117-.078-.132-.279-.028-.381z"/></g>"##;
    CliQwen, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M19.713 2.825h-5.907c0-.251-.066-.503-.196-.728L12.819.728A1.46 1.46 0 0 0 11.559 0h-1.58c-.52 0-1 .275-1.26.728l-2.42 4.19a1.45 1.45 0 0 0 0 1.453l.791 1.37c.26.448.74.727 1.26.727h11.36c.52 0 1-.275 1.26-.728l.79-1.37a1.45 1.45 0 0 0 0-1.451l-.79-1.37a1.46 1.46 0 0 0-1.26-.728zM.195 9.905l2.951 5.115a1.46 1.46 0 0 0-.531.531l-.791 1.37a1.45 1.45 0 0 0 0 1.452l.79 1.37c.26.448.74.727 1.26.727h4.84c.52 0 1-.275 1.26-.728l.79-1.37a1.45 1.45 0 0 0 0-1.451L5.086 7.083a1.46 1.46 0 0 0-1.26-.728h-1.58c-.52 0-1 .276-1.26.728l-.79 1.37a1.45 1.45 0 0 0 0 1.452m15.888 13.367 2.951-5.115c.217.125.469.196.728.196h1.582c.52 0 1-.275 1.26-.728l.79-1.37a1.45 1.45 0 0 0 0-1.451l-2.42-4.191a1.46 1.46 0 0 0-1.259-.728h-1.582c-.52 0-1 .276-1.259.728l-5.678 9.838a1.45 1.45 0 0 0 0 1.452l.79 1.37c.26.448.74.727 1.26.727h1.582c.52 0 1-.275 1.26-.728z"/></g>"##;
    CliPi, "24", r#"<path d="M4.5 7.5c3-1.8 9.5 0 15-1M9.2 7.5 7.5 19.5m8.3-12-1 9.5c0 2.6 2.8 2.8 4.6 1" stroke-width="2.4"/>"#;
    CliCopilot, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M19.245 5.364c1.322 1.36 1.877 3.216 2.11 5.817.622 0 1.2.135 1.592.654l.73.964c.21.278.323.61.323.955v2.62c0 .339-.173.669-.453.868C20.239 19.602 16.157 21.5 12 21.5c-4.6 0-9.205-2.583-11.547-4.258-.28-.2-.452-.53-.453-.868v-2.62c0-.345.113-.679.321-.956l.73-.963c.392-.517.974-.654 1.593-.654l.029-.297c.25-2.446.81-4.213 2.082-5.52 2.461-2.54 5.71-2.851 7.146-2.864h.198c1.436.013 4.685.323 7.146 2.864zm-7.244 4.328c-.284 0-.613.016-.962.05-.123.447-.305.85-.57 1.108-1.05 1.023-2.316 1.18-2.994 1.18-.638 0-1.306-.13-1.851-.464-.516.165-1.012.403-1.044.996a65.882 65.882 0 00-.063 2.884l-.002.48c-.002.563-.005 1.126-.013 1.69.002.326.204.63.51.765 2.482 1.102 4.83 1.657 6.99 1.657 2.156 0 4.504-.555 6.985-1.657a.854.854 0 00.51-.766c.03-1.682.006-3.372-.076-5.053-.031-.596-.528-.83-1.046-.996-.546.333-1.212.464-1.85.464-.677 0-1.942-.157-2.993-1.18-.266-.258-.447-.661-.57-1.108-.32-.032-.64-.049-.96-.05zm-2.525 4.013c.539 0 .976.426.976.95v1.753c0 .525-.437.95-.976.95a.964.964 0 01-.976-.95v-1.752c0-.525.437-.951.976-.951zm5 0c.539 0 .976.426.976.95v1.753c0 .525-.437.95-.976.95a.964.964 0 01-.976-.95v-1.752c0-.525.437-.951.976-.951zM7.635 5.087c-1.05.102-1.935.438-2.385.906-.975 1.037-.765 3.668-.21 4.224.405.394 1.17.657 1.995.657h.09c.649-.013 1.785-.176 2.73-1.11.435-.41.705-1.433.675-2.47-.03-.834-.27-1.52-.63-1.813-.39-.336-1.275-.482-2.265-.394zm6.465.394c-.36.292-.6.98-.63 1.813-.03 1.037.24 2.06.675 2.47.968.957 2.136 1.104 2.776 1.11h.044c.825 0 1.59-.263 1.995-.657.555-.556.765-3.187-.21-4.224-.45-.468-1.335-.804-2.385-.906-.99-.088-1.875.058-2.265.394zM12 7.615c-.24 0-.525.015-.84.044.03.16.045.336.06.526l-.001.159a2.94 2.94 0 01-.014.25c.225-.022.425-.027.612-.028h.366c.187 0 .387.006.612.028-.015-.146-.015-.277-.015-.409.015-.19.03-.365.06-.526a9.29 9.29 0 00-.84-.044z"/></g>"##;
    CliGrok, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M9.27 15.29l7.978-5.897c.391-.29.95-.177 1.137.272.98 2.369.542 5.215-1.41 7.169-1.951 1.954-4.667 2.382-7.149 1.406l-2.711 1.257c3.889 2.661 8.611 2.003 11.562-.953 2.341-2.344 3.066-5.539 2.388-8.42l.006.007c-.983-4.232.242-5.924 2.75-9.383.06-.082.12-.164.179-.248l-3.301 3.305v-.01L9.267 15.292M7.623 16.723c-2.792-2.67-2.31-6.801.071-9.184 1.761-1.763 4.647-2.483 7.166-1.425l2.705-1.25a7.808 7.808 0 00-1.829-1A8.975 8.975 0 005.984 5.83c-2.533 2.536-3.33 6.436-1.962 9.764 1.022 2.487-.653 4.246-2.34 6.022-.599.63-1.199 1.259-1.682 1.925l7.62-6.815"/></g>"##;
    CliDeepseek, "24", r##"<g transform="translate(1.5 2) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M23.748 4.482c-.254-.124-.364.113-.512.234-.051.039-.094.09-.137.136-.372.397-.806.657-1.373.626-.829-.046-1.537.214-2.163.848-.133-.782-.575-1.248-1.247-1.548-.352-.156-.708-.311-.955-.65-.172-.241-.219-.51-.305-.774-.055-.16-.11-.323-.293-.35-.2-.031-.278.136-.356.276-.313.572-.434 1.202-.422 1.84.027 1.436.633 2.58 1.838 3.393.137.093.172.187.129.323-.082.28-.18.552-.266.833-.055.179-.137.217-.329.14a5.526 5.526 0 01-1.736-1.18c-.857-.828-1.631-1.742-2.597-2.458a11.365 11.365 0 00-.689-.471c-.985-.957.13-1.743.388-1.836.27-.098.093-.432-.779-.428-.872.004-1.67.295-2.687.684a3.055 3.055 0 01-.465.137 9.597 9.597 0 00-2.883-.102c-1.885.21-3.39 1.102-4.497 2.623C.082 8.606-.231 10.684.152 12.85c.403 2.284 1.569 4.175 3.36 5.653 1.858 1.533 3.997 2.284 6.438 2.14 1.482-.085 3.133-.284 4.994-1.86.47.234.962.327 1.78.397.63.059 1.236-.03 1.705-.128.735-.156.684-.837.419-.961-2.155-1.004-1.682-.595-2.113-.926 1.096-1.296 2.746-2.642 3.392-7.003.05-.347.007-.565 0-.845-.004-.17.035-.237.23-.256a4.173 4.173 0 001.545-.475c1.396-.763 1.96-2.015 2.093-3.517.02-.23-.004-.467-.247-.588zM11.581 18c-2.089-1.642-3.102-2.183-3.52-2.16-.392.024-.321.471-.235.763.09.288.207.486.371.739.114.167.192.416-.113.603-.673.416-1.842-.14-1.897-.167-1.361-.802-2.5-1.86-3.301-3.307-.774-1.393-1.224-2.887-1.298-4.482-.02-.386.093-.522.477-.592a4.696 4.696 0 011.529-.039c2.132.312 3.946 1.265 5.468 2.774.868.86 1.525 1.887 2.202 2.891.72 1.066 1.494 2.082 2.48 2.914.348.292.625.514.891.677-.802.09-2.14.11-3.054-.614zm1-6.44a.306.306 0 01.415-.287.302.302 0 01.2.288.306.306 0 01-.31.307.303.303 0 01-.304-.308zm3.11 1.596c-.2.081-.399.151-.59.16a1.245 1.245 0 01-.798-.254c-.274-.23-.47-.358-.552-.758a1.73 1.73 0 01.016-.588c.07-.327-.008-.537-.239-.727-.187-.156-.426-.199-.688-.199a.559.559 0 01-.254-.078c-.11-.054-.2-.19-.114-.358.028-.054.16-.186.192-.21.356-.202.767-.136 1.146.016.352.144.618.408 1.001.782.391.451.462.576.685.914.176.265.336.537.445.848.067.195-.019.354-.25.452z"/></g>"##;
    CliShell, "24", r#"<path d="m5.5 7.5 5.2 4.5-5.2 4.5M12.5 16.5h6" stroke-width="2.2"/>"#;
}

pub struct EmbeddedAssets;
impl AssetSource for EmbeddedAssets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        if path == BRAND_LOGO_PATH {
            return Ok(Some(Cow::Borrowed(BRAND_LOGO_PNG)));
        }
        if path == BRAND_LOGO_SM_PATH {
            return Ok(Some(Cow::Borrowed(BRAND_LOGO_SM_PNG)));
        }
        if let Some((_, bytes)) = BRAND_PNG_ASSETS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some((_, bytes)) = UI_PNG_ASSETS.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(bytes)));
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
        if BRAND_LOGO_SM_PATH.starts_with(path) {
            items.push(BRAND_LOGO_SM_PATH.into());
        }
        for (asset_path, _) in BRAND_PNG_ASSETS {
            if asset_path.starts_with(path) {
                items.push((*asset_path).into());
            }
        }
        for (asset_path, _) in UI_PNG_ASSETS {
            if asset_path.starts_with(path) {
                items.push((*asset_path).into());
            }
        }
        Ok(items)
    }
}

fn ui_png_path(mark: Icon) -> Option<&'static str> {
    match mark {
        Icon::Folder => Some("ui/folder.png"),
        Icon::FolderOpen => Some("ui/folder-open.png"),
        Icon::FolderPlus => Some("ui/folder-plus.png"),
        Icon::FolderSearch => Some("ui/folder-search.png"),
        Icon::Paperclip => Some("ui/paperclip.png"),
        Icon::Timeline => Some("ui/timeline.png"),
        Icon::File => Some("ui/file.png"),
        Icon::FileText => Some("ui/file-text.png"),
        Icon::FileCode => Some("ui/file-code.png"),
        Icon::Image => Some("ui/image.png"),
        Icon::Bookmark => Some("ui/bookmark.png"),
        Icon::Command => Some("ui/command.png"),
        Icon::Sun => Some("ui/sun.png"),
        Icon::Moon => Some("ui/moon.png"),
        Icon::Settings => Some("ui/settings.png"),
        Icon::Palette => Some("ui/palette.png"),
        Icon::Database => Some("ui/database.png"),
        Icon::Bot => Some("ui/bot.png"),
        Icon::Cpu => Some("ui/cpu.png"),
        Icon::Terminal => Some("ui/terminal.png"),
        Icon::History => Some("ui/history.png"),
        Icon::Link => Some("ui/link.png"),
        Icon::Zap => Some("ui/zap.png"),
        Icon::Pin => Some("ui/pin.png"),
        Icon::GitBranch => Some("ui/git-branch.png"),
        Icon::AlertTriangle => Some("ui/alert-triangle.png"),
        Icon::Globe => Some("ui/globe.png"),
        Icon::Trash => Some("ui/trash.png"),
        Icon::RotateCw => Some("ui/rotate-cw.png"),
        Icon::SplitHorizontal => Some("ui/split-horizontal.png"),
        Icon::SplitVertical => Some("ui/split-vertical.png"),
        Icon::Search => Some("ui/search.png"),
        Icon::ExternalLink => Some("ui/external-link.png"),
        Icon::Copy => Some("ui/copy.png"),
        Icon::Clipboard => Some("ui/clipboard.png"),
        Icon::SelectAll => Some("ui/select-all.png"),
        Icon::Edit => Some("ui/edit.png"),
        Icon::Play => Some("ui/play.png"),
        Icon::Keyboard => Some("ui/keyboard.png"),
        Icon::Sliders => Some("ui/sliders.png"),
        Icon::Merge => Some("ui/merge.png"),
        Icon::Eye => Some("ui/eye.png"),
        Icon::Move => Some("ui/move.png"),
        Icon::PanelLeftClose => Some("ui/panel-left-close.png"),
        Icon::PanelLeftOpen => Some("ui/panel-left-open.png"),
        Icon::Maximize => Some("ui/maximize.png"),
        Icon::Minimize => Some("ui/minimize.png"),
        _ => None,
    }
}

pub(crate) fn tinted_icon(mark: Icon, size: f32, color: Hsla) -> Svg {
    svg()
        .path(mark.path())
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .text_color(color)
}

pub(crate) fn icon(mark: Icon, size: f32, color: Hsla) -> AnyElement {
    if let Some(path) = ui_png_path(mark) {
        return img(path)
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .into_any_element();
    }
    tinted_icon(mark, size, color).into_any_element()
}

pub(crate) fn clideck_logo(size: f32) -> Img {
    let path = if size <= 28.0 {
        BRAND_LOGO_SM_PATH
    } else {
        BRAND_LOGO_PATH
    };
    img(path)
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
}

pub(crate) fn cli_icon_for(cli_tool: &str) -> Icon {
    match find_preset(cli_tool).map(|p| p.id) {
        Some("claude") => Icon::CliClaude,
        Some("codex") => Icon::CliCodex,
        Some("agy") => Icon::CliAgy,
        Some("codebuddy") => Icon::CliWorkbuddy,
        Some("hermes") => Icon::CliHermes,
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct CliBrandStyle {
    pub icon: Icon,
    pub accent: Hsla,
}

/// Curated brand accent tokens for preview bars and fallback SVG glyphs.
pub(crate) fn cli_brand_style(cli_tool: &str, is_dark: bool) -> CliBrandStyle {
    if cli_tool.trim() == "__custom" {
        return CliBrandStyle {
            icon: Icon::Command,
            accent: if is_dark {
                rgb(0x94a3b8).into()
            } else {
                rgb(0x475569).into()
            },
        };
    }
    let icon_mark = cli_icon_for(cli_tool);
    let accent: Hsla = match icon_mark {
        Icon::CliClaude => if is_dark {
            rgb(0xe8835e)
        } else {
            rgb(0xc85c37)
        }
        .into(),
        Icon::CliCodex => if is_dark {
            rgb(0xf8fafc)
        } else {
            rgb(0x0f172a)
        }
        .into(),
        Icon::CliAgy => if is_dark {
            rgb(0x60a5fa)
        } else {
            rgb(0x2563eb)
        }
        .into(),
        Icon::CliWorkbuddy => if is_dark {
            rgb(0x00d2a0)
        } else {
            rgb(0x059669)
        }
        .into(),
        Icon::CliHermes => if is_dark {
            rgb(0xf5a623)
        } else {
            rgb(0xd97706)
        }
        .into(),
        Icon::CliOpencode => if is_dark {
            rgb(0xf1f5f9)
        } else {
            rgb(0x1e293b)
        }
        .into(),
        Icon::CliKimi => if is_dark {
            rgb(0x60a5fa)
        } else {
            rgb(0x1d4ed8)
        }
        .into(),
        Icon::CliQwen => if is_dark {
            rgb(0x7c6cff)
        } else {
            rgb(0x615ced)
        }
        .into(),
        Icon::CliPi => if is_dark {
            rgb(0xfbbf24)
        } else {
            rgb(0xb45309)
        }
        .into(),
        Icon::CliCopilot => if is_dark {
            rgb(0xe2e8f0)
        } else {
            rgb(0x1e293b)
        }
        .into(),
        Icon::CliGrok => if is_dark {
            rgb(0xf8fafc)
        } else {
            rgb(0x0f172a)
        }
        .into(),
        Icon::CliDeepseek => if is_dark {
            rgb(0x5b7cff)
        } else {
            rgb(0x3b5bff)
        }
        .into(),
        _ => if is_dark {
            rgb(0x7cc4fa)
        } else {
            rgb(0x0284c7)
        }
        .into(),
    };
    CliBrandStyle {
        icon: icon_mark,
        accent,
    }
}

/// Warm amber accent for group folders when no custom color is set.
pub(crate) fn default_folder_color(is_dark: bool) -> Hsla {
    if is_dark {
        rgb(0xf59e0b).into()
    } else {
        rgb(0xd97706).into()
    }
}

fn brand_png_path(cli_tool: &str, is_dark: bool) -> Option<&'static str> {
    if cli_tool.trim() == "__custom" {
        return None;
    }
    match cli_icon_for(cli_tool) {
        Icon::CliAgy => Some("brands/antigravity.png"),
        Icon::CliKimi => Some(if is_dark {
            "brands/kimi-dark.png"
        } else {
            "brands/kimi-light.png"
        }),
        _ => None,
    }
}

/// Pure, transparent official vendor logo:
/// vector SVG rasterized at exact device pixels for monochrome brands,
/// and 36px supersampled transparent PNGs for multi-color gradient brands.
pub(crate) fn cli_brand_logo(cli_tool: &str, size: f32, t: Theme) -> AnyElement {
    if let Some(path) = brand_png_path(cli_tool, t.is_dark) {
        return img(path)
            .w(px(size))
            .h(px(size))
            .flex_shrink_0()
            .into_any_element();
    }
    let style = cli_brand_style(cli_tool, t.is_dark);
    let mark = if cli_tool.trim() == "__custom" {
        Icon::Command
    } else if style.icon == Icon::CliShell {
        Icon::Terminal
    } else {
        style.icon
    };
    if style.icon == Icon::CliShell || cli_tool.trim() == "__custom" {
        icon(mark, size, style.accent)
    } else {
        tinted_icon(mark, size, style.accent).into_any_element()
    }
}

pub(crate) fn dedupe_brand_tools<'a>(tools: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut seen = Vec::new();
    let mut deduped = Vec::new();
    for tool in tools {
        let normalized = tool.trim().to_owned();
        let brand = cli_icon_for(&normalized);
        if !seen.contains(&brand) {
            seen.push(brand);
            deduped.push(normalized);
        }
    }
    deduped
}

pub(crate) fn cli_brand_stack(
    tools: &[String],
    single_logo_size: f32,
    badge_size: f32,
    step: f32,
    max_visible: usize,
    t: Theme,
) -> AnyElement {
    let deduped = dedupe_brand_tools(tools.iter().map(String::as_str));
    if deduped.is_empty() {
        return cli_brand_logo("", single_logo_size, t);
    }
    if deduped.len() == 1 {
        return cli_brand_logo(&deduped[0], single_logo_size, t);
    }

    let cap = max_visible.max(2);
    let (visible, overflow) = if deduped.len() <= cap {
        (&deduped[..], 0)
    } else {
        (&deduped[..cap], deduped.len() - cap)
    };
    let slot_count = visible.len() + usize::from(overflow > 0);
    let total_width = badge_size + step * slot_count.saturating_sub(1) as f32;
    let inner_logo_size = (badge_size - 6.0).max(10.0);
    let radius = (badge_size * 0.34).round();
    let card_bg = if t.is_dark {
        t.surface
    } else {
        rgb(0xffffff).into()
    };
    let card_border = if t.is_dark {
        t.border_strong.opacity(0.88)
    } else {
        t.border_strong.opacity(0.75)
    };
    let shadow_color = hsla(0., 0., 0., if t.is_dark { 0.32 } else { 0.10 });
    let mut stack = div()
        .relative()
        .w(px(total_width))
        .h(px(badge_size))
        .flex_shrink_0();

    for (idx, tool) in visible.iter().enumerate() {
        let mut tile = div()
            .absolute()
            .top_0()
            .left(px(idx as f32 * step))
            .w(px(badge_size))
            .h(px(badge_size))
            .rounded(px(radius))
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .flex()
            .items_center()
            .justify_center();
        if idx > 0 {
            tile = tile.shadow(vec![BoxShadow {
                color: shadow_color,
                offset: point(px(-1.), px(0.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
            }]);
        }
        stack = stack.child(tile.child(cli_brand_logo(tool, inner_logo_size, t)));
    }

    if overflow > 0 {
        let tile = div()
            .absolute()
            .top_0()
            .left(px(visible.len() as f32 * step))
            .w(px(badge_size))
            .h(px(badge_size))
            .rounded(px(radius))
            .bg(card_bg)
            .border_1()
            .border_color(card_border)
            .flex()
            .items_center()
            .justify_center()
            .shadow(vec![BoxShadow {
                color: shadow_color,
                offset: point(px(-1.), px(0.)),
                blur_radius: px(2.),
                spread_radius: px(0.),
            }])
            .text_size(px(8.5))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(t.text_secondary)
            .child(format!("+{overflow}"));
        stack = stack.child(tile);
    }

    stack.into_any_element()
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
        assert_eq!(assets.list("brand/").unwrap().len(), 2);
        for (path, size) in [(BRAND_LOGO_PATH, 128), (BRAND_LOGO_SM_PATH, 48)] {
            let png = assets.load(path).unwrap().unwrap();
            assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "{path}");
            assert_eq!(
                u32::from_be_bytes(png[16..20].try_into().unwrap()),
                size,
                "{path} width"
            );
            assert_eq!(
                u32::from_be_bytes(png[20..24].try_into().unwrap()),
                size,
                "{path} height"
            );
        }
        for (asset_path, _) in BRAND_PNG_ASSETS {
            let bytes = assets.load(asset_path).unwrap().unwrap();
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{asset_path}");
        }
        let ui_marks = [
            Icon::Folder,
            Icon::FolderOpen,
            Icon::FolderPlus,
            Icon::FolderSearch,
            Icon::Paperclip,
            Icon::Timeline,
            Icon::File,
            Icon::FileText,
            Icon::FileCode,
            Icon::Image,
            Icon::Bookmark,
            Icon::Command,
            Icon::Sun,
            Icon::Moon,
            Icon::Settings,
            Icon::Palette,
            Icon::Database,
            Icon::Bot,
            Icon::Cpu,
            Icon::Terminal,
            Icon::History,
            Icon::Link,
            Icon::Zap,
            Icon::Pin,
            Icon::GitBranch,
            Icon::AlertTriangle,
            Icon::Globe,
            Icon::Trash,
            Icon::RotateCw,
            Icon::SplitHorizontal,
            Icon::SplitVertical,
            Icon::Search,
            Icon::ExternalLink,
            Icon::Copy,
            Icon::Clipboard,
            Icon::SelectAll,
            Icon::Edit,
            Icon::Play,
            Icon::Keyboard,
            Icon::Sliders,
            Icon::Merge,
            Icon::Eye,
            Icon::Move,
            Icon::PanelLeftClose,
            Icon::PanelLeftOpen,
            Icon::Maximize,
            Icon::Minimize,
        ];
        assert_eq!(UI_PNG_ASSETS.len(), ui_marks.len());
        assert_eq!(assets.list("ui/").unwrap().len(), UI_PNG_ASSETS.len());
        for (path, _) in UI_PNG_ASSETS {
            let bytes = assets.load(path).unwrap().unwrap();
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{path}");
        }
        for mark in ui_marks {
            let path = ui_png_path(mark).expect("UI icon should have a PNG asset");
            let bytes = assets.load(path).unwrap().unwrap();
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{path}");
            let decoded = image::load_from_memory(&bytes)
                .unwrap_or_else(|error| panic!("{path} is not a valid PNG: {error}"));
            assert_eq!(
                decoded.width(),
                48,
                "{path} width"
            );
            assert_eq!(
                decoded.height(),
                48,
                "{path} height"
            );
        }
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
        assert_eq!(cli_icon_for("antigravity"), Icon::CliAgy);
        assert_eq!(cli_icon_for("claude-code"), Icon::CliClaude);
        assert_eq!(cli_icon_for("workbuddy-code"), Icon::CliWorkbuddy);
        assert_eq!(cli_icon_for("codebuddy"), Icon::CliWorkbuddy);
        assert_eq!(cli_icon_for("hermes-agent"), Icon::CliHermes);
        assert_eq!(cli_icon_for("unknown-tool"), Icon::CliShell);
    }

    #[test]
    fn dedupe_brand_tools_merges_aliases_and_preserves_first_seen_order() {
        assert_eq!(
            dedupe_brand_tools([
                "antigravity",
                "codex",
                "agy",
                r"C:\bin\codex.cmd",
                "claude",
            ]),
            ["antigravity", "codex", "claude"]
        );
        assert_eq!(dedupe_brand_tools(["", "  ", "shell", "  "]), [""]);
    }
}
