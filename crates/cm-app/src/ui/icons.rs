//! Embedded, font-free SVG masks and high-DPI CliDeck brand PNG.
//! GPUI requires an explicit `.text_color(...)` tint on each `Svg` element.
use super::theme::Theme;
use cm_core::presets::find_preset;
use gpui::{
    AnyElement, AssetSource, BoxShadow, Div, Hsla, Img, SharedString, Svg, div, hsla, img,
    linear_color_stop, linear_gradient, point, prelude::*, px, rgb, svg,
};
use std::borrow::Cow;

pub(crate) const BRAND_LOGO_PATH: &str = "brand/clideck.png";
const BRAND_LOGO_PNG: &[u8] = include_bytes!("../../../../assets/clideck-128.png");

const BRAND_PNG_ASSETS: &[(&str, &[u8])] = &[
    (
        "brands/claude.png",
        include_bytes!("../../../../assets/brands/claude.png"),
    ),
    (
        "brands/openai-dark.png",
        include_bytes!("../../../../assets/brands/openai-dark.png"),
    ),
    (
        "brands/openai-light.png",
        include_bytes!("../../../../assets/brands/openai-light.png"),
    ),
    (
        "brands/gemini.png",
        include_bytes!("../../../../assets/brands/gemini.png"),
    ),
    (
        "brands/antigravity.png",
        include_bytes!("../../../../assets/brands/antigravity.png"),
    ),
    (
        "brands/opencode-dark.png",
        include_bytes!("../../../../assets/brands/opencode-dark.png"),
    ),
    (
        "brands/opencode-light.png",
        include_bytes!("../../../../assets/brands/opencode-light.png"),
    ),
    (
        "brands/kimi-dark.png",
        include_bytes!("../../../../assets/brands/kimi-dark.png"),
    ),
    (
        "brands/kimi-light.png",
        include_bytes!("../../../../assets/brands/kimi-light.png"),
    ),
    (
        "brands/qwen.png",
        include_bytes!("../../../../assets/brands/qwen.png"),
    ),
    (
        "brands/copilot-dark.png",
        include_bytes!("../../../../assets/brands/copilot-dark.png"),
    ),
    (
        "brands/copilot-light.png",
        include_bytes!("../../../../assets/brands/copilot-light.png"),
    ),
    (
        "brands/grok-dark.png",
        include_bytes!("../../../../assets/brands/grok-dark.png"),
    ),
    (
        "brands/grok-light.png",
        include_bytes!("../../../../assets/brands/grok-light.png"),
    ),
    (
        "brands/deepseek.png",
        include_bytes!("../../../../assets/brands/deepseek.png"),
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
                    "\" fill=\"none\" stroke=\"#000000\" stroke-width=\"1.65\" stroke-linecap=\"round\" stroke-linejoin=\"round\">",
                    $body, "</svg>"),)*
            }}
        }
    }
}

define_icons! {
    Folder, "24", r##"<path d="M3 7a2.2 2.2 0 0 1 2.2-2.2h4.2l2 2.2H18.8A2.2 2.2 0 0 1 21 9.2v8.6a2.2 2.2 0 0 1-2.2 2.2H5.2A2.2 2.2 0 0 1 3 17.8Z" fill="#000000" fill-opacity="0.18"/>"##;
    FolderOpen, "24", r##"<path d="M3 10.2V7a2 2 0 0 1 2-2h4.4l2 2H19a2 2 0 0 1 2 2v1.2M3.3 10.6h17.4l-2.1 7.6a1.9 1.9 0 0 1-1.8 1.3H6.2a1.9 1.9 0 0 1-1.8-1.3Z" fill="#000000" fill-opacity="0.18"/>"##;
    FolderPlus, "24", r##"<path d="M3 7a2 2 0 0 1 2-2h4.5l2 2H19a2 2 0 0 1 2 2v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2Z" fill="#000000" fill-opacity="0.14"/><path d="M12 11v6m-3-3h6"/>"##;
    ChevronRight, "24", r#"<path d="m9.5 6.5 5.5 5.5-5.5 5.5"/>"#;
    ChevronDown, "24", r#"<path d="m6.5 9.5 5.5 5.5 5.5-5.5"/>"#;
    Plus, "24", r#"<path d="M12 4.75v14.5M4.75 12h14.5" stroke-width="1.8"/>"#;
    Minus, "24", r#"<path d="M5.5 12h13" stroke-width="1.85"/>"#;
    Play, "24", r##"<path d="M7.2 5.4a1.4 1.4 0 0 1 2.1-1.2l9.8 6.4a1.4 1.4 0 0 1 0 2.4l-9.8 6.4a1.4 1.4 0 0 1-2.1-1.2Z" fill="#000000" fill-opacity="0.24"/>"##;
    Search, "24", r##"<circle cx="10" cy="10" r="5.5" fill="#000000" fill-opacity="0.12"/><path d="m14 14 5.5 5.5"/>"##;
    X, "24", r#"<path d="m6.5 6.5 11 11m0-11-11 11"/>"#;
    Terminal, "24", r##"<rect x="3" y="4" width="18" height="16" rx="3.2" fill="#000000" fill-opacity="0.16"/><path d="m7.5 9.5 3 2.5-3 2.5m5.5 0h3.5"/>"##;
    SplitHorizontal, "24", r##"<rect x="4" y="4" width="16" height="16" rx="3" fill="#000000" fill-opacity="0.08"/><rect x="6" y="6" width="5" height="12" rx="1.2" fill="#000000" fill-opacity="0.28" stroke="none"/><path d="M12 4.75v14.5"/>"##;
    SplitVertical, "24", r##"<rect x="4" y="4" width="16" height="16" rx="3" fill="#000000" fill-opacity="0.08"/><rect x="6" y="6" width="12" height="5" rx="1.2" fill="#000000" fill-opacity="0.28" stroke="none"/><path d="M4.75 12h14.5"/>"##;
    ExternalLink, "24", r##"<rect x="4.5" y="6.5" width="13.5" height="13.5" rx="2.5" fill="#000000" fill-opacity="0.14" stroke="none"/><path d="M14.5 4h5.5v5.5m0-5.5-9.5 9.5m-.5-7H6.5a2 2 0 0 0-2 2v9a2 2 0 0 0 2 2h9a2 2 0 0 0 2-2V14"/>"##;
    Maximize, "24", r#"<path d="M8.5 4.5H5a.5.5 0 0 0-.5.5v3.5m10-4H19a.5.5 0 0 1 .5.5v3.5M4.5 15.5V19a.5.5 0 0 0 .5.5h3.5M19.5 15.5V19a.5.5 0 0 1-.5.5H16"/>"#;
    Minimize, "24", r#"<path d="M4.5 8H8a.5.5 0 0 0 .5-.5V4.5m7 0V7.5a.5.5 0 0 0 .5.5h3.5M8.5 19.5V16a.5.5 0 0 0-.5-.5H4.5m15 0H16a.5.5 0 0 0-.5.5v3.5"/>"#;
    Settings, "24", r##"<path d="m9 3-.6 2.6-2.3 1.3-2.5-.7L2 9l1.9 1.9v2.2L2 15l1.6 2.8 2.5-.7 2.3 1.3L9 21h6l.6-2.6 2.3-1.3 2.5.7L22 15l-1.9-1.9v-2.2L22 9l-1.6-2.8-2.5.7-2.3-1.3L15 3Z" fill="#000000" fill-opacity="0.14"/><circle cx="12" cy="12" r="3"/>"##;
    Command, "24", r#"<path d="M8 8V5.5a2.5 2.5 0 1 0-2.5 2.5h13A2.5 2.5 0 1 0 16 5.5v13a2.5 2.5 0 1 0 2.5-2.5h-13A2.5 2.5 0 1 0 8 18.5Z"/>"#;
    Pin, "24", r##"<path d="m14.8 3.2 6 6-3.8 1.1-2.9 4.7v2.8l-7.9-7.9h2.8l4.7-2.9Z" fill="#000000" fill-opacity="0.20"/><path d="m10.5 13.5-6.5 6.5"/>"##;
    GitBranch, "24", r#"<circle cx="6" cy="5.5" r="2"/><circle cx="6" cy="18.5" r="2"/><circle cx="18" cy="5.5" r="2"/><path d="M6 7.5v9m12-9a8 8 0 0 1-8 8H6"/>"#;
    AlertTriangle, "24", r##"<path d="M10.4 4.2a1.8 1.8 0 0 1 3.2 0l7.4 13.2a1.8 1.8 0 0 1-1.6 2.6H4.6A1.8 1.8 0 0 1 3 17.4Z" fill="#000000" fill-opacity="0.16"/><path d="M12 9.5v4.2"/><circle cx="12" cy="16.8" r="1" fill="#000000" stroke="none"/>"##;
    PanelLeftClose, "24", r##"<rect x="3" y="4" width="18" height="16" rx="3" fill="#000000" fill-opacity="0.08"/><rect x="4.8" y="5.8" width="4.4" height="12.4" rx="1.2" fill="#000000" fill-opacity="0.26" stroke="none"/><path d="M10.5 4v16m5.2-11-3 3 3 3"/>"##;
    PanelLeftOpen, "24", r##"<rect x="3" y="4" width="18" height="16" rx="3" fill="#000000" fill-opacity="0.08"/><rect x="4.8" y="5.8" width="4.4" height="12.4" rx="1.2" fill="#000000" fill-opacity="0.26" stroke="none"/><path d="M10.5 4v16m3-11 3 3-3 3"/>"##;
    Link, "24", r#"<path d="m10 13 4-4m-7 6-1 1a4 4 0 0 0 6 6l4-4a4 4 0 0 0 0-6m1-3 1-1a4 4 0 0 0-6-6L8 6a4 4 0 0 0 0 6"/>"#;
    Check, "24", r#"<path d="m5 12.5 4.2 4.2L19 6.8" stroke-width="1.9"/>"#;
    Copy, "24", r##"<rect x="8.5" y="8.5" width="12" height="12" rx="2.4" fill="#000000" fill-opacity="0.18"/><path d="M15.5 8.5V5.5a2 2 0 0 0-2-2h-8a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h3"/>"##;
    Clipboard, "24", r##"<rect x="5" y="5" width="14" height="16" rx="2.5" fill="#000000" fill-opacity="0.16"/><rect x="8.5" y="3" width="7" height="3.5" rx="1.2" fill="#000000" fill-opacity="0.32"/><path d="M9 12h6m-6 4h4"/>"##;
    SelectAll, "24", r##"<rect x="4" y="4" width="16" height="16" rx="2.5" stroke-dasharray="3 2.5"/><rect x="8" y="8" width="8" height="8" rx="1.2" fill="#000000" fill-opacity="0.24"/>"##;
    Trash, "24", r##"<path d="M5.5 6.5h13l-.9 13a2 2 0 0 1-2 1.8H8.4a2 2 0 0 1-2-1.8Z" fill="#000000" fill-opacity="0.16"/><path d="M3.5 6.5h17M9 6.5V4a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1v2.5M10 11v6m4-6v6"/>"##;
    Edit, "24", r##"<path d="m15.8 3.6 4.6 4.6L9.2 19.4l-5.2 1 1-5.2Z" fill="#000000" fill-opacity="0.16"/><path d="m13.8 5.6 4.6 4.6"/>"##;
    RotateCw, "24", r#"<path d="M20 10a8 8 0 1 0-1.2 8.2M20 4.5V10h-5.5"/>"#;
    FolderSearch, "24", r##"<path d="M10.5 19.5H5a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2h4.4l2 2H19a2 2 0 0 1 2 2v1.5" fill="#000000" fill-opacity="0.14"/><circle cx="16" cy="16" r="3.6" fill="#000000" fill-opacity="0.16"/><path d="m18.8 18.8 2.7 2.7"/>"##;
    ArrowUp, "24", r#"<path d="M12 19.5v-15m-6 6 6-6 6 6"/>"#;
    ArrowDown, "24", r#"<path d="M12 4.5v15m-6-6 6 6 6-6"/>"#;
    Move, "24", r##"<rect x="8.5" y="8.5" width="7" height="7" rx="1.5" fill="#000000" fill-opacity="0.18" stroke="none"/><path d="M12 3.5v17M3.5 12h17M9.2 6.3 12 3.5l2.8 2.8M9.2 17.7 12 20.5l2.8-2.8M6.3 9.2 3.5 12l2.8 2.8m11.4-5.6L20.5 12l-2.8 2.8"/>"##;
    Palette, "24", r##"<path d="M12 3a9 9 0 1 0 0 18h1a2 2 0 0 0 1-3 2 2 0 0 1 2-3h2a3 3 0 0 0 3-3 9 9 0 0 0-9-9Z" fill="#000000" fill-opacity="0.16"/><circle cx="7.5" cy="11" r="1.2" fill="#000000" stroke="none"/><circle cx="10.5" cy="7.5" r="1.2" fill="#000000" stroke="none"/><circle cx="15" cy="8.5" r="1.2" fill="#000000" stroke="none"/>"##;
    Sliders, "24", r##"<path d="M4 6h16M4 12h16M4 18h16"/><circle cx="9" cy="6" r="2" fill="#000000"/><circle cx="15" cy="12" r="2" fill="#000000"/><circle cx="11" cy="18" r="2" fill="#000000"/>"##;
    Keyboard, "24", r##"<rect x="2.5" y="5" width="19" height="14" rx="2.5" fill="#000000" fill-opacity="0.14"/><path d="M6.5 9.5h1m3 0h1m3 0h1m3 0h1M6.5 13h1m3 0h1m3 0h1m3 0h1M8 16h8"/>"##;
    Database, "24", r##"<ellipse cx="12" cy="6" rx="8" ry="3" fill="#000000" fill-opacity="0.18"/><path d="M4 6v12c0 1.66 3.58 3 8 3s8-1.34 8-3V6M4 12c0 1.66 3.58 3 8 3s8-1.34 8-3"/>"##;
    Sun, "24", r##"<circle cx="12" cy="12" r="4" fill="#000000" fill-opacity="0.18"/><path d="M12 2.5v2.3M12 19.2v2.3M5.3 5.3l1.6 1.6m10.2 10.2 1.6 1.6M2.5 12h2.3M19.2 12h2.3M5.3 18.7l1.6-1.6m10.2-10.2 1.6-1.6"/>"##;
    Moon, "24", r##"<path d="M19.5 14.5A8 8 0 0 1 9.5 4.5a8.5 8.5 0 1 0 10 10Z" fill="#000000" fill-opacity="0.18"/>"##;
    Image, "24", r##"<rect x="3" y="4" width="18" height="16" rx="2.8" fill="#000000" fill-opacity="0.14"/><circle cx="8.5" cy="9.5" r="1.5" fill="#000000" stroke="none"/><path d="m21 15-4.5-4.5a1.5 1.5 0 0 0-2.1 0L7 18"/>"##;
    Bot, "24", r##"<rect x="4" y="8" width="16" height="12" rx="3.2" fill="#000000" fill-opacity="0.16"/><path d="M12 4v4M9 13v2m6-2v2M2 14h2m16 0h2"/><circle cx="12" cy="3.5" r="1"/>"##;
    Zap, "24", r##"<path d="M13 2 4 14h7l-1 8 9-12h-7Z" fill="#000000" fill-opacity="0.20"/>"##;
    Merge, "24", r#"<path d="M8 6h8M4 12h16M8 18h8M6 9l-3 3 3 3m12-6 3 3-3 3"/>"#;
    Timeline, "24", r##"<circle cx="6.5" cy="6.5" r="1.75" fill="#000000" fill-opacity="0.24"/><circle cx="6.5" cy="12" r="1.75" fill="#000000" fill-opacity="0.24"/><circle cx="6.5" cy="17.5" r="1.75" fill="#000000" fill-opacity="0.24"/><path d="M6.5 8.25v2m0 3.5v2m5-7.25h8m-8 5.5H18m-6.5 5.5h8"/>"##;
    MoreHorizontal, "24", r##"<circle cx="6" cy="12" r="1.6" fill="#000000" stroke="none"/><circle cx="12" cy="12" r="1.6" fill="#000000" stroke="none"/><circle cx="18" cy="12" r="1.6" fill="#000000" stroke="none"/>"##;
    WinMinimize, "16", r#"<path d="M3 8.5h10" stroke-width="1.2"/>"#;
    WinMaximize, "16", r#"<path d="M3.5 3.5h9v9h-9Z" stroke-width="1.2"/>"#;
    WinRestore, "16", r#"<path d="M5.5 5.5v-3h8v8h-3m-8-5h8v8h-8Z" stroke-width="1.2"/>"#;
    WinClose, "16", r#"<path d="m3.5 3.5 9 9m-9 0 9-9" stroke-width="1.2"/>"#;
    // Authentic MIT-licensed AI agent brand marks (from @lobehub/icons), inset to 20/24 safe area for visual parity.
    CliClaude, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M4.709 15.955l4.72-2.647.08-.23-.08-.128H9.2l-.79-.048-2.698-.073-2.339-.097-2.266-.122-.571-.121L0 11.784l.055-.352.48-.321.686.06 1.52.103 2.278.158 1.652.097 2.449.255h.389l.055-.157-.134-.098-.103-.097-2.358-1.596-2.552-1.688-1.336-.972-.724-.491-.364-.462-.158-1.008.656-.722.881.06.225.061.893.686 1.908 1.476 2.491 1.833.365.304.145-.103.019-.073-.164-.274-1.355-2.446-1.446-2.49-.644-1.032-.17-.619a2.97 2.97 0 01-.104-.729L6.283.134 6.696 0l.996.134.42.364.62 1.414 1.002 2.229 1.555 3.03.456.898.243.832.091.255h.158V9.01l.128-1.706.237-2.095.23-2.695.08-.76.376-.91.747-.492.584.28.48.685-.067.444-.286 1.851-.559 2.903-.364 1.942h.212l.243-.242.985-1.306 1.652-2.064.73-.82.85-.904.547-.431h1.033l.76 1.129-.34 1.166-1.064 1.347-.881 1.142-1.264 1.7-.79 1.36.073.11.188-.02 2.856-.606 1.543-.28 1.841-.315.833.388.091.395-.328.807-1.969.486-2.309.462-3.439.813-.042.03.049.061 1.549.146.662.036h1.622l3.02.225.79.522.474.638-.079.485-1.215.62-1.64-.389-3.829-.91-1.312-.329h-.182v.11l1.093 1.068 2.006 1.81 2.509 2.33.127.578-.322.455-.34-.049-2.205-1.657-.851-.747-1.926-1.62h-.128v.17l.444.649 2.345 3.521.122 1.08-.17.353-.608.213-.668-.122-1.374-1.925-1.415-2.167-1.143-1.943-.14.08-.674 7.254-.316.37-.729.28-.607-.461-.322-.747.322-1.476.389-1.924.315-1.53.286-1.9.17-.632-.012-.042-.14.018-1.434 1.967-2.18 2.945-1.726 1.845-.414.164-.717-.37.067-.662.401-.589 2.388-3.036 1.44-1.882.93-1.086-.006-.158h-.055L4.132 18.56l-1.13.146-.487-.456.061-.746.231-.243 1.908-1.312-.006.006z"/></g>"##;
    CliCodex, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M9.205 8.658v-2.26c0-.19.072-.333.238-.428l4.543-2.616c.619-.357 1.356-.523 2.117-.523 2.854 0 4.662 2.212 4.662 4.566 0 .167 0 .357-.024.547l-4.71-2.759a.797.797 0 00-.856 0l-5.97 3.473zm10.609 8.8V12.06c0-.333-.143-.57-.429-.737l-5.97-3.473 1.95-1.118a.433.433 0 01.476 0l4.543 2.617c1.309.76 2.189 2.378 2.189 3.948 0 1.808-1.07 3.473-2.76 4.163zM7.802 12.703l-1.95-1.142c-.167-.095-.239-.238-.239-.428V5.899c0-2.545 1.95-4.472 4.591-4.472 1 0 1.927.333 2.712.928L8.23 5.067c-.285.166-.428.404-.428.737v6.898zM12 15.128l-2.795-1.57v-3.33L12 8.658l2.795 1.57v3.33L12 15.128zm1.796 7.23c-1 0-1.927-.332-2.712-.927l4.686-2.712c.285-.166.428-.404.428-.737v-6.898l1.974 1.142c.167.095.238.238.238.428v5.233c0 2.545-1.974 4.472-4.614 4.472zm-5.637-5.303l-4.544-2.617c-1.308-.761-2.188-2.378-2.188-3.948A4.482 4.482 0 014.21 6.327v5.423c0 .333.143.571.428.738l5.947 3.449-1.95 1.118a.432.432 0 01-.476 0zm-.262 3.9c-2.688 0-4.662-2.021-4.662-4.519 0-.19.024-.38.047-.57l4.686 2.71c.286.167.571.167.856 0l5.97-3.448v2.26c0 .19-.07.333-.237.428l-4.543 2.616c-.619.357-1.356.523-2.117.523zm5.899 2.83a5.947 5.947 0 005.827-4.756C22.287 18.339 24 15.84 24 13.296c0-1.665-.713-3.282-1.998-4.448.119-.5.19-.999.19-1.498 0-3.401-2.759-5.947-5.946-5.947-.642 0-1.26.095-1.88.31A5.962 5.962 0 0010.205 0a5.947 5.947 0 00-5.827 4.757C1.713 5.447 0 7.945 0 10.49c0 1.666.713 3.283 1.998 4.448-.119.5-.19 1-.19 1.499 0 3.401 2.759 5.946 5.946 5.946.642 0 1.26-.095 1.88-.309a5.96 5.96 0 004.162 1.713z"/></g>"##;
    CliGemini, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M20.616 10.835a14.147 14.147 0 01-4.45-3.001 14.111 14.111 0 01-3.678-6.452.503.503 0 00-.975 0 14.134 14.134 0 01-3.679 6.452 14.155 14.155 0 01-4.45 3.001c-.65.28-1.318.505-2.002.678a.502.502 0 000 .975c.684.172 1.35.397 2.002.677a14.147 14.147 0 014.45 3.001 14.112 14.112 0 013.679 6.453.502.502 0 00.975 0c.172-.685.397-1.351.677-2.003a14.145 14.145 0 013.001-4.45 14.113 14.113 0 016.453-3.678.503.503 0 000-.975 13.245 13.245 0 01-2.003-.678z"/></g>"##;
    CliAgy, "24", r##"<g transform="translate(1.5 1.5) scale(0.875)" fill="#000000" fill-rule="evenodd" stroke="none"><path d="M21.751 22.607c1.34 1.005 3.35.335 1.508-1.508C17.73 15.74 18.904 1 12.037 1 5.17 1 6.342 15.74.815 21.1c-2.01 2.009.167 2.511 1.507 1.506 5.192-3.517 4.857-9.714 9.715-9.714 4.857 0 4.522 6.197 9.714 9.715z"/></g>"##;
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
        if let Some((_, bytes)) = BRAND_PNG_ASSETS.iter().find(|(p, _)| *p == path) {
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
        for (asset_path, _) in BRAND_PNG_ASSETS {
            if asset_path.starts_with(path) {
                items.push((*asset_path).into());
            }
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

#[derive(Clone, Copy, Debug)]
pub(crate) struct CliBrandStyle {
    pub icon: Icon,
    pub top: Hsla,
    pub bottom: Hsla,
    pub accent: Hsla,
}

/// Curated brand accent tokens for preview cards, stripes, and fallback SVG glyphs.
pub(crate) fn cli_brand_style(cli_tool: &str, is_dark: bool) -> CliBrandStyle {
    if cli_tool.trim() == "__custom" {
        return CliBrandStyle {
            icon: Icon::Command,
            top: rgb(0x64748b).into(),
            bottom: rgb(0x334155).into(),
            accent: if is_dark {
                rgb(0x94a3b8).into()
            } else {
                rgb(0x475569).into()
            },
        };
    }
    let icon_mark = cli_icon_for(cli_tool);
    match icon_mark {
        Icon::CliClaude => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0xec8962).into(),
            bottom: rgb(0xc45a35).into(),
            accent: if is_dark {
                rgb(0xf08c67).into()
            } else {
                rgb(0xc85c37).into()
            },
        },
        Icon::CliCodex => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x343b48).into(),
            bottom: rgb(0x141820).into(),
            accent: if is_dark {
                rgb(0xf8fafc).into()
            } else {
                rgb(0x0f172a).into()
            },
        },
        Icon::CliGemini => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x4285f4).into(),
            bottom: rgb(0x34a853).into(),
            accent: if is_dark {
                rgb(0x73adff).into()
            } else {
                rgb(0x2563eb).into()
            },
        },
        Icon::CliAgy => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x4285f4).into(),
            bottom: rgb(0x34a853).into(),
            accent: if is_dark {
                rgb(0x60a5fa).into()
            } else {
                rgb(0x2563eb).into()
            },
        },
        Icon::CliOpencode => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x475569).into(),
            bottom: rgb(0x1e293b).into(),
            accent: if is_dark {
                rgb(0xe2e8f0).into()
            } else {
                rgb(0x1e293b).into()
            },
        },
        Icon::CliKimi => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x38bdf8).into(),
            bottom: rgb(0x2563eb).into(),
            accent: if is_dark {
                rgb(0x60a5fa).into()
            } else {
                rgb(0x1d4ed8).into()
            },
        },
        Icon::CliQwen => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x3b82f6).into(),
            bottom: rgb(0x4f46e5).into(),
            accent: if is_dark {
                rgb(0x60a5fa).into()
            } else {
                rgb(0x2563eb).into()
            },
        },
        Icon::CliPi => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0xfbbf24).into(),
            bottom: rgb(0xd97706).into(),
            accent: if is_dark {
                rgb(0xfbbf24).into()
            } else {
                rgb(0xb45309).into()
            },
        },
        Icon::CliCopilot => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x94a3b8).into(),
            bottom: rgb(0x475569).into(),
            accent: if is_dark {
                rgb(0xe2e8f0).into()
            } else {
                rgb(0x1e293b).into()
            },
        },
        Icon::CliGrok => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x32353d).into(),
            bottom: rgb(0x0b0c10).into(),
            accent: if is_dark {
                rgb(0xf1f5f9).into()
            } else {
                rgb(0x18181b).into()
            },
        },
        Icon::CliDeepseek => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x5e7eff).into(),
            bottom: rgb(0x324fd9).into(),
            accent: if is_dark {
                rgb(0x6e8bff).into()
            } else {
                rgb(0x2f4ad4).into()
            },
        },
        _ => CliBrandStyle {
            icon: icon_mark,
            top: rgb(0x22c58b).into(),
            bottom: rgb(0x0b8d63).into(),
            accent: if is_dark {
                rgb(0x34d399).into()
            } else {
                rgb(0x059669).into()
            },
        },
    }
}

fn brand_png_path(cli_tool: &str, is_dark: bool) -> Option<&'static str> {
    if cli_tool.trim() == "__custom" {
        return None;
    }
    match cli_icon_for(cli_tool) {
        Icon::CliClaude => Some("brands/claude.png"),
        Icon::CliCodex => Some(if is_dark {
            "brands/openai-dark.png"
        } else {
            "brands/openai-light.png"
        }),
        Icon::CliGemini => Some("brands/gemini.png"),
        Icon::CliAgy => Some("brands/antigravity.png"),
        Icon::CliOpencode => Some(if is_dark {
            "brands/opencode-dark.png"
        } else {
            "brands/opencode-light.png"
        }),
        Icon::CliKimi => Some(if is_dark {
            "brands/kimi-dark.png"
        } else {
            "brands/kimi-light.png"
        }),
        Icon::CliQwen => Some("brands/qwen.png"),
        Icon::CliCopilot => Some(if is_dark {
            "brands/copilot-dark.png"
        } else {
            "brands/copilot-light.png"
        }),
        Icon::CliGrok => Some(if is_dark {
            "brands/grok-dark.png"
        } else {
            "brands/grok-light.png"
        }),
        Icon::CliDeepseek => Some("brands/deepseek.png"),
        _ => None,
    }
}

/// Pure, authentic full-color official vendor logo (no artificial colored box).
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
    } else if style.icon == Icon::CliPi {
        Icon::CliPi
    } else {
        Icon::Terminal
    };
    icon(mark, size, style.accent).into_any_element()
}

/// Neutral sculpted 3D glass tile housing the authentic full-color official vendor logo.
pub(crate) fn cli_brand_badge(cli_tool: &str, size: f32, t: Theme) -> Div {
    let radius = (size * 0.28).clamp(4.5, 9.5);
    let logo_size = (size * 0.72).max(12.0);
    let (tile_top, tile_bottom, rim, sheen): (Hsla, Hsla, Hsla, Hsla) = if t.is_dark {
        (
            rgb(0x1f2530).into(),
            rgb(0x13171f).into(),
            hsla(0., 0., 1., 0.14),
            hsla(0., 0., 1., 0.08),
        )
    } else {
        (
            rgb(0xffffff).into(),
            rgb(0xf1f5f9).into(),
            hsla(0.6, 0.2, 0.15, 0.12),
            hsla(0., 0., 1., 0.55),
        )
    };
    div()
        .relative()
        .w(px(size))
        .h(px(size))
        .flex_shrink_0()
        .rounded(px(radius))
        .overflow_hidden()
        .border_1()
        .border_color(rim)
        .bg(linear_gradient(
            180.,
            linear_color_stop(tile_top, 0.),
            linear_color_stop(tile_bottom, 1.),
        ))
        .shadow(vec![BoxShadow {
            color: hsla(0., 0., 0., if t.is_dark { 0.34 } else { 0.10 }),
            offset: point(px(0.), px(1.5)),
            blur_radius: px(4.0),
            spread_radius: px(0.),
        }])
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .h(px((size * 0.45).max(6.)))
                .bg(linear_gradient(
                    180.,
                    linear_color_stop(sheen, 0.),
                    linear_color_stop(hsla(0., 0., 1., 0.0), 1.),
                )),
        )
        .child(cli_brand_logo(cli_tool, logo_size, t))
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
        for (asset_path, _) in BRAND_PNG_ASSETS {
            let bytes = assets.load(asset_path).unwrap().unwrap();
            assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "{asset_path}");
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
        assert_eq!(cli_icon_for("gemini-cli"), Icon::CliGemini);
        assert_eq!(cli_icon_for("unknown-tool"), Icon::CliShell);
    }
}
