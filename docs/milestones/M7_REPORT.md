# Milestone M7 Report — CliDeck Rebrand, Upstream-Craft UI Polish & Navigation Settings Center

**Date**: 2026-12-11  
**Author & Reviewer**: Antigravity  
**Status**: **ACCEPTED**

---

## 1. Scope & Completed Deliverables

1. **Brand Rename & Custom Multi-Resolution Icon (`CliDeck`)**
   - Renamed binary to **`clideck.exe`** (`crates/cm-app/Cargo.toml`), window title to **`CliDeck`**, default data directory to `~/.clideck` (`CLIDECK_DATA_DIR`, seamless fallback to `TERMDECK_DATA_DIR` / `CLI_MANAGER_V2_DATA_DIR` and existing `termdeck.db` / `cli-manager-v2.db`), and default backup filename to `clideck-backup.json`.
   - Created bespoke **`CliDeck`** icon suite: vector master (`assets/clideck.svg`), multi-resolution Windows icon (`assets/clideck.ico` — 16/24/32/48/64/128/256px, embedded into PE `RT_GROUP_ICON` ID `1` via pure-Rust zero-dep `crates/cm-app/build.rs`), and embedded 128px PNG (`assets/clideck-128.png`) rendered pixel-sharply in titlebar, Settings header, About card, and empty workspace via `gpui::img("brand/clideck.png")`.

2. **Upstream `CLI-Manager` Craft UI Polish**
   - **Minimal Seamless Titlebar (`crates/cm-app/src/ui/titlebar.rs`)**: 34px obsidian bar with ONLY the crisp `CliDeck` logo + brand wordmark on the left, spacious drag region, and native Win11 `WindowControlArea` Min/Max/Close controls on the right (removed redundant search bar and clutter).
   - **Clean Sidebar & Capsule Tree (`crates/cm-app/src/sidebar/mod.rs`)**: single-row `Projects` header with circular collapse/folder+ buttons and emerald capsule `+ 新建`; pure colorful 15.5px CLI brand SVGs directly on rows (removed bulky grey icon boxes); upstream emerald-bordered selected row capsule (`rounded(9px)` + `t.accent.opacity(0.42)`); clean bottom `Ctrl+P` + Settings strip.
   - **Floating Capsule-Tab Workspace (`crates/cm-app/src/workspace/mod.rs`)**: `rounded(12px)` floating terminal cards, seamless 42px pane headers without heavy divider lines, `rounded_full()` capsule tabs with glowing active accent borders, `+ 新建` capsule pill, floating sidebar reopen trigger when collapsed, and serene empty state centered on the `CliDeck` badge.
   - **Modal Focus & Titlebar Layering Fix (`crates/cm-app/src/ui/mod.rs`)**: placed modals/menus/dropdowns inside the `.track_focus(&self.focus)` workspace body below the 34px titlebar so pressing `Esc` reliably closes Settings even after clicking nav items or swatches, while keeping the titlebar natively interactive.

3. **2-Column Navigation Settings Center (`crates/cm-app/src/modals/settings_modal.rs`)**
   - Upgraded single-page Settings into a Linear/Raycast-inspired **860×656** 2-column Settings Center with left navigation rail (`206px`, grouped `基础设置` / `数据与信息`, colored Raycast icon tiles, 2.5px left accent bar):
     1. **外观与主题**: `深色 / 浅色` segmented control, **10 curated palettes** (6 dark: `终端翡翠` / `暗夜靛蓝` / `摩卡微光` / `森林暗夜` / `石墨绯红` / `极简碳黑`; 4 light: `翡翠薄雾` / `暖白纸笺` / `奶油森绿` / `极简纯白`) with instant global live preview, and **UI Font system dropdown** (dynamically populated from OS installed fonts via GPUI `window.text_system().all_font_names()`).
     2. **终端与启动**: `内置终端 / 外部终端` segmented control, **Default Shell dropdown**, **External Terminal dropdown**, **Terminal Monospace Font system dropdown**, **Terminal Font Size dropdown (`11.0–22.0 px`, 0.5px steps) + `- / +` steppers**, and a **live terminal typography preview card**. Zero manual text inputs!
     3. **工作区与快捷键**: Git branch switch, **Sidebar Width preset dropdown** (`230 / 260 / 290 / 330 px` with live preview), and grouped keyboard shortcut cheatsheet.
     4. **备份与关于**: JSON export/restore, local data directory + `"打开目录"` Explorer launcher, and `CliDeck v0.1.0` About card.
   - **Legacy DB Import UI Removed**: removed all in-app legacy `CLI-Manager` DB import controls from Settings and `Ctrl+P` Command Palette per user request, while retaining the tested `cm-core::import_v1` library for on-demand offline migration.

---

## 2. Independent Verification Results

| Check | Result |
| --- | --- |
| `cargo test --workspace` | **124 / 124 passed** (`cm-app` 28, `cm-core` 75, `cm-pty` 10, `cm-terminal` 10, doctest 1), **0 project warnings** |
| New Cargo dependencies | **0** (strictly within M0 lockfile) |
| `reference/CLI-Manager` `git status --short` | Clean (empty — strictly read-only) |
| Release binary | `target/release/clideck.exe` — **11,140,096 bytes (10.62 MiB)**, SHA-256 `c1a5f167b627fcc2ce7b5d681003408c4620a08b0ca6907a831338f2c94e8ada` |
| PE Subsystem & Architecture | PE32+ (`0x20b`), AMD64 (`0x8664`), `IMAGE_SUBSYSTEM_WINDOWS_GUI` (`2`) |
| Embedded Native Windows Icon (ID `1`) | Verified via `LoadLibraryExW` + `LoadImageW(1, IMAGE_ICON)` at 32×32 and 256×256 (`true`) |
| Native Titlebar Hit-Tests | `HTMINBUTTON = 8`, `HTMAXBUTTON = 9`, `HTCLOSE = 20` |
| Release Memory — Idle | **65.29 MiB** Working Set (Peak 65.29 MiB) |
| Release Memory — 3 Split ConPTY Panes | **78.07 MiB** Working Set (+12.78 MiB for 3 live PowerShell/ConPTY panes) |
| Release Memory — 5s Post-Close & Exit | **74.46 MiB** WS / **96.92 MiB** Private, **0** child PIDs, exit code **`0`**, **0** orphans |

---

## 3. Verified Showcase Screenshots (`docs/screenshots/`)

- `docs/screenshots/clideck-icon-preview.png` — Multi-resolution CliDeck icon sheet (256..16px on dark & light)
- `docs/screenshots/01-main-workspace.png` — Default `终端翡翠` workspace with emerald capsule selection & serene empty canvas
- `docs/screenshots/02-three-pane-split.png` — 3-pane floating split workspace with capsule tabs & live ConPTY terminals
- `docs/screenshots/03-command-palette.png` — Raycast-style `Ctrl+P` Command Palette (with theme toggle, zero legacy import clutter)
- `docs/screenshots/04-settings-appearance.png` — Navigation Settings Center: Appearance & 6 dark curated palettes + system UI font dropdown
- `docs/screenshots/05-settings-terminal.png` — Navigation Settings Center: Terminal dropdowns, size stepper & live typography preview
- `docs/screenshots/06-settings-light-preview.png` — Live light theme preview (`翡翠薄雾`) & 4 curated light palettes
- `docs/screenshots/07-settings-backup-about.png` — Backup, local data directory & `CliDeck v0.1.0` About page
