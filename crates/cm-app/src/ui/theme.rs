use cm_core::settings::AppSettings;
use cm_terminal::ColorSnapshot;
use gpui::{Font, FontFallbacks, Hsla, font, rgb};

#[derive(Clone, Copy, Debug)]
pub(crate) struct PaletteSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub description: &'static str,
    pub is_dark: bool,
    pub stage: u32,
    pub sidebar: u32,
    pub pane: u32,
    pub accent: u32,
    pub text: u32,
    // [stage, titlebar, sidebar, pane, pane_header, surface, surface_hover, input_bg,
    //  border, border_subtle, border_strong, text, text_secondary, muted,
    //  accent, accent_hover, accent_fg, green, danger, warning, selected,
    //  settings_nav, settings_canvas, settings_group]
    colors: [u32; 24],
}

// Curated 16-palette library derived from upstream CLI-Manager themes.css (10 dark + 6 light).
pub(crate) const PALETTES: &[PaletteSpec] = &[
    PaletteSpec {
        id: "terminal-emerald",
        label: "终端翡翠",
        description: "深邃黑曜石与翡翠终端绿",
        is_dark: true,
        stage: 0x08090a,
        sidebar: 0x0b0d0e,
        pane: 0x0e1114,
        accent: 0x3dd68c,
        text: 0xe6ecf1,
        colors: [
            0x08090a, 0x0b0d0e, 0x0b0d0e, 0x0e1114, 0x111519, 0x161b20, 0x1d242b, 0x101418,
            0x1f262e, 0x161b21, 0x2c3640, 0xe6ecf1, 0xb8c4ce, 0x76838f, 0x3dd68c, 0x52e39d,
            0x071a11, 0x3dd68c, 0xf25e5e, 0xe5c453, 0x11271e, 0x0d1013, 0x111519, 0x161b21,
        ],
    },
    PaletteSpec {
        id: "night-indigo",
        label: "暗夜靛蓝",
        description: "经典 Tokyo Night 沉静靛蓝",
        is_dark: true,
        stage: 0x12141f,
        sidebar: 0x161926,
        pane: 0x1a1b26,
        accent: 0x7aa2f7,
        text: 0xc0caf5,
        colors: [
            0x12141f, 0x161926, 0x161926, 0x1a1b26, 0x1f2335, 0x24283b, 0x2d334c, 0x151825,
            0x2f3652, 0x23283e, 0x3f4769, 0xc0caf5, 0xa9b1d6, 0x7c89bd, 0x7aa2f7, 0x89b4fa,
            0x0d1221, 0x9ece6a, 0xf7768e, 0xe0af68, 0x253252, 0x151824, 0x1a1d2b, 0x212538,
        ],
    },
    PaletteSpec {
        id: "catppuccin-mocha",
        label: "摩卡微光",
        description: "柔和低对比暖紫摩卡",
        is_dark: true,
        stage: 0x12121c,
        sidebar: 0x171724,
        pane: 0x1e1e2e,
        accent: 0x89b4fa,
        text: 0xcdd6f4,
        colors: [
            0x12121c, 0x171724, 0x171724, 0x1e1e2e, 0x232336, 0x292a3d, 0x313244, 0x161623,
            0x36384f, 0x28293d, 0x45475a, 0xcdd6f4, 0xbac2de, 0x9399b2, 0x89b4fa, 0xb4befe,
            0x11111b, 0xa6e3a1, 0xf38ba8, 0xf9e2af, 0x2b3552, 0x161622, 0x1c1c2b, 0x242538,
        ],
    },
    PaletteSpec {
        id: "forest-night",
        label: "森林暗夜",
        description: "低眩光深苔藓绿护眼配色",
        is_dark: true,
        stage: 0x0b100d,
        sidebar: 0x0f1612,
        pane: 0x121a16,
        accent: 0x52a36e,
        text: 0xd8e5dc,
        colors: [
            0x0b100d, 0x0f1612, 0x0f1612, 0x121a16, 0x17211c, 0x1d2922, 0x24332b, 0x0e1411,
            0x27382f, 0x1d2922, 0x354a3f, 0xd8e5dc, 0xc0d4c7, 0x86a092, 0x52a36e, 0x66b783,
            0x09160e, 0x6bc28f, 0xdc6e74, 0xd8b15f, 0x193124, 0x0f1512, 0x131b17, 0x19241e,
        ],
    },
    PaletteSpec {
        id: "graphite-red",
        label: "石墨绯红",
        description: "温润炭灰配赤陶暖红",
        is_dark: true,
        stage: 0x111010,
        sidebar: 0x161515,
        pane: 0x1a1818,
        accent: 0xd96b59,
        text: 0xe8e1dd,
        colors: [
            0x111010, 0x161515, 0x161515, 0x1a1818, 0x201d1d, 0x262222, 0x302b2b, 0x141212,
            0x362f2f, 0x262222, 0x473e3e, 0xe8e1dd, 0xd0c6c0, 0x9c908b, 0xd96b59, 0xe67e6d,
            0x1c0c09, 0x64b487, 0xe56b6f, 0xd8a855, 0x382421, 0x151313, 0x1a1818, 0x221f1f,
        ],
    },
    PaletteSpec {
        id: "carbon-black",
        label: "极简碳黑",
        description: "纯粹中性碳黑配清澈钴蓝",
        is_dark: true,
        stage: 0x0c0c0d,
        sidebar: 0x121214,
        pane: 0x161618,
        accent: 0x78a9ff,
        text: 0xf2f4f8,
        colors: [
            0x0c0c0d, 0x121214, 0x121214, 0x161618, 0x1c1c1f, 0x232327, 0x2c2c31, 0x101012,
            0x2f2f35, 0x222226, 0x42424a, 0xf2f4f8, 0xd4d8e0, 0x8c8f96, 0x78a9ff, 0x92bbff,
            0x0b1526, 0x25be6a, 0xee5396, 0xeab308, 0x1d2b44, 0x111113, 0x161619, 0x1e1e22,
        ],
    },
    PaletteSpec {
        id: "dracula-purple",
        label: "德古拉紫",
        description: "经典暗紫 Dracula 霓虹撞色",
        is_dark: true,
        stage: 0x191a24,
        sidebar: 0x21222c,
        pane: 0x282a36,
        accent: 0xbd93f9,
        text: 0xf8f8f2,
        colors: [
            0x191a24, 0x21222c, 0x21222c, 0x282a36, 0x2e3140, 0x343746, 0x414558, 0x21222c,
            0x44475a, 0x343746, 0x565a72, 0xf8f8f2, 0xd6d7df, 0x9faad6, 0xbd93f9, 0xcba8ff,
            0x181326, 0x50fa7b, 0xff7082, 0xf1fa8c, 0x382e52, 0x1e1f29, 0x252733, 0x2e3140,
        ],
    },
    PaletteSpec {
        id: "nord-frost",
        label: "北欧霜蓝",
        description: "清冽极地灰蓝低疲劳配色",
        is_dark: true,
        stage: 0x232832,
        sidebar: 0x282e3a,
        pane: 0x2e3440,
        accent: 0x88c0d0,
        text: 0xeceff4,
        colors: [
            0x232832, 0x282e3a, 0x282e3a, 0x2e3440, 0x353c4a, 0x3b4252, 0x434c5e, 0x272d38,
            0x434c5e, 0x373f4e, 0x546075, 0xeceff4, 0xd8dee9, 0xa8b5cc, 0x88c0d0, 0x9bd0df,
            0x152429, 0xa3be8c, 0xf8949e, 0xebcb8b, 0x334756, 0x262c37, 0x2d333f, 0x363d4b,
        ],
    },
    PaletteSpec {
        id: "rose-moon",
        label: "暗夜玫瑰",
        description: "柔雾紫黑与玫瑰金 Rosé Pine",
        is_dark: true,
        stage: 0x181624,
        sidebar: 0x1f1d2e,
        pane: 0x232136,
        accent: 0xea9a97,
        text: 0xe0def4,
        colors: [
            0x181624, 0x1f1d2e, 0x1f1d2e, 0x232136, 0x2a273f, 0x312e49, 0x393552, 0x1c1a2c,
            0x3e3a59, 0x2f2c47, 0x524d73, 0xe0def4, 0xc4c1dc, 0x908caa, 0xea9a97, 0xf2b1ae,
            0x261418, 0x9ccfd8, 0xeb6f92, 0xf6c177, 0x3d2c3b, 0x1d1b2b, 0x242237, 0x2d2a44,
        ],
    },
    PaletteSpec {
        id: "github-dark",
        label: "GitHub 深色",
        description: "经典代码托管高辨识暗色",
        is_dark: true,
        stage: 0x090c10,
        sidebar: 0x0d1117,
        pane: 0x11161d,
        accent: 0x58a6ff,
        text: 0xe6edf3,
        colors: [
            0x090c10, 0x0d1117, 0x0d1117, 0x11161d, 0x161b22, 0x1c2128, 0x262c36, 0x0d1117,
            0x30363d, 0x21262d, 0x424a53, 0xe6edf3, 0xc9d1d9, 0x8b949e, 0x58a6ff, 0x79b8ff,
            0x08172b, 0x3fb950, 0xf85149, 0xd29922, 0x1b2d45, 0x0d1117, 0x12171f, 0x181e27,
        ],
    },
    PaletteSpec {
        id: "emerald-mist",
        label: "翡翠薄雾",
        description: "微冷雾白与清透翡翠绿",
        is_dark: false,
        stage: 0xe8eeeb,
        sidebar: 0xf4f8f6,
        pane: 0xffffff,
        accent: 0x047857,
        text: 0x18211d,
        colors: [
            0xe8eeeb, 0xf4f8f6, 0xf4f8f6, 0xffffff, 0xf7faf8, 0xf1f5f3, 0xe4ece8, 0xffffff,
            0xd4ded9, 0xe4ebe7, 0xbbc9c2, 0x18211d, 0x3c4742, 0x55645e, 0x047857, 0x065f46,
            0xffffff, 0x047857, 0xc81e1e, 0x925408, 0xdff2e9, 0xf1f6f3, 0xf8fbf9, 0xffffff,
        ],
    },
    PaletteSpec {
        id: "warm-paper",
        label: "暖白纸笺",
        description: "柔和纸质暖米白与赤赭",
        is_dark: false,
        stage: 0xedeae4,
        sidebar: 0xf6f4ef,
        pane: 0xffffff,
        accent: 0x9f4f1c,
        text: 0x2c2723,
        colors: [
            0xedeae4, 0xf6f4ef, 0xf6f4ef, 0xffffff, 0xfaf8f5, 0xf2efe9, 0xe7e2d9, 0xffffff,
            0xdad3c9, 0xe8e2d9, 0xc4bbb0, 0x2c2723, 0x4f4842, 0x625a52, 0x9f4f1c, 0x874115,
            0xffffff, 0x1f6e49, 0xb52430, 0x8a5107, 0xf4e4d6, 0xf3f0ea, 0xfaf8f4, 0xffffff,
        ],
    },
    PaletteSpec {
        id: "cream-green",
        label: "奶油森绿",
        description: "温润淡绿底色配松林翠",
        is_dark: false,
        stage: 0xe6ede6,
        sidebar: 0xf2f7f2,
        pane: 0xfdfefd,
        accent: 0x2e643d,
        text: 0x232e27,
        colors: [
            0xe6ede6, 0xf2f7f2, 0xf2f7f2, 0xfdfefd, 0xf4f8f4, 0xedf3ed, 0xe0eae0, 0xffffff,
            0xcfdace, 0xe0e9e0, 0xb4c4b5, 0x232e27, 0x415047, 0x526157, 0x2e643d, 0x245131,
            0xffffff, 0x1e6e48, 0xb5303b, 0x8a5308, 0xddece0, 0xedf3ed, 0xf7faf7, 0xffffff,
        ],
    },
    PaletteSpec {
        id: "apple-pure",
        label: "极简纯白",
        description: "通透纯净白底与系统蓝",
        is_dark: false,
        stage: 0xeeeff2,
        sidebar: 0xf6f7f9,
        pane: 0xffffff,
        accent: 0x0060cc,
        text: 0x1d1d1f,
        colors: [
            0xeeeff2, 0xf6f7f9, 0xf6f7f9, 0xffffff, 0xf8f9fb, 0xf2f3f6, 0xe5e7ec, 0xffffff,
            0xd8dbe2, 0xe6e8ee, 0xc0c5cf, 0x1d1d1f, 0x424246, 0x59595f, 0x0060cc, 0x004da3,
            0xffffff, 0x1a7f37, 0xc9261c, 0x925408, 0xdeecff, 0xf3f4f7, 0xf9fafb, 0xffffff,
        ],
    },
    PaletteSpec {
        id: "nord-snow",
        label: "北欧雪白",
        description: "冷冽雪暴白配深海青蓝",
        is_dark: false,
        stage: 0xe5e9f0,
        sidebar: 0xeceff4,
        pane: 0xf9fafc,
        accent: 0x3b5f8a,
        text: 0x2e3440,
        colors: [
            0xe5e9f0, 0xeceff4, 0xeceff4, 0xf9fafc, 0xf2f4f8, 0xe9edf3, 0xd8dee9, 0xffffff,
            0xd0d7e3, 0xe0e5ee, 0xb8c2d3, 0x2e3440, 0x434c5e, 0x4e5b6f, 0x3b5f8a, 0x2f4e73,
            0xffffff, 0x286b3d, 0xb02e3a, 0x875308, 0xdbe6f3, 0xebeff5, 0xf6f8fb, 0xffffff,
        ],
    },
    PaletteSpec {
        id: "rose-dawn",
        label: "浅玫晨曦",
        description: "暖柔羊皮纸与浅玫瑰红",
        is_dark: false,
        stage: 0xf2e9e1,
        sidebar: 0xfaf4ed,
        pane: 0xfffaf3,
        accent: 0x9c4660,
        text: 0x454063,
        colors: [
            0xf2e9e1, 0xfaf4ed, 0xfaf4ed, 0xfffaf3, 0xf7efe7, 0xf2e9e1, 0xe9ddd3, 0xffffff,
            0xdfd3c8, 0xebdfd5, 0xcabbb0, 0x454063, 0x5c5775, 0x625d78, 0x9c4660, 0x82374e,
            0xffffff, 0x23637a, 0xb91c1c, 0x8e4c09, 0xf3dfe5, 0xf6eee6, 0xfcf6ef, 0xffffff,
        ],
    },
];

/// Independent 16-color ANSI terminal color scheme (plus default fg/bg/cursor/selection).
#[derive(Clone, Copy, Debug)]
pub(crate) struct TerminalSchemeSpec {
    pub id: &'static str,
    pub label: &'static str,
    pub is_dark: bool,
    pub bg: u32,
    pub fg: u32,
    pub cursor: u32,
    pub ansi: [u32; 16],
}

pub(crate) const TERMINAL_SCHEMES: &[TerminalSchemeSpec] = &[
    TerminalSchemeSpec {
        id: "tokyo-night",
        label: "Tokyo Night（深靛蓝）",
        is_dark: true,
        bg: 0x1a1b26,
        fg: 0xc0caf5,
        cursor: 0x7aa2f7,
        ansi: [
            0x15161e, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xa9b1d6,
            0x6a76a6, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5,
        ],
    },
    TerminalSchemeSpec {
        id: "emerald-obsidian",
        label: "终端翡翠（黑曜石）",
        is_dark: true,
        bg: 0x0e1114,
        fg: 0xe6ecf1,
        cursor: 0x3dd68c,
        ansi: [
            0x14191f, 0xf25e5e, 0x3dd68c, 0xe5c453, 0x5aa9ff, 0xc084fc, 0x4fd1c5, 0xc5d1db,
            0x566370, 0xff7b7b, 0x5be3a0, 0xf2d66b, 0x7cc0ff, 0xd4a5ff, 0x72e6db, 0xf3f7fa,
        ],
    },
    TerminalSchemeSpec {
        id: "catppuccin-mocha",
        label: "Catppuccin Mocha",
        is_dark: true,
        bg: 0x1e1e2e,
        fg: 0xcdd6f4,
        cursor: 0xf5e0dc,
        ansi: [
            0x45475a, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xbac2de,
            0x585b70, 0xf38ba8, 0xa6e3a1, 0xf9e2af, 0x89b4fa, 0xf5c2e7, 0x94e2d5, 0xa6adc8,
        ],
    },
    TerminalSchemeSpec {
        id: "dracula",
        label: "Dracula（德古拉紫）",
        is_dark: true,
        bg: 0x282a36,
        fg: 0xf8f8f2,
        cursor: 0xbd93f9,
        ansi: [
            0x21222c, 0xff5555, 0x50fa7b, 0xf1fa8c, 0xbd93f9, 0xff79c6, 0x8be9fd, 0xf8f8f2,
            0x6272a4, 0xff6e6e, 0x69ff94, 0xffffa5, 0xd6acff, 0xff92df, 0xa4ffff, 0xffffff,
        ],
    },
    TerminalSchemeSpec {
        id: "nord",
        label: "Nord（北欧极地）",
        is_dark: true,
        bg: 0x2e3440,
        fg: 0xd8dee9,
        cursor: 0x88c0d0,
        ansi: [
            0x3b4252, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x88c0d0, 0xe5e9f0,
            0x71819c, 0xbf616a, 0xa3be8c, 0xebcb8b, 0x81a1c1, 0xb48ead, 0x8fbcbb, 0xeceff4,
        ],
    },
    TerminalSchemeSpec {
        id: "one-dark-pro",
        label: "One Dark Pro",
        is_dark: true,
        bg: 0x1e222a,
        fg: 0xabb2bf,
        cursor: 0x528bff,
        ansi: [
            0x282c34, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xdcdfe4,
            0x5c6370, 0xe06c75, 0x98c379, 0xe5c07b, 0x61afef, 0xc678dd, 0x56b6c2, 0xffffff,
        ],
    },
    TerminalSchemeSpec {
        id: "gruvbox-dark",
        label: "Gruvbox Dark（复古暖调）",
        is_dark: true,
        bg: 0x1d2021,
        fg: 0xebdbb2,
        cursor: 0xfe8019,
        ansi: [
            0x282828, 0xcc241d, 0x98971a, 0xd79921, 0x458588, 0xb16286, 0x689d6a, 0xa89984,
            0x928374, 0xfb4934, 0xb8bb26, 0xfabd2f, 0x83a598, 0xd3869b, 0x8ec07c, 0xebdbb2,
        ],
    },
    TerminalSchemeSpec {
        id: "rose-pine",
        label: "Rosé Pine（暗夜玫瑰）",
        is_dark: true,
        bg: 0x191724,
        fg: 0xe0def4,
        cursor: 0xea9a97,
        ansi: [
            0x26233a, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
            0x6e6a86, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
        ],
    },
    TerminalSchemeSpec {
        id: "github-dark",
        label: "GitHub Dark",
        is_dark: true,
        bg: 0x0d1117,
        fg: 0xe6edf3,
        cursor: 0x58a6ff,
        ansi: [
            0x484f58, 0xff7b72, 0x3fb950, 0xd29922, 0x58a6ff, 0xbc8cff, 0x39c5cf, 0xb1bac4,
            0x6e7681, 0xffa198, 0x56d364, 0xe3b341, 0x79c0ff, 0xd2a8ff, 0x56d4dd, 0xf0f6fc,
        ],
    },
    TerminalSchemeSpec {
        id: "monokai-pro",
        label: "Monokai Pro",
        is_dark: true,
        bg: 0x222024,
        fg: 0xfcfcfa,
        cursor: 0xffd866,
        ansi: [
            0x403e41, 0xff6188, 0xa9dc76, 0xffd866, 0xfc9867, 0xab9df2, 0x78dce8, 0xfcfcfa,
            0x727072, 0xff6188, 0xa9dc76, 0xffd866, 0xfc9867, 0xab9df2, 0x78dce8, 0xfcfcfa,
        ],
    },
    TerminalSchemeSpec {
        id: "github-light",
        label: "GitHub Light（浅色清爽）",
        is_dark: false,
        bg: 0xffffff,
        fg: 0x1f2328,
        cursor: 0x0969da,
        ansi: [
            0x24292f, 0xcf222e, 0x116329, 0x7d4e00, 0x0969da, 0x8250df, 0x1b7c83, 0x6e7781,
            0x57606a, 0xa40e26, 0x1a7f37, 0x9a6700, 0x218bff, 0xa475f9, 0x3192aa, 0x8c959f,
        ],
    },
    TerminalSchemeSpec {
        id: "solarized-light",
        label: "Solarized Light（护眼纸笺）",
        is_dark: false,
        bg: 0xfdf6e3,
        fg: 0x586e75,
        cursor: 0x268bd2,
        ansi: [
            0x073642, 0xc92a27, 0x5c7000, 0x8a6100, 0x1b6ca8, 0xb3266d, 0x1a7870, 0x586e75,
            0x586e75, 0xb84010, 0x5c7000, 0x8a6100, 0x1b6ca8, 0x5c5fb8, 0x1a7870, 0x002b36,
        ],
    },
];

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TerminalColors {
    pub bg: Hsla,
    pub fg: Hsla,
    pub cursor: Hsla,
    pub bg_rgb: ColorSnapshot,
    pub fg_rgb: ColorSnapshot,
    pub ansi: [Hsla; 16],
}

fn hex_to_snapshot(hex: u32) -> ColorSnapshot {
    ColorSnapshot {
        r: ((hex >> 16) & 0xff) as u8,
        g: ((hex >> 8) & 0xff) as u8,
        b: (hex & 0xff) as u8,
    }
}

pub(crate) fn resolve_terminal_colors(settings: &AppSettings, ui_theme: Theme) -> TerminalColors {
    if settings.terminal_color_scheme != "follow" {
        if let Some(spec) = TERMINAL_SCHEMES
            .iter()
            .find(|s| s.id == settings.terminal_color_scheme)
        {
            return TerminalColors {
                bg: rgb(spec.bg).into(),
                fg: rgb(spec.fg).into(),
                cursor: rgb(spec.cursor).into(),
                bg_rgb: hex_to_snapshot(spec.bg),
                fg_rgb: hex_to_snapshot(spec.fg),
                ansi: spec.ansi.map(|c| rgb(c).into()),
            };
        }
    }
    // Follow the active UI palette while using matching refined ANSI 16-color tables.
    let ansi_scheme_id = match ui_theme.palette_id {
        "night-indigo" => "tokyo-night",
        "catppuccin-mocha" => "catppuccin-mocha",
        "dracula-purple" => "dracula",
        "nord-frost" => "nord",
        "rose-moon" => "rose-pine",
        "github-dark" => "github-dark",
        "graphite-red" => "gruvbox-dark",
        "warm-paper" | "rose-dawn" => "solarized-light",
        "emerald-mist" | "cream-green" | "apple-pure" | "nord-snow" => "github-light",
        _ => "emerald-obsidian",
    };
    let spec = TERMINAL_SCHEMES
        .iter()
        .find(|s| s.id == ansi_scheme_id)
        .unwrap_or(&TERMINAL_SCHEMES[1]);
    let palette_spec = PALETTES
        .iter()
        .find(|p| p.id == ui_theme.palette_id)
        .unwrap_or(&PALETTES[0]);
    TerminalColors {
        bg: ui_theme.pane,
        fg: ui_theme.text,
        cursor: ui_theme.accent,
        bg_rgb: hex_to_snapshot(palette_spec.pane),
        fg_rgb: hex_to_snapshot(palette_spec.text),
        ansi: spec.ansi.map(|c| rgb(c).into()),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Theme {
    pub palette_id: &'static str,
    pub is_dark: bool,
    pub stage: Hsla,
    pub titlebar: Hsla,
    pub sidebar: Hsla,
    pub pane: Hsla,
    pub pane_header: Hsla,
    pub surface: Hsla,
    pub surface_hover: Hsla,
    pub input_bg: Hsla,
    pub border: Hsla,
    pub border_subtle: Hsla,
    pub border_strong: Hsla,
    pub text: Hsla,
    pub text_secondary: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub accent_hover: Hsla,
    pub accent_fg: Hsla,
    pub accent_soft: Hsla,
    pub selected: Hsla,
    pub danger: Hsla,
    pub danger_soft: Hsla,
    pub green: Hsla,
    pub green_soft: Hsla,
    pub warning: Hsla,
    pub info: Hsla,
    pub teal: Hsla,
    pub violet: Hsla,
    pub amber: Hsla,
    pub tip: Hsla,
    pub settings_nav: Hsla,
    pub settings_canvas: Hsla,
    pub settings_group: Hsla,
}

impl Theme {
    pub fn resolve(theme: &str, palette: &str) -> Self {
        let light = theme == "light";
        let normalized = match palette {
            "warm-obsidian" => "graphite-red",
            other => other,
        };
        let default_index = PALETTES
            .iter()
            .position(|p| p.is_dark != light)
            .unwrap_or(0);
        let spec = PALETTES
            .iter()
            .find(|p| p.id == normalized && p.is_dark != light)
            .unwrap_or(&PALETTES[default_index]);
        let c = spec.colors.map(|hex| Hsla::from(rgb(hex)));
        Self {
            palette_id: spec.id,
            is_dark: spec.is_dark,
            stage: c[0],
            titlebar: c[1],
            sidebar: c[2],
            pane: c[3],
            pane_header: c[4],
            surface: c[5],
            surface_hover: c[6],
            input_bg: c[7],
            border: c[8],
            border_subtle: c[9],
            border_strong: c[10],
            text: c[11],
            text_secondary: c[12],
            muted: c[13],
            accent: c[14],
            accent_hover: c[15],
            accent_fg: c[16],
            accent_soft: c[14].opacity(if spec.is_dark { 0.13 } else { 0.11 }),
            selected: c[20],
            danger: c[18],
            danger_soft: c[18].opacity(0.12),
            green: c[17],
            green_soft: c[17].opacity(0.12),
            warning: c[19],
            info: Hsla::from(rgb(if spec.is_dark { 0x38bdf8 } else { 0x0369a1 })),
            teal: Hsla::from(rgb(if spec.is_dark { 0x2dd4bf } else { 0x0f766e })),
            violet: Hsla::from(rgb(if spec.is_dark { 0xa78bfa } else { 0x6d28d9 })),
            amber: Hsla::from(rgb(if spec.is_dark { 0xf59e0b } else { 0x9a4d08 })),
            tip: Hsla::from(rgb(if spec.is_dark { 0x3dd68c } else { 0x047857 })),
            settings_nav: c[21],
            settings_canvas: c[22],
            settings_group: c[23],
        }
    }

    pub fn from_settings(settings: &AppSettings) -> Self {
        Self::resolve(&settings.theme, &settings.palette)
    }
}

pub(crate) fn ui_font(family: &str) -> Font {
    Font {
        fallbacks: Some(FontFallbacks::from_fonts(vec![
            "Segoe UI".into(),
            "Microsoft YaHei UI".into(),
            "Yu Gothic UI".into(),
            "Meiryo UI".into(),
            "HarmonyOS Sans".into(),
            "Noto Sans SC".into(),
            "MiSans".into(),
            "Microsoft YaHei".into(),
        ])),
        ..font(family.to_owned())
    }
}

pub(crate) fn color(hex: &str, fallback: Hsla) -> Hsla {
    u32::from_str_radix(hex.trim_start_matches('#'), 16)
        .ok()
        .filter(|_| hex.trim_start_matches('#').len() == 6)
        .map(|value| rgb(value).into())
        .unwrap_or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_light_and_conflicting_palettes_resolve_to_the_right_mode() {
        assert_eq!(
            Theme::resolve("light", "terminal-emerald").palette_id,
            "emerald-mist"
        );
        assert_eq!(
            Theme::resolve("dark", "warm-paper").palette_id,
            "terminal-emerald"
        );
        assert_eq!(
            Theme::resolve("dark", "warm-obsidian").palette_id,
            "graphite-red"
        );
        assert_eq!(
            Theme::resolve("dark", "unknown").palette_id,
            "terminal-emerald"
        );
    }

    #[test]
    fn curated_palettes_resolve_distinct_depth_and_matching_preview_tokens() {
        assert_eq!(PALETTES.iter().filter(|p| p.is_dark).count(), 10);
        assert_eq!(PALETTES.iter().filter(|p| !p.is_dark).count(), 6);
        assert_eq!(TERMINAL_SCHEMES.len(), 12);
        for p in PALETTES {
            let t = Theme::resolve(if p.is_dark { "dark" } else { "light" }, p.id);
            assert_eq!(t.palette_id, p.id);
            assert_eq!(t.is_dark, p.is_dark);
            assert_eq!(t.stage, rgb(p.stage).into());
            assert_eq!(t.sidebar, rgb(p.sidebar).into());
            assert_eq!(t.pane, rgb(p.pane).into());
            assert_eq!(t.accent, rgb(p.accent).into());
            assert_eq!(t.text, rgb(p.text).into());
            assert_ne!(t.stage, t.pane);
            assert_ne!(t.pane, t.pane_header);
            assert_eq!(AppSettings::palette_is_light(p.id), !p.is_dark);
        }
    }

    fn wcag_contrast(fg_hex: u32, bg_hex: u32) -> f64 {
        fn channel(byte: u8) -> f64 {
            let c = f64::from(byte) / 255.0;
            if c <= 0.03928 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        fn lum(hex: u32) -> f64 {
            0.2126 * channel(((hex >> 16) & 0xff) as u8)
                + 0.7152 * channel(((hex >> 8) & 0xff) as u8)
                + 0.0722 * channel((hex & 0xff) as u8)
        }
        let (l1, l2) = (lum(fg_hex), lum(bg_hex));
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn all_palettes_meet_wcag_aa_contrast_and_distinct_semantic_roles() {
        for p in PALETTES {
            let surface = p.colors[5];
            let pane = p.colors[3];
            let text = p.colors[11];
            let muted = p.colors[13];
            let accent = p.colors[14];
            let accent_fg = p.colors[16];
            let green = p.colors[17];
            let danger = p.colors[18];
            let warning = p.colors[19];

            assert!(
                wcag_contrast(text, pane) >= 7.0,
                "{}: text/pane contrast too low",
                p.id
            );
            assert!(
                wcag_contrast(muted, pane) >= 4.5,
                "{}: muted/pane contrast too low ({:.2})",
                p.id,
                wcag_contrast(muted, pane)
            );
            assert!(
                wcag_contrast(accent_fg, accent) >= 4.5,
                "{}: accent_fg/accent contrast too low ({:.2})",
                p.id,
                wcag_contrast(accent_fg, accent)
            );
            assert!(
                wcag_contrast(danger, surface) >= 4.2,
                "{}: danger/surface contrast too low ({:.2})",
                p.id,
                wcag_contrast(danger, surface)
            );
            assert!(
                wcag_contrast(warning, surface) >= 4.2,
                "{}: warning/surface contrast too low ({:.2})",
                p.id,
                wcag_contrast(warning, surface)
            );
            assert!(
                wcag_contrast(green, surface) >= 4.2,
                "{}: green/surface contrast too low ({:.2})",
                p.id,
                wcag_contrast(green, surface)
            );
            assert_ne!(accent, danger, "{}: accent and danger must be distinct", p.id);
        }
    }
}
