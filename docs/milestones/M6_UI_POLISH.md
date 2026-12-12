# Milestone M6 — Studio UI Visual Redesign & Beautification

**Status**: Ready for implementation by Codex (`t19`), reviewed and verified by Antigravity (`t18`).  
**Goal**: Elevate `CLI-Manager v2` from a functional programmer prototype to a flagship native GPU desktop UI inspired by the best visual craft of upstream `CLI-Manager` (`themes.css`, `project-tree.css`, `terminal-actions-panes.css`, `command-palette.png`, `homeIcons.tsx`) while strictly preserving v2's zero-bloat architecture (~10 MiB binary, ~70 MiB idle RAM, zero new crates, zero cut-list features).

---

## Hard Red Lines (DO NOT VIOLATE)
1. **Zero new Cargo dependencies** — GPUI `0.2.2` already includes `resvg`/`usvg`, `gpui::svg()`, `AssetSource`, `WindowControlArea`, `TitlebarOptions::appears_transparent`, and `shadow_lg()`.
2. **Never modify `reference/CLI-Manager`** — strictly read-only.
3. **Never re-introduce any cut-list features** — no session history, no providers/`cc-switch`, no MCP/Skills, no SSH, no Web/Tap, no desktop pets, no file tree, no Monaco editor, no token/cost analytics, no multi-tab Settings dialog.
4. **Preserve all existing keyboard shortcuts, IME support, drag-and-drop, ConPTY split/tab logic, and 100% backward compatibility** with existing `settings.toml` and `cli-manager-v2.db`.
5. **Zero compiler warnings** across our 4 workspace crates (`cm-core`, `cm-pty`, `cm-terminal`, `cm-app`).

---

## Deliverable Breakdown

### 1. Backward-Compatible Multi-Palette Settings (`crates/cm-core/src/settings.rs`)
- Keep `pub theme: String` (`"dark" | "light"`) unchanged for full backward compatibility.
- Add `pub palette: String` to `AppSettings` (default `"terminal-emerald"`). Because `AppSettings` has `#[serde(default)]`, existing `settings.toml` files without `palette` deserialize cleanly.
- Validate `palette` against the 6 curated palettes:
  - Dark: `"terminal-emerald"`, `"night-indigo"`, `"catppuccin-mocha"`, `"warm-obsidian"`
  - Light: `"emerald-mist"`, `"warm-paper"`
- Add a pure helper `AppSettings::palette_is_light(palette: &str) -> bool` (or similar) and unit tests verifying:
  - Old TOML containing only `theme = "light"` loads cleanly.
  - Invalid `palette` returns `CoreError::InvalidInput`.
  - Round-trip save/load preserves `palette`.

### 2. Semantic Theme System (`crates/cm-app/src/ui/theme.rs`)
Define a rich `Theme` struct with clear depth hierarchy across all 6 curated palettes (ported from `reference/CLI-Manager/src/styles/themes.css`):
- Tokens: `is_dark`, `stage` (deepest outer backdrop behind floating panes), `titlebar`, `sidebar`, `pane` (floating terminal card canvas), `pane_header` (tab header strip), `surface` (elevated cards/modals/controls), `surface_hover`, `input_bg`, `border`, `border_subtle`, `border_strong`, `text`, `text_secondary`, `muted`, `accent`, `accent_hover`, `accent_fg`, `accent_soft`, `selected`, `danger`, `danger_soft`, `green`, `green_soft`, `warning`.
- Also expose `PALETTES: &[PaletteSpec]` (id, zh label, is_dark, preview swatch hexes: `stage`, `sidebar`, `pane`, `accent`, `text`) for rendering the visual palette cards in Settings.
- `Theme::resolve(theme: &str, palette: &str) -> Self`:
  - If `theme == "light"` and `palette` is a dark palette (e.g., upgraded legacy `settings.toml` with `theme = "light"` and default `palette = "terminal-emerald"`), resolve to `"emerald-mist"`.
  - If `theme == "dark"` and `palette` is a light palette, resolve to `"terminal-emerald"`.
  - Otherwise resolve directly from `palette`.
- Curated hex targets:
  1. `terminal-emerald` (Default Dark): `stage #0a0c0e`, `titlebar #0d1012`, `sidebar #0f1316`, `pane #13181c`, `pane_header #161c21`, `surface #1a2127`, `surface_hover #222b33`, `input_bg #0c1013`, `border #232c34`, `border_subtle #1a2128`, `border_strong #313d48`, `text #e6edf3`, `text_secondary #b8c4ce`, `muted #7c8a96`, `accent #3dd68c`, `accent_hover #53e49e`, `accent_fg #071911`, `green #3dd68c`, `danger #f25e5e`, `warning #e5c453`.
  2. `night-indigo` (Tokyo Night): `stage #131520`, `titlebar #161926`, `sidebar #181b28`, `pane #1a1b26`, `pane_header #1f2335`, `surface #24283b`, `surface_hover #2d334c`, `input_bg #141724`, `border #323954`, `border_subtle #242940`, `border_strong #414868`, `text #c0caf5`, `text_secondary #a9b1d6`, `muted #7c89bd`, `accent #7aa2f7`, `accent_hover #89b4fa`, `accent_fg #0d1221`, `green #9ece6a`, `danger #f7768e`, `warning #e0af68`.
  3. `catppuccin-mocha`: `stage #13131d`, `titlebar #161622`, `sidebar #181825`, `pane #1e1e2e`, `pane_header #232336`, `surface #292a3d`, `surface_hover #313244`, `input_bg #151521`, `border #393b52`, `border_subtle #28293d`, `border_strong #45475a`, `text #cdd6f4`, `text_secondary #bac2de`, `muted #9399b2`, `accent #89b4fa`, `accent_hover #b4befe`, `accent_fg #11111b`, `green #a6e3a1`, `danger #f38ba8`, `warning #f9e2af`.
  4. `warm-obsidian`: `stage #11100f`, `titlebar #141311`, `sidebar #171614`, `pane #1b1a18`, `pane_header #211f1c`, `surface #272420`, `surface_hover #312d28`, `input_bg #131210`, `border #342f2a`, `border_subtle #25221e`, `border_strong #453f38`, `text #ece7e0`, `text_secondary #cfc7bd`, `muted #9b9389`, `accent #d97757`, `accent_hover #e48a6c`, `accent_fg #190e09`, `green #6bc28f`, `danger #e47b73`, `warning #d8b15f`.
  5. `emerald-mist` (Light): `stage #e8eeeb`, `titlebar #f2f6f4`, `sidebar #f6f9f7`, `pane #ffffff`, `pane_header #f7faf8`, `surface #f1f5f3`, `surface_hover #e4ece8`, `input_bg #ffffff`, `border #d4ded9`, `border_subtle #e3eae6`, `border_strong #bccbc4`, `text #18211d`, `text_secondary #3c4742`, `muted #64746d`, `accent #059669`, `accent_hover #047857`, `accent_fg #ffffff`, `green #059669`, `danger #dc2626`, `warning #b8842a`.
  6. `warm-paper` (Light): `stage #eceae4`, `titlebar #f5f3ee`, `sidebar #f7f5f1`, `pane #ffffff`, `pane_header #faf9f6`, `surface #f2efe9`, `surface_hover #e7e2d9`, `input_bg #ffffff`, `border #dad3c9`, `border_subtle #e7e1d8`, `border_strong #c4bbb0`, `text #2c2723`, `text_secondary #4f4842`, `muted #786f66`, `accent #c46a2d`, `accent_hover #ae5b23`, `accent_fg #ffffff`, `green #2f8f62`, `danger #c0323c`, `warning #b8842a`.

### 3. Embedded Vector SVG Icon System (`crates/cm-app/src/ui/icons.rs`)
- Implement `pub struct EmbeddedAssets;` with `gpui::AssetSource` and wire it via `Application::new().with_assets(ui::icons::EmbeddedAssets)` in `crates/cm-app/src/main.rs`.
- **CRITICAL GPUI 0.2.2 SVG RULES**:
  - `gpui::svg()` rasterizes SVGs with `resvg` and uses the **alpha channel** as a mask tinted by `.text_color(color)`.
  - Every SVG string MUST include explicit `xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"` (or `16`/`16` for window controls) and explicit `#000000` strokes/fills (you may use `fill-opacity="0.16"` for refined duotone depth!).
  - NEVER use `<text>` inside any SVG (so `usvg` never triggers slow system font DB scanning).
  - Always pass `.text_color(color)` explicitly on every `gpui::svg()` element via helper `icon(Icon, size, color)`.
- Provide crisp icons covering:
  - **UI icons**: `Folder`, `FolderOpen`, `FolderPlus`, `ChevronRight`, `ChevronDown`, `Plus`, `Search`, `X`, `Terminal`, `SplitHorizontal`, `SplitVertical`, `ExternalLink`, `Maximize`, `Minimize`, `Settings`, `Command`, `Pin`, `GitBranch`, `AlertTriangle`, `PanelLeftClose`, `PanelLeftOpen`, `Link`, `Check`, `Copy`, `Trash`, `Edit`, `RotateCw`, `FolderSearch`, `ArrowUp`, `ArrowDown`, `Move`, `Palette`.
  - **Window control icons** (crisp thin 1.3px strokes, 16×16 viewBox): `WinMinimize`, `WinMaximize`, `WinRestore`, `WinClose`.
  - **12 CLI Brand SVGs** (recognizable geometric marks with 3px safe inset on 24×24 viewBox):
    - `CliClaude` (radiating starburst)
    - `CliCodex` (hexagonal blossom knot)
    - `CliGemini` (4-point curved sparkle star)
    - `CliAgy` (orbital delta / rising A-arc)
    - `CliOpencode` (nested geometric code emblem)
    - `CliKimi` (crescent + spark)
    - `CliQwen` (geometric octagonal star)
    - `CliPi` (clean vector π glyph)
    - `CliCopilot` (visor/goggles silhouette)
    - `CliGrok` (slashed eclipse ring)
    - `CliDeepseek` (stylized wave/prism)
    - `CliShell` (rounded `>_` terminal mark)
  - Helper `cli_icon_for(cli_tool: &str) -> Icon` matching `cm_core::presets::find_preset`.
- Eliminate ALL raw Unicode placeholder glyphs (`▱`, `v`, `>`, `‹`, `◧`, `⬒`, `↗`, `□`, `▣`, `⚙`, `⌘P`, `⑂`, `◆`, `☑`, `☐`, `☰`) from UI chrome.
- Add unit tests verifying every `Icon` variant resolves in `EmbeddedAssets::load(...)`, starts with `<svg`, contains `viewBox`, and contains NO `<text` tag.

### 4. Custom Seamless Integrated Titlebar (`crates/cm-app/src/ui/titlebar.rs` + `main.rs`)
- In `main.rs`:
  - Update default initial window bounds to `1200.0 x 760.0` (`window_min_size: 800.0 x 500.0`).
  - Set `TitlebarOptions { title: Some("CLI-Manager v2".into()), appears_transparent: true, ..Default::default() }`.
- Render a sleek **36px integrated top bar** across the top of `AppView` (`bg(t.titlebar)`, `border_b_1().border_color(t.border_subtle)`):
  - **Left**: 20×20 rounded-md accent brand icon badge (`Terminal` SVG) + `"CLI-Manager"` (`12.5px` semibold) + subtle `"v2"` pill (`10px`, `t.accent`, `bg(t.accent_soft)`) + subtle divider + Sidebar toggle icon button (`PanelLeftClose` / `PanelLeftOpen`).
  - **Center**: flexible drag strips (`window_control_area(WindowControlArea::Drag)`) flanking a centered clickable Quick-Launch pill (`w(px(280.))`, `h(px(24.))`, `rounded(px(6.))`, `bg(t.input_bg)`, `border_1().border_color(t.border)`): `Search` SVG + `"搜索项目或命令…"` + right-aligned `Ctrl+P` keycap pill. Clicking opens `OpenPalette`.
  - **Right**: Settings icon button (`Settings` SVG) + subtle divider + 3 native-feel Windows 11 window control buttons (`w(px(44.)) h_full`, flex centered):
    - Minimize (`.window_control_area(WindowControlArea::Min)`)
    - Maximize/Restore (`.window_control_area(WindowControlArea::Max)`, toggling `WinRestore` vs `WinMaximize` via `window.is_maximized()`)
    - Close (`.window_control_area(WindowControlArea::Close)`, hover `bg(rgb(0xe81123))` + white icon)
    - **IMPORTANT**: Do NOT bind `.on_click` with `stop_propagation` on Min/Max/Close — GPUI `0.2.2`'s Windows backend handles `HTMINBUTTON`/`HTMAXBUTTON`/`HTCLOSE` natively including Snap Layouts and `WM_CLOSE`.

### 5. Redesigned Sidebar (`crates/cm-app/src/sidebar/mod.rs`)
- **Single-row header** (`px(12.) pt(10.) pb(8.)`):
  - Left: `"Projects"` (`13.5px`, `FontWeight::SEMIBOLD`, `text_color(t.accent)`) + muted count pill.
  - Right: `FolderPlus` 26×26 icon button (new group) + compact accent `+ 新建` pill button (`h(px(26.))`, `Plus` SVG + `"新建"`).
- **Icon-prefixed rounded search bar**:
  - Unified pill (`h(px(30.)) rounded(px(7.)) bg(t.input_bg) border_1() border_color(t.border)`), leading `Search` 13px SVG, inner borderless `TextInput`, trailing `X` SVG when non-empty.
- **Segmented filter bar**:
  - Recessed track (`p(px(2.)) rounded(px(7.)) bg(t.input_bg) border_1() border_color(t.border_subtle)`), 3 pills (`全部`, `运行中`, `置顶`) with subtle counts; active segment sits elevated (`bg(t.surface) border_1() border_color(t.border) text_color(t.text)` with accent count).
- **Compact `CLI-Manager`-style Project Tree**:
  - Group rows: `h(px(30.))`, `rounded(px(6.))`, transparent idle, hover `bg(t.surface_hover)`, `ChevronRight`/`ChevronDown` SVG + colored `Folder`/`FolderOpen` SVG + semibold label + optional `Link` SVG if bound path + muted count.
  - Subtle `1px` vertical indent guide lines (`t.border_subtle`) for nested depth > 0.
  - Project rows: `h(px(34.))`, `relative`, `rounded(px(6.))`, transparent idle, hover `bg(t.surface_hover)`:
    - Selected row: `bg(t.selected)` + crisp **2.5px left vertical accent bar** (`absolute left_0 top(px(6.)) bottom(px(6.)) w(px(2.5)) rounded_full bg(t.accent)`).
    - 22×22 rounded-md brand icon tile (`bg(accent.opacity(0.14))`) with crisp 14px CLI brand SVG in `accent`.
    - Clean single-line project name (`12.5px`, `text_ellipsis()`).
    - Compact right metadata cluster: optional subtle Git branch pill (`bg(t.green_soft) text_color(t.green)`, tiny `GitBranch` SVG + truncated branch), optional `Pin` SVG (`t.accent`), clickable emerald live dot (`w(px(7.)) h(px(7.)) rounded_full bg(t.green)`) if running, `AlertTriangle` SVG (`t.danger`) if path invalid.
  - Root drop zone: invisible idle (`h(px(24.))`, no cluttered text), lights up with accent border + `"拖放到根级"` only during `drag_over::<TreeDrag>`.
- **Clean compact footer**: single row with subtle `Command` SVG + `"快捷面板"` + `Ctrl+P` pill and `Settings` icon button.
- When `sidebar_hidden == true`, collapse cleanly (hide the sidebar entirely since the top titlebar already has the permanent `PanelLeftOpen` toggle button — freeing 100% horizontal space for terminals!).

### 6. Floating Rounded Pane Stage & Pill Tabs (`crates/cm-app/src/workspace/mod.rs` + `terminal_view.rs`)
- Workspace stage uses `bg(t.stage)` with `p(px(8.))` outer padding.
- Every leaf pane renders inside a **floating rounded card**:
  - `rounded(px(10.))`, `bg(t.pane)`, `border_1()`, `overflow_hidden()`.
  - Border color: `t.accent.opacity(0.55)` when focused (especially clear in multi-pane splits; subtle `t.border` when unfocused or single empty pane). Remove the crude 2px orange top strip!
- Split dividers: `8px` stage gap between floating rounded cards with a subtle centered grab pill (`2px × 28px` / `28px × 2px`, `rounded_full`, `bg(t.border)`, glows `t.accent` on hover).
- **38px Pane Header** (`bg(t.pane_header)`, `border_b_1().border_color(t.border_subtle)`, `px(px(8.))`, `gap(px(6.))`):
  - **Pill Tabs** (`h(px(26.))`, `px(px(9.))`, `rounded(px(7.))`, `gap(px(6.))`):
    - Active tab: `bg(t.surface)` + `border_1().border_color(t.border)` + `text_color(t.text)` + `FontWeight::MEDIUM`.
    - Inactive tab: transparent, `text_color(t.muted)`, hover `bg(t.surface_hover) text_color(t.text)`.
    - Contains: crisp 13px CLI brand SVG (`accent`), clean title, emerald running dot (`6px` circle), subtle `X` 11px close button (`18x18 rounded(px(4.))`).
  - **Right-side Pane Actions**:
    - Compact `+ 新建` pill button (`h(px(24.)) px(px(8.)) rounded(px(6.)) bg(t.surface) border_1() border_color(t.border)`).
    - 4 crisp `26x26` `rounded(px(6.))` SVG icon buttons (`SplitHorizontal`, `SplitVertical`, `ExternalLink`, `Maximize`/`Minimize`).
- **Terminal View Polish (`terminal_view.rs`)**:
  - Paint terminal background with `self.theme.pane` (matching the floating card seamlessly) and generous inner padding (`10px` left/top/bottom, `18px` right for scrollbar).
  - Focused cursor uses `self.theme.accent.opacity(0.78)` so the terminal caret harmonizes with the chosen theme palette!
  - Terminal right-click menu uses the refined floating menu styling with leading SVG icons (`Copy`, `Plus`/`Edit`, `Trash`, `RotateCw`, `ExternalLink`).
  - Exited status footer uses `bg(t.pane_header)`, `border_t_1().border_color(t.border_subtle)`, and crisp `RotateCw` + `X` buttons.
- **Refined Empty State**:
  - Inside a floating rounded card (`rounded(px(10.)) bg(t.pane) border_1() border_color(t.border)`):
  - 52×52 rounded-2xl emblem (`bg(t.surface) border_1() border_color(t.border)`) containing a 24px `Terminal` SVG in `t.accent`.
  - Clean `"无活跃终端"` heading (`16px`, semibold) + concise muted hint (`"双击左侧项目启动终端，或按 Ctrl+P 快速检索"`).
  - Primary emerald/accent CTA button (`+ 打开新终端` with subtle `Ctrl+Shift+T` badge) + minimal bottom shortcut strip with styled keycap pills.
- **Sleek 24px Bottom Status Bar**:
  - `bg(t.titlebar)`, `border_t_1().border_color(t.border_subtle)`, `px(px(12.))`, live emerald indicator dot when terminals active, count + active palette badge on left, concise split shortcuts on right.

### 7. Polished Modals, Raycast-Style Command Palette & Visual Palette Picker
- **Components (`ui/components/mod.rs` & `text_input.rs`)**:
  - Fix `ButtonStyle::Ghost` to use `gpui::transparent_black()` idle background (hover `t.surface_hover`), eliminating mismatched button rectangles.
  - Refine `Primary` (`t.accent` / `t.accent_fg`, hover `t.accent_hover`), `Secondary` (`t.surface` + `border_1().border_color(t.border)`, hover `t.surface_hover`), `Danger` (transparent/soft danger + `t.danger`, hover `t.danger_soft`).
  - Add reusable `icon_button`, `kbd` (keycap pill), and `toggle_switch` (sleek pill switch replacing `☑` / `☐`!) helpers.
  - Add `TextInput::new_borderless(...)` (transparent bg, no outer border, vertical centering) for icon-prefixed search boxes and the Command Palette search input.
  - Style regular `TextInput` with `rounded(px(7.))`, `bg(t.input_bg)`, `border_1().border_color(t.border)`, crisp focus border `t.accent`.
- **Modal Shell (`modals/mod.rs`)**:
  - Scrim `rgba(0x00000099)` (dark) / `rgba(0x0000004d)` (light), panel `rounded(px(12.)) bg(t.surface) border_1() border_color(t.border_strong) shadow_lg()`.
  - Clean header with `16px` semibold title, muted subtitle, crisp `X` SVG close button; subtle footer strip (`bg(t.pane_header)`).
- **Raycast-Style `Ctrl+P` Command Palette (`modals/palette_modal.rs`)**:
  - Render `Modal::Palette` with its own clean top-anchored frameless shell (`mt(px(72.))` from top, `w(px(600.))`, `rounded(px(12.))`, `bg(t.surface)`, `border_1().border_color(t.border_strong)`, `shadow_lg()`).
  - Top search row: `h(px(48.))`, `px(px(14.))`, `border_b_1().border_color(t.border_subtle)`, leading `Search` 16px SVG (`t.accent`), borderless `palette_search`, trailing `ESC` keycap.
  - Section headers (`"项目"` and `"快捷操作"`), single-line sleek rows (`h(px(40.))`, `rounded(px(7.))`, 24×24 brand/action SVG icon tile, crisp title + subtle group pill, right-aligned CLI label or shortcut keycap; selected row gets `bg(t.selected)` + 2.5px left accent bar!).
  - Compact bottom legend bar (`bg(t.pane_header)`): `↑ ↓ 导航 · Enter 打开 · Shift+Enter 外部终端`.
- **Single-Page Settings Modal with Live Palette Swatch Grid (`modals/settings_modal.rs`)**:
  - Add **"外观配色"** 3×2 visual swatch grid displaying all 6 palettes with miniature UI preview bars (`stage`, `sidebar`, `pane`, `accent`) and a `Check` badge on the active card.
  - **Live preview**: clicking any swatch immediately previews the theme across `AppView` (including updating `search`, `palette_search`, and active `TerminalView` themes); canceling / Esc reverts cleanly to the previously saved `self.state.settings`; clicking `"保存设置"` persists to `settings.toml`!
  - Replace `☑ 显示 Git 分支` button with a sleek toggle row (`toggle_switch`).
  - Wrap Data Migration & Backup (`cli-manager.db` import + JSON backup/restore) in a clean recessed card (`rounded(px(8.)) bg(t.pane_header) border_1() border_color(t.border_subtle) p(px(12.))`).
- **Project / Group Modals (`project_modal.rs`, `group_modal.rs`)**:
  - Clean 2-column grouping where sensible, styled `toggle_switch` for `"继承分组路径"`, sleek colored circular swatch dots (replacing `●`/`○` text characters!) in `color_picker`, recessed monospace-styled startup command preview box with `Terminal` SVG.
- **Context Menus & Dropdowns (`sidebar/mod.rs`, `modals/mod.rs`)**:
  - Rounded floating surface (`rounded(px(9.))`), leading 13px SVG icons per action, subtle `1px` dividers between groups, refined hover states, soft red danger hover on Delete.

---

## Verification & Acceptance Criteria
1. `cargo test --workspace` — **100% passing**, **0 warnings** in our 4 crates (including new tests for `palette` validation/backward compatibility, `Theme::resolve`, and `EmbeddedAssets` SVG integrity).
2. `cargo build --release -p cm-app` — succeeds cleanly, binary remains ~10–11 MiB and Windows GUI subsystem (`IMAGE_SUBSYSTEM_WINDOWS_GUI`).
3. No new external crates added in `Cargo.toml` / `Cargo.lock`.
4. `reference/CLI-Manager` remains untouched (`git status --short` empty).
5. Real Release desktop visual verification (captured & reviewed by Antigravity):
   - Empty main workspace (dark `terminal-emerald` default — zero white OS titlebar!)
   - 3-pane split terminal with ANSI colors & Chinese text inside floating rounded pane cards
   - `Ctrl+P` Raycast-style command palette
   - Single-page Settings modal showing the 6 visual palette swatches
   - Project modal & alternate palette showcase (e.g. `night-indigo` or `emerald-mist` light mode!)
6. Real Release memory benchmark (`target/m5-release-bench.py`) confirms no regression (~70–95 MiB WS, 0 orphans on exit).
7. Write completion report at `docs/milestones/M6_REPORT.md`.
