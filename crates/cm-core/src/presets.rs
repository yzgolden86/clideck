//! Built-in AI CLI and shell command presets (M1).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CliPreset {
    pub id: &'static str,
    pub command: &'static str,
    pub label: &'static str,
    pub badge: &'static str,
    pub accent_hex: &'static str,
}

pub const CLI_PRESETS: &[CliPreset] = &[
    CliPreset {
        id: "",
        command: "",
        label: "Shell",
        badge: ">_",
        accent_hex: "#7DD3FC",
    },
    CliPreset {
        id: "claude",
        command: "claude",
        label: "Claude Code",
        badge: "CL",
        accent_hex: "#E57A54",
    },
    CliPreset {
        id: "codex",
        command: "codex",
        label: "Codex CLI",
        badge: "CX",
        accent_hex: "#7A9DFF",
    },
    CliPreset {
        id: "agy",
        command: "agy",
        label: "Antigravity CLI",
        badge: "AG",
        accent_hex: "#38BDF8",
    },
    CliPreset {
        id: "codebuddy",
        command: "codebuddy",
        label: "WorkBuddy Code",
        badge: "WB",
        accent_hex: "#00D2A0",
    },
    CliPreset {
        id: "hermes",
        command: "hermes",
        label: "Hermes",
        badge: "HM",
        accent_hex: "#F5A623",
    },
    CliPreset {
        id: "opencode",
        command: "opencode",
        label: "OpenCode",
        badge: "OC",
        accent_hex: "#CBD5E1",
    },
    CliPreset {
        id: "kimi",
        command: "kimi",
        label: "Kimi",
        badge: "KM",
        accent_hex: "#38BDF8",
    },
    CliPreset {
        id: "qwen",
        command: "qwen",
        label: "Qwen Code",
        badge: "QW",
        accent_hex: "#8B6CFF",
    },
    CliPreset {
        id: "pi",
        command: "pi",
        label: "Pi Coding Agent",
        badge: "PI",
        accent_hex: "#F59E0B",
    },
    CliPreset {
        id: "copilot",
        command: "copilot",
        label: "GitHub Copilot CLI",
        badge: "CP",
        accent_hex: "#7C8CFF",
    },
    CliPreset {
        id: "grok",
        command: "grok",
        label: "Grok Build",
        badge: "GK",
        accent_hex: "#F1F5F9",
    },
    CliPreset {
        id: "dsh-tui",
        command: "dsh-tui",
        label: "DeepSeek Harness",
        badge: "DS",
        accent_hex: "#4D6BFE",
    },
];

pub fn find_preset(cli_tool: &str) -> Option<&'static CliPreset> {
    let trimmed = cli_tool.trim();
    if trimmed.is_empty() {
        return CLI_PRESETS.first();
    }
    let command = if let Some(quoted) = trimmed.strip_prefix('"') {
        quoted.split('"').next()?
    } else if let Some(quoted) = trimmed.strip_prefix('\'') {
        quoted.split('\'').next()?
    } else {
        trimmed.split_whitespace().next()?
    };
    let basename = command.rsplit(['/', '\\']).next()?.to_lowercase();
    let mut normalized = basename.as_str();
    for suffix in [".cmd", ".exe", ".bat", ".ps1"] {
        if let Some(stem) = normalized.strip_suffix(suffix) {
            normalized = stem;
            break;
        }
    }
    normalized = match normalized {
        "deepseek-harness" | "deepseek" => "dsh-tui",
        "antigravity" | "antigravity-cli" => "agy",
        "claude-code" => "claude",
        "codex-cli" => "codex",
        "codebuddy-code" | "workbuddy" | "workbuddy-code" => "codebuddy",
        "hermes-agent" => "hermes",
        "github-copilot" | "copilot-cli" => "copilot",
        other => other,
    };
    if normalized.is_empty() {
        return None;
    }
    CLI_PRESETS
        .iter()
        .find(|preset| preset.id == normalized || preset.command == normalized)
}
