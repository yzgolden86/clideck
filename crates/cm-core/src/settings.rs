use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{CoreError, Result};

pub const DATA_DIR_ENV: &str = "CLIDECK_DATA_DIR";
pub const LEGACY_TERMDECK_DATA_DIR_ENV: &str = "TERMDECK_DATA_DIR";
pub const LEGACY_V2_DATA_DIR_ENV: &str = "CLI_MANAGER_V2_DATA_DIR";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OpenMode {
    #[default]
    Embedded,
    External,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    pub theme: String,
    pub language: String,
    pub palette: String,
    pub default_shell: String,
    pub default_open_mode: OpenMode,
    pub external_terminal: String,
    pub terminal_font_family: String,
    pub terminal_font_size: f32,
    pub terminal_line_height: f32,
    pub terminal_cursor_style: String,
    pub terminal_color_scheme: String,
    pub bg_enabled: bool,
    pub bg_image_path: String,
    pub bg_fill_workspace: bool,
    pub bg_opacity: f32,
    pub bg_darken: f32,
    pub bg_fit: String,
    pub enable_agent_hooks: bool,
    pub taskbar_flash_on_notify: bool,
    pub copy_on_select: bool,
    pub right_click_action: String,
    pub click_move_cursor: String,
    pub terminal_history_mode: String,
    pub close_action: String,
    pub ui_font_family: String,
    pub sidebar_width: f32,
    pub right_drawer_width: f32,
    pub right_preview_width: f32,
    pub auto_restore_workspace: bool,
    pub cli_preset_order: Vec<String>,
    pub show_git_branch: bool,
    pub herdr_group_mode: String,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: "dark".into(),
            language: "zh-CN".into(),
            palette: "terminal-emerald".into(),
            default_shell: String::new(),
            default_open_mode: OpenMode::Embedded,
            external_terminal: "wt".into(),
            terminal_font_family: "Cascadia Mono".into(),
            terminal_font_size: 14.0,
            terminal_line_height: 1.28,
            terminal_cursor_style: "block".into(),
            terminal_color_scheme: "follow".into(),
            bg_enabled: false,
            bg_image_path: String::new(),
            bg_fill_workspace: false,
            bg_opacity: 0.35,
            bg_darken: 0.45,
            bg_fit: "cover".into(),
            enable_agent_hooks: true,
            taskbar_flash_on_notify: true,
            copy_on_select: true,
            right_click_action: "menu".into(),
            click_move_cursor: "click".into(),
            terminal_history_mode: "session".into(),
            close_action: "ask".into(),
            ui_font_family: "Microsoft YaHei UI".into(),
            sidebar_width: 260.0,
            right_drawer_width: 308.0,
            right_preview_width: 468.0,
            auto_restore_workspace: false,
            cli_preset_order: Vec::new(),
            show_git_branch: true,
            herdr_group_mode: "project".into(),
        }
    }
}

impl AppSettings {
    pub fn palette_is_light(palette: &str) -> bool {
        matches!(
            palette,
            "emerald-mist"
                | "warm-paper"
                | "cream-green"
                | "apple-pure"
                | "nord-snow"
                | "rose-dawn"
        )
    }

    pub fn load(path: impl AsRef<Path>) -> Result<Self> {
        let contents = match fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let settings: Self = toml::from_str(&contents)?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn load_or_recover(path: impl AsRef<Path>) -> Result<(Self, Vec<String>)> {
        let path = path.as_ref();
        match Self::load(path) {
            Ok(settings) => Ok((settings, Vec::new())),
            Err(crate::CoreError::Io(error)) if error.kind() == ErrorKind::NotFound => {
                Ok((Self::default(), Vec::new()))
            }
            Err(crate::CoreError::Io(error)) => Err(error.into()),
            Err(error) => {
                let backup = path.with_file_name(format!(
                    "{}.corrupt.{}",
                    path.file_name().and_then(|name| name.to_str()).unwrap_or("settings.toml"),
                    crate::model::now_timestamp().replace([':', '-'], "")
                ));
                let backup_notice = match fs::rename(path, &backup) {
                    Ok(()) => format!("Corrupt settings were moved to {}", backup.display()),
                    Err(move_error) => format!("Could not back up corrupt settings: {move_error}"),
                };
                Ok((Self::default(), vec![format!("Settings were reset after a load error ({error}). {backup_notice}")]))
            }
        }
    }

    pub fn save(&self, path: impl AsRef<Path>) -> Result<()> {
        self.validate()?;
        let contents = toml::to_string_pretty(self)?;
        let path = path.as_ref();
        crate::atomic_file::write_atomic(path, contents.as_bytes(), "settings")?;
        Ok(())
    }

    pub fn load_default() -> Result<Self> {
        Self::load(AppPaths::resolve(None)?.settings_path())
    }

    pub fn save_default(&self) -> Result<()> {
        self.save(AppPaths::resolve(None)?.settings_path())
    }

    fn validate(&self) -> Result<()> {
        if !matches!(self.theme.as_str(), "dark" | "light") {
            return Err(CoreError::InvalidInput(
                "theme must be dark or light".into(),
            ));
        }
        if !matches!(self.language.as_str(), "zh-CN" | "en" | "zh-TW" | "ja") {
            return Err(CoreError::InvalidInput(
                "language must be zh-CN, en, zh-TW, or ja".into(),
            ));
        }
        if !matches!(
            self.palette.as_str(),
            "terminal-emerald"
                | "night-indigo"
                | "catppuccin-mocha"
                | "forest-night"
                | "graphite-red"
                | "carbon-black"
                | "dracula-purple"
                | "nord-frost"
                | "rose-moon"
                | "github-dark"
                | "warm-obsidian"
                | "emerald-mist"
                | "warm-paper"
                | "cream-green"
                | "apple-pure"
                | "nord-snow"
                | "rose-dawn"
        ) {
            return Err(CoreError::InvalidInput("unknown appearance palette".into()));
        }
        if !matches!(
            self.terminal_cursor_style.as_str(),
            "block" | "beam" | "underline"
        ) {
            return Err(CoreError::InvalidInput(
                "terminal_cursor_style must be block, beam, or underline".into(),
            ));
        }
        if !matches!(
            self.terminal_color_scheme.as_str(),
            "follow" | "tokyo-night" | "emerald-obsidian" | "catppuccin-mocha"
                | "dracula" | "nord" | "one-dark-pro" | "gruvbox-dark" | "rose-pine"
                | "github-dark" | "monokai-pro" | "github-light" | "solarized-light"
        ) {
            return Err(CoreError::InvalidInput("unknown terminal color scheme".into()));
        }
        if !matches!(self.bg_fit.as_str(), "cover" | "contain") {
            return Err(CoreError::InvalidInput(
                "bg_fit must be cover or contain".into(),
            ));
        }
        if !matches!(
            self.right_click_action.as_str(),
            "menu" | "smart" | "paste"
        ) {
            return Err(CoreError::InvalidInput(
                "right_click_action must be menu, smart, or paste".into(),
            ));
        }
        if !matches!(
            self.click_move_cursor.as_str(),
            "click" | "alt-click" | "off"
        ) {
            return Err(CoreError::InvalidInput(
                "click_move_cursor must be click, alt-click, or off".into(),
            ));
        }
        if !matches!(
            self.terminal_history_mode.as_str(),
            "session" | "project" | "global"
        ) {
            return Err(CoreError::InvalidInput(
                "terminal_history_mode must be session, project, or global".into(),
            ));
        }
        if !matches!(self.close_action.as_str(), "ask" | "minimize" | "exit") {
            return Err(CoreError::InvalidInput(
                "close_action must be ask, minimize, or exit".into(),
            ));
        }
        if !matches!(self.herdr_group_mode.as_str(), "project" | "agent") {
            return Err(CoreError::InvalidInput(
                "herdr_group_mode must be project or agent".into(),
            ));
        }
        if !self.terminal_line_height.is_finite()
            || !(1.0..=2.2).contains(&self.terminal_line_height)
        {
            return Err(CoreError::InvalidInput(
                "terminal_line_height must be between 1.0 and 2.2".into(),
            ));
        }
        if !self.bg_opacity.is_finite() || !(0.05..=1.0).contains(&self.bg_opacity) {
            return Err(CoreError::InvalidInput(
                "bg_opacity must be between 0.05 and 1.0".into(),
            ));
        }
        if !self.bg_darken.is_finite() || !(0.0..=0.95).contains(&self.bg_darken) {
            return Err(CoreError::InvalidInput(
                "bg_darken must be between 0.0 and 0.95".into(),
            ));
        }
        if !matches!(
            self.external_terminal.as_str(),
            "wt" | "pwsh" | "powershell" | "cmd"
        ) {
            return Err(CoreError::InvalidInput(
                "external_terminal must be wt, pwsh, powershell, or cmd".into(),
            ));
        }
        if !self.terminal_font_size.is_finite() || !(8.0..=40.0).contains(&self.terminal_font_size) {
            return Err(CoreError::InvalidInput(
                "terminal_font_size must be between 8 and 40".into(),
            ));
        }
        if !self.sidebar_width.is_finite() || !(180.0..=800.0).contains(&self.sidebar_width) {
            return Err(CoreError::InvalidInput(
                "sidebar_width must be between 180 and 800".into(),
            ));
        }
        if !self.right_drawer_width.is_finite() || !(200.0..=1200.0).contains(&self.right_drawer_width) {
            return Err(CoreError::InvalidInput(
                "right_drawer_width must be between 200 and 1200".into(),
            ));
        }
        if !self.right_preview_width.is_finite() || !(240.0..=1400.0).contains(&self.right_preview_width) {
            return Err(CoreError::InvalidInput(
                "right_preview_width must be between 240 and 1400".into(),
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_light_settings_keep_their_theme_and_receive_a_palette_default() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "theme = 'light'\n").unwrap();
        let settings = AppSettings::load(&path).unwrap();
        assert_eq!(settings.theme, "light");
        assert_eq!(settings.palette, "terminal-emerald");
    }

    #[test]
    fn corrupt_settings_are_backed_up_and_defaults_return_with_warning() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "terminal_color_scheme = 'unknown'\n").unwrap();
        let (settings, warnings) = AppSettings::load_or_recover(&path).unwrap();
        assert_eq!(settings, AppSettings::default());
        assert_eq!(warnings.len(), 1);
        assert!(!path.exists());
        assert!(fs::read_dir(directory.path()).unwrap().any(|entry| {
            entry.unwrap().file_name().to_string_lossy().starts_with("settings.toml.corrupt.")
        }));
    }

    #[test]
    fn rejects_unknown_terminal_scheme_and_out_of_range_dimensions() {
        let mut settings = AppSettings::default();
        settings.terminal_color_scheme = "not-a-scheme".into();
        assert!(settings.validate().is_err());
        settings.terminal_color_scheme = "follow".into();
        settings.sidebar_width = f32::INFINITY;
        assert!(settings.validate().is_err());
    }

    #[test]
    fn every_curated_palette_round_trips_with_the_correct_light_classification() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        for (palette, light) in [
            ("terminal-emerald", false),
            ("night-indigo", false),
            ("catppuccin-mocha", false),
            ("forest-night", false),
            ("graphite-red", false),
            ("carbon-black", false),
            ("dracula-purple", false),
            ("nord-frost", false),
            ("rose-moon", false),
            ("github-dark", false),
            ("warm-obsidian", false),
            ("emerald-mist", true),
            ("warm-paper", true),
            ("cream-green", true),
            ("apple-pure", true),
            ("nord-snow", true),
            ("rose-dawn", true),
        ] {
            assert_eq!(AppSettings::palette_is_light(palette), light);
            let settings = AppSettings {
                palette: palette.into(),
                theme: if light { "light" } else { "dark" }.into(),
                ..AppSettings::default()
            };
            settings.save(&path).unwrap();
            assert_eq!(AppSettings::load(&path).unwrap(), settings);
        }
    }

    #[test]
    fn invalid_palettes_fail_loading_and_cannot_replace_saved_settings() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "palette = 'unknown'\n").unwrap();
        assert!(matches!(
            AppSettings::load(&path),
            Err(CoreError::InvalidInput(_))
        ));
        AppSettings::default().save(&path).unwrap();
        let before = fs::read(&path).unwrap();
        let invalid = AppSettings {
            palette: "unknown".into(),
            ..AppSettings::default()
        };
        assert!(matches!(
            invalid.save(&path),
            Err(CoreError::InvalidInput(_))
        ));
        assert_eq!(fs::read(&path).unwrap(), before);
    }

    #[test]
    fn legacy_settings_receive_drawer_width_defaults_and_round_trip() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "theme = 'dark'\nsidebar_width = 260.0\n").unwrap();

        let mut settings = AppSettings::load(&path).unwrap();
        assert_eq!(settings.right_drawer_width, 308.0);
        assert_eq!(settings.right_preview_width, 468.0);

        settings.right_drawer_width = 512.0;
        settings.right_preview_width = 720.0;
        settings.save(&path).unwrap();
        assert_eq!(AppSettings::load(&path).unwrap(), settings);
    }

    #[test]
    fn legacy_settings_default_to_project_herdr_grouping() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        fs::write(&path, "theme = 'dark'\n").unwrap();

        let settings = AppSettings::load(&path).unwrap();
        assert_eq!(settings.herdr_group_mode, "project");
    }

    #[test]
    fn herdr_group_mode_round_trips_for_project_and_agent() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("settings.toml");
        for mode in ["project", "agent"] {
            let settings = AppSettings {
                herdr_group_mode: mode.into(),
                ..AppSettings::default()
            };
            settings.save(&path).unwrap();
            assert_eq!(AppSettings::load(&path).unwrap(), settings);
        }
    }

    #[test]
    fn invalid_herdr_group_mode_fails_validation() {
        let settings = AppSettings {
            herdr_group_mode: "unknown".into(),
            ..AppSettings::default()
        };
        assert!(matches!(settings.validate(), Err(CoreError::InvalidInput(_))));
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub data_dir: PathBuf,
}

impl AppPaths {
    pub fn resolve(override_dir: Option<&Path>) -> Result<Self> {
        let data_dir = if let Some(directory) = override_dir {
            if directory.as_os_str().is_empty() {
                return Err(CoreError::InvalidInput(
                    "data directory override cannot be empty".into(),
                ));
            }
            directory.to_path_buf()
        } else if let Some(directory) = std::env::var_os(DATA_DIR_ENV)
            .filter(|value| !value.is_empty())
            .or_else(|| {
                std::env::var_os(LEGACY_TERMDECK_DATA_DIR_ENV).filter(|value| !value.is_empty())
            })
            .or_else(|| std::env::var_os(LEGACY_V2_DATA_DIR_ENV).filter(|value| !value.is_empty()))
        {
            directory.into()
        } else {
            dirs::home_dir()
                .ok_or_else(|| {
                    CoreError::InvalidInput("cannot locate the user's home directory".into())
                })?
                .join(".clideck")
        };
        Ok(Self { data_dir })
    }

    pub fn database_path(&self) -> PathBuf {
        let primary = self.data_dir.join("clideck.db");
        if primary.exists() {
            return primary;
        }
        for legacy in ["termdeck.db", "cli-manager-v2.db"] {
            let candidate = self.data_dir.join(legacy);
            if candidate.exists() {
                return candidate;
            }
        }
        primary
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.toml")
    }

    pub fn backgrounds_dir(&self) -> PathBuf {
        self.data_dir.join("backgrounds")
    }

    pub fn history_dir(&self) -> PathBuf {
        self.data_dir.join("history")
    }

    pub fn clipboard_dir(&self) -> PathBuf {
        self.data_dir.join("clipboard")
    }

    pub fn snippets_path(&self) -> PathBuf {
        self.data_dir.join("snippets.json")
    }

    pub fn session_path(&self) -> PathBuf {
        self.data_dir.join("workspace_session.json")
    }
}
