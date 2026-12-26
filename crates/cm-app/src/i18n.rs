//! Zero-dependency, zero-allocation static localization for CliDeck.
//!
//! Supports Simplified Chinese (`zh-CN`), English (`en`), Traditional Chinese (`zh-TW`),
//! and Japanese (`ja`) with instant runtime switching via an atomic active locale.

use std::borrow::Cow;
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Locale {
    ZhCn = 0,
    En = 1,
    ZhTw = 2,
    Ja = 3,
}

static ACTIVE_LOCALE: AtomicU8 = AtomicU8::new(0);

impl Locale {
    pub fn from_code(code: &str) -> Self {
        match code {
            "en" => Self::En,
            "zh-TW" => Self::ZhTw,
            "ja" => Self::Ja,
            _ => Self::ZhCn,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::En => "en",
            Self::ZhTw => "zh-TW",
            Self::Ja => "ja",
        }
    }

    pub fn native_label(self) -> &'static str {
        match self {
            Self::ZhCn => "简体中文",
            Self::En => "English",
            Self::ZhTw => "繁體中文",
            Self::Ja => "日本語",
        }
    }

    pub const ALL: [Self; 4] = [Self::ZhCn, Self::En, Self::ZhTw, Self::Ja];
}

pub fn set_locale(code: &str) {
    ACTIVE_LOCALE.store(Locale::from_code(code) as u8, Ordering::Relaxed);
}

#[inline]
pub fn current_locale() -> Locale {
    match ACTIVE_LOCALE.load(Ordering::Relaxed) {
        1 => Locale::En,
        2 => Locale::ZhTw,
        3 => Locale::Ja,
        _ => Locale::ZhCn,
    }
}

/// Translate a Simplified Chinese source string into the active locale.
/// Returns a static `&'static str` with zero heap allocations.
pub fn tr(zh: &'static str) -> &'static str {
    let locale = current_locale();
    if locale == Locale::ZhCn {
        return zh;
    }
    lookup(locale, zh).unwrap_or(zh)
}

/// Translate any string slice without allocating when unchanged or matched in the table.
pub fn tr_cow<'a>(zh: &'a str) -> Cow<'a, str> {
    let locale = current_locale();
    if locale == Locale::ZhCn {
        return Cow::Borrowed(zh);
    }
    match lookup(locale, zh) {
        Some(translated) => Cow::Borrowed(translated),
        None => Cow::Borrowed(zh),
    }
}

/// Translate a `SharedString` using static dictionary lookup without unnecessary copies.
pub fn tr_shared(value: gpui::SharedString) -> gpui::SharedString {
    let locale = current_locale();
    if locale == Locale::ZhCn {
        return value;
    }
    match lookup(locale, value.as_ref()) {
        Some(translated) => gpui::SharedString::from(translated),
        None => value,
    }
}

fn lookup(locale: Locale, zh: &str) -> Option<&'static str> {
    let entry: (&str, &str, &str) = match zh {
        // ── Sidebar & Projects ──
        "项目" => ("Projects", "專案", "プロジェクト"),
        "全部" => ("All", "全部", "すべて"),
        "置顶" => ("Pinned", "釘選", "ピン留め"),
        "运行中" => ("Running", "執行中", "実行中"),
        "搜索项目…" => ("Search projects…", "搜尋專案…", "プロジェクトを検索…"),
        "清空搜索" => ("Clear search", "清除搜尋", "検索をクリア"),
        "新建分组 (Ctrl+Shift+N)" => ("New Group (Ctrl+Shift+N)", "新增群組 (Ctrl+Shift+N)", "新規グループ (Ctrl+Shift+N)"),
        "新建项目 (Ctrl+N)" => ("New Project (Ctrl+N)", "新增專案 (Ctrl+N)", "新規プロジェクト (Ctrl+N)"),
        "没有匹配的项目" => ("No matching projects", "沒有相符的專案", "一致するプロジェクトがありません"),
        "点击上方“+”添加第一个项目。" => ("Click '+' above to add your first project.", "點擊上方「+」新增第一個專案。", "上の「+」をクリックして最初のプロジェクトを追加してください。"),
        "拖放到根级" => ("Drop to root", "拖放到根層級", "ルートへドロップ"),
        "收起侧边栏 (Ctrl+B)" => ("Hide Sidebar (Ctrl+B)", "收合側邊欄 (Ctrl+B)", "サイドバーを隠す (Ctrl+B)"),
        "展开侧边栏 (Ctrl+B)" => ("Show Sidebar (Ctrl+B)", "展開側邊欄 (Ctrl+B)", "サイドバーを表示 (Ctrl+B)"),
        "命令面板" => ("Command Palette", "命令面板", "コマンドパレット"),
        "快捷面板 (Ctrl+P)" => ("Command Palette (Ctrl+P)", "快速面板 (Ctrl+P)", "コマンドパレット (Ctrl+P)"),
        "常用指令与 Prompt 片段库 (Ctrl+Shift+P)" => ("Prompt Snippets (Ctrl+Shift+P)", "常用指令與 Prompt 片段庫 (Ctrl+Shift+P)", "プロンプト集 (Ctrl+Shift+P)"),
        "设置 (Ctrl+,)" => ("Settings (Ctrl+,)", "設定 (Ctrl+,)", "設定 (Ctrl+,)"),
        "设置" => ("Settings", "設定", "設定"),
        "切换到浅色主题" => ("Switch to Light Theme", "切換到淺色主題", "ライトテーマに切替"),
        "切换到深色主题" => ("Switch to Dark Theme", "切換到深色主題", "ダークテーマに切替"),
        "切换到浅色模式" => ("Switch to Light Mode", "切換到淺色模式", "ライトモードに切替"),
        "切换到深色模式" => ("Switch to Dark Mode", "切換到深色模式", "ダークモードに切替"),
        "左右拖动调整宽度 · 双击恢复默认" => ("Drag horizontally to resize · Double-click to reset", "左右拖動調整寬度 · 雙擊恢復預設", "左右ドラッグで幅調整・ダブルクリックで初期化"),
        "上下拖动调整高度 · 双击恢复默认" => ("Drag vertically to resize · Double-click to reset", "上下拖動調整高度 · 雙擊恢復預設", "上下ドラッグで高さ調整・ダブルクリックで初期化"),
        "刷新 Herdr 会话列表" => ("Refresh Herdr sessions", "重新整理 Herdr 工作階段列表", "Herdr セッションを更新"),
        "Herdr 活跃会话" => ("Herdr Sessions", "Herdr 活躍工作階段", "Herdr セッション"),
        "按项目" => ("By Project", "按專案", "プロジェクト別"),
        "按智能体" => ("By Agent", "按智慧體", "エージェント別"),
        "按项目分类" => ("Group by Project", "按專案分類", "プロジェクト別に分類"),
        "按智能体分类" => ("Group by Agent", "按智慧體分類", "エージェント別に分類"),
        "切换 Herdr 会话分类方式" => (
            "Switch Herdr session grouping",
            "切換 Herdr 工作階段分類方式",
            "Herdr セッション分類を切替",
        ),
        "当前：按项目分类 · 点击切换" => (
            "Grouping: By Project · Click to switch",
            "目前：按專案分類 · 點擊切換",
            "現在：プロジェクト別 · クリックで切替",
        ),
        "当前：按智能体分类 · 点击切换" => (
            "Grouping: By Agent · Click to switch",
            "目前：按智慧體分類 · 點擊切換",
            "現在：エージェント別 · クリックで切替",
        ),
        "按项目分组显示 Herdr 会话" => (
            "Group Herdr sessions by project",
            "按專案分組顯示 Herdr 工作階段",
            "プロジェクト別に Herdr セッションを分類",
        ),
        "按智能体分组显示 Herdr 会话" => (
            "Group Herdr sessions by agent",
            "按智慧體分組顯示 Herdr 工作階段",
            "エージェント別に Herdr セッションを分類",
        ),
        "未分类项目" => ("Unassigned", "未分類專案", "未分類プロジェクト"),
        "目录" => ("Directory", "目錄", "ディレクトリ"),
        "状态" => ("Status", "狀態", "状態"),
        "左键接入 · 右键管理/终止" => (
            "Left-click to attach · right-click to manage/terminate",
            "左鍵接入 · 右鍵管理/終止",
            "左クリックで接続 · 右クリックで管理/終了",
        ),

        // ── Sidebar Context Menus ──
        "在内置终端启动" => ("Open in Embedded Terminal", "在內建終端機啟動", "内蔵ターミナルで開く"),
        "在右侧分屏中打开" => ("Open in Right Split", "在右側分割畫面開啟", "右分割で開く"),
        "以 Herdr 编排模式启动" => ("Launch with Herdr Orchestration", "以 Herdr 編排模式啟動", "Herdr 連携モードで起動"),
        "在外部终端打开" => ("Open in External Terminal", "在外部終端機開啟", "外部ターミナルで開く"),
        "在资源管理器打开" | "在资源管理器中打开" => ("Reveal in Explorer", "在檔案總管中開啟", "エクスプローラーで開く"),
        "取消置顶" => ("Unpin", "取消釘選", "ピン留め解除"),
        "置顶项目" => ("Pin Project", "釘選專案", "プロジェクトをピン留め"),
        "编辑项目" => ("Edit Project", "編輯專案", "プロジェクトを編集"),
        "克隆项目" => ("Clone Project", "複製專案", "プロジェクトを複製"),
        "移动到分组…" => ("Move to Group…", "移動到群組…", "グループへ移動…"),
        "移动到分组" => ("Move to Group", "移動到群組", "グループへ移動"),
        "复制路径" => ("Copy Path", "複製路徑", "パスをコピー"),
        "复制启动命令" => ("Copy Launch Command", "複製啟動命令", "起動コマンドをコピー"),
        "从运行中列表移除" => ("Remove from Running", "從執行中列表移除", "実行中一覧から削除"),
        "删除项目…" => ("Delete Project…", "刪除專案…", "プロジェクトを削除…"),
        "新建子项目" => ("New Sub-project", "新增子專案", "サブプロジェクト作成"),
        "新建子分组" => ("New Sub-group", "新增子群組", "サブグループ作成"),
        "在内置终端打开全部项目" => ("Open All in Embedded Terminal", "在內建終端機開啟全部專案", "すべて内蔵ターミナルで開く"),
        "在外部终端打开全部项目" => ("Open All in External Terminal", "在外部終端機開啟全部專案", "すべて外部ターミナルで開く"),
        "编辑分组" => ("Edit Group", "編輯群組", "グループを編集"),
        "删除分组…" => ("Delete Group…", "刪除群組…", "グループを削除…"),
        "接入到标签页" => ("Attach to Tab", "接入到分頁", "タブにアタッチ"),
        "在右侧分屏中接入" => ("Attach in Right Split", "在右側分割畫面接入", "右分割でアタッチ"),
        "打开所在目录" => ("Open Folder", "開啟所在目錄", "フォルダを開く"),
        "终止 Herdr 进程 (hc kill)" => ("Terminate Herdr Process (hc kill)", "終止 Herdr 處理程序 (hc kill)", "Herdr プロセス終了 (hc kill)"),

        // ── Welcome Screen & Workspace Tabs / Panes ──
        "新建终端标签 (Ctrl+Shift+T)" => ("New Terminal Tab (Ctrl+Shift+T)", "新增終端機分頁 (Ctrl+Shift+T)", "新規ターミナルタブ (Ctrl+Shift+T)"),
        "新建终端标签" => ("New Terminal Tab", "新增終端機分頁", "新規ターミナルタブ"),
        "按 Ctrl+Shift+T 新建终端，或从左侧项目列表双击启动" => (
            "Press Ctrl+Shift+T to open a terminal, or double-click a project on the left",
            "按 Ctrl+Shift+T 新增終端機，或從左側專案列表雙擊啟動",
            "Ctrl+Shift+T でターミナルを開くか、左のプロジェクトをダブルクリック",
        ),
        "打开终端" => ("Open Terminal", "開啟終端機", "ターミナルを開く"),
        "新建项目" => ("New Project", "新增專案", "新規プロジェクト"),
        "Prompt 片段库" => ("Prompt Snippets", "Prompt 片段庫", "プロンプト集"),
        "清除上次工作区记录" => ("Clear saved workspace snapshot", "清除上次工作區記錄", "前回のワークスペース履歴をクリア"),
        "终端" => ("Terminal", "終端機", "ターミナル"),
        "窗格操作" => ("Pane Actions", "窗格操作", "ペイン操作"),
        "更多窗格操作" => ("More Pane Actions", "更多窗格操作", "その他のペイン操作"),
        "关闭工作区" => ("Close Workspace", "關閉工作區", "ワークスペースを閉じる"),
        "关闭此窗格" => ("Close Pane", "關閉此窗格", "このペインを閉じる"),
        "断开视图（后台保活）" => ("Detach View (Keep Running)", "斷開檢視（背景保活）", "ビューを切断（バックグラウンド維持）"),
        "断开视图" => ("Detach View", "斷開檢視", "ビューを切断"),
        "最大化此窗格" => ("Maximize Pane", "最大化此窗格", "ペインを最大化"),
        "还原分屏布局" => ("Restore Split Layout", "還原分割版面", "分割レイアウトを復元"),
        "向左分屏" => ("Split Left", "向左分割", "左へ分割"),
        "向右分屏" => ("Split Right", "向右分割", "右へ分割"),
        "向上分屏" => ("Split Up", "向上分割", "上へ分割"),
        "向下分屏" => ("Split Down", "向下分割", "下へ分割"),
        "向右拆分为分屏" => ("Split Right", "向右拆分為分割畫面", "右に分割"),
        "向下拆分为分屏" => ("Split Down", "向下拆分為分割畫面", "下に分割"),
        "向右新建 Herdr 互通分屏" => ("New Herdr Split Right", "向右新增 Herdr 互通分割", "右に Herdr 連携分割"),
        "向下新建 Herdr 互通分屏" => ("New Herdr Split Down", "向下新增 Herdr 互通分割", "下に Herdr 連携分割"),
        "拆出为独立标签" => ("Detach to Standalone Tab", "拆出為獨立分頁", "独立タブへ切り離す"),
        "还原全部分屏为独立标签" => ("Unsplit All to Tabs", "還原全部分割為獨立分頁", "全分割を独立タブへ戻す"),
        "合并到此窗格" => ("Merge into This Pane", "合併到此窗格", "このペインへ統合"),
        "合并到相邻窗格" => ("Merge into Neighbor", "合併到相鄰窗格", "隣接ペインへ統合"),
        "将已有运行中标签拆分为分屏" => ("Split Existing Tab", "將已有執行中分頁拆分為分割", "既存タブを分割へ移動"),
        "重新连接 Herdr 视图" => ("Reconnect Herdr View", "重新連線 Herdr 檢視", "Herdr ビューを再接続"),
        "重新启动终端" => ("Restart Terminal", "重新啟動終端機", "ターミナルを再起動"),
        "重置终端状态" => ("Reset Terminal State", "重設終端機狀態", "ターミナル状態をリセット"),
        "已重置终端状态" => ("Terminal state reset", "已重設終端機狀態", "ターミナル状態をリセットしました"),
        "重新启动" => ("Restart", "重新啟動", "再起動"),
        "清屏" => ("Clear Screen", "清除畫面", "画面をクリア"),
        "查找选中内容" => ("Find Selected Text", "尋找選取內容", "選択したテキストを検索"),
        "导出终端输出" => ("Export Terminal Output", "匯出終端機輸出", "ターミナル出力をエクスポート"),
        "同步输入" => ("Broadcast Input", "同步輸入", "入力を同期"),
        "同步输入到所有分屏" => (
            "Broadcast Input to All Splits",
            "同步輸入至所有分割窗格",
            "すべての分割ペインに入力を同期",
        ),
        "关闭同步输入" => ("Turn Off Broadcast Input", "關閉同步輸入", "入力の同期をオフ"),
        "已开启多窗格同步输入" => (
            "Split pane broadcast input enabled",
            "已開啟多窗格同步輸入",
            "分割ペインへの入力同期を有効にしました",
        ),
        "已关闭多窗格同步输入" => (
            "Split pane broadcast input disabled",
            "已關閉多窗格同步輸入",
            "分割ペインへの入力同期を無効にしました",
        ),
        "已导出终端日志：{filename}（路径已复制）" => (
            "Terminal log exported: {filename} (path copied)",
            "已匯出終端機記錄：{filename}（路徑已複製）",
            "ターミナルログをエクスポートしました：{filename}（パスをコピー済み）",
        ),
        "终端会话不可用" => ("Terminal session is unavailable", "終端機工作階段無法使用", "ターミナルセッションを利用できません"),
        "无法创建终端日志文件" => ("Could not create the terminal log file", "無法建立終端機記錄檔", "ターミナルログファイルを作成できませんでした"),
        "复制工作目录" => ("Copy Working Directory", "複製工作目錄", "作業ディレクトリをコピー"),
        "查找输出 (Ctrl+Shift+F)" => ("Find in Terminal (Ctrl+Shift+F)", "尋找輸出 (Ctrl+Shift+F)", "出力を検索 (Ctrl+Shift+F)"),
        "当前终端操作…" => ("Terminal Actions…", "目前終端機操作…", "ターミナル操作…"),
        "查找终端输出…" => ("Find in terminal…", "尋找終端機輸出…", "ターミナル出力を検索…"),
        "查找终端输出" => ("Find in Terminal", "尋找終端機輸出", "ターミナル出力を検索"),
        "查找当前终端输出" => ("Find in Current Terminal", "尋找目前終端機輸出", "現在のターミナル出力を検索"),
        "上一处" => ("Previous Match", "上一個結果", "前の一致"),
        "下一处" => ("Next Match", "下一個結果", "次の一致"),
        "关闭查找 (Esc)" => ("Close Find (Esc)", "關閉尋找 (Esc)", "検索を閉じる (Esc)"),
        "关闭当前标签" => ("Close Current Tab", "關閉目前分頁", "現在のタブを閉じる"),
        "关闭终端" => ("Close Terminal", "關閉終端機", "ターミナルを閉じる"),
        "确认关闭此终端标签？" => ("Close this terminal tab?", "確認關閉此終端機分頁？", "このターミナルタブを閉じますか？"),
        "确认关闭此分屏终端？" => ("Close this split pane?", "確認關閉此分割終端機？", "この分割ペインを閉じますか？"),
        "关闭" => ("Close", "關閉", "閉じる"),
        "取消" => ("Cancel", "取消", "キャンセル"),
        "确定" => ("OK", "確定", "OK"),
        "确认删除" => ("Delete", "確認刪除", "削除する"),
        "已将此分屏还原为独立标签" => ("Detached pane to standalone tab", "已將此分割還原為獨立分頁", "ペインを独立タブへ分離しました"),

        // ── Status Bar & Right Drawer ──
        "就绪" => ("Ready", "就緒", "準備完了"),
        "智能体运行中" => ("Agent running", "智慧體執行中", "エージェント実行中"),
        "活跃智能体会话" => ("Active agent sessions", "活躍智慧體工作階段", "アクティブなエージェント"),
        "子代理" => ("Subagents", "子代理", "サブエージェント"),
        "当前暂无活跃子代理" => ("No active subagents", "目前暫無活躍子代理", "アクティブなサブエージェントはありません"),
        "Herdr 活跃" => ("Herdr Active", "Herdr 活躍", "Herdr 稼働中"),
        "Herdr 运行中" => ("Herdr Running", "Herdr 執行中", "Herdr 実行中"),
        "Herdr 等待确认" => ("Herdr Waiting", "Herdr 等待確認", "Herdr 確認待ち"),
        "Herdr 执行异常" => ("Herdr Error", "Herdr 執行異常", "Herdr エラー"),
        "时间轴" => ("Timeline", "時間軸", "タイムライン"),
        "文件" => ("Files", "檔案", "ファイル"),
        "实时时间轴" => ("Live Timeline", "即時時間軸", "ライブタイムライン"),
        "近期历史" => ("Recent History", "近期歷史", "最近の履歴"),
        "读取中…" => ("Loading…", "讀取中…", "読込中…"),
        "提问" => ("Prompts", "提問", "プロンプト"),
        "打开" => ("Open", "開啟", "開く"),
        "默认 Shell" => ("Default Shell", "預設 Shell", "既定 Shell"),
        "文本" => ("Text", "文字", "テキスト"),
        "无法读取" => ("Unreadable", "無法讀取", "読取不可"),
        "说明 · NOTE" => ("NOTE", "說明 · NOTE", "補足 · NOTE"),
        "技巧 · TIP" => ("TIP", "技巧 · TIP", "ヒント · TIP"),
        "重要 · IMPORTANT" => ("IMPORTANT", "重要 · IMPORTANT", "重要 · IMPORTANT"),
        "注意 · WARNING" => ("WARNING", "注意 · WARNING", "警告 · WARNING"),
        "警示 · CAUTION" => ("CAUTION", "警示 · CAUTION", "注意 · CAUTION"),
        "实时记录本次会话提问与工具节点；点击顶部「近期历史」可按需读取历史提问" => (
            "Tracks live prompts and tool events; click Recent History to load past sessions on demand",
            "即時記錄本次工作階段提問與工具節點；點擊頂部「近期歷史」可按需讀取歷史提問",
            "現在のプロンプトとツール履歴を記録。「最近の履歴」から過去ログも読込可能",
        ),
        "刷新历史" => ("Refresh History", "重新整理歷史", "履歴を更新"),
        "释放历史列表内存" => ("Release History Cache", "釋放歷史列表記憶體", "履歴キャッシュを解放"),
        "未加载到历史记录" => ("No history loaded", "未載入歷史記錄", "履歴が読み込まれていません"),
        "正在按需读取会话尾部 3MB 日志…" => ("Loading last 3MB of session log…", "正在按需讀取工作階段尾部 3MB 日誌…", "セッション末尾 3MB を読み込み中…"),
        "尾部 3MB" => ("Tail 3MB", "尾部 3MB", "末尾 3MB"),
        "复制提问" => ("Copy Prompt", "複製提問", "プロンプトをコピー"),
        "刷新目录" => ("Refresh Folder", "重新整理目錄", "フォルダを更新"),
        "打开目录" => ("Open Folder", "開啟目錄", "フォルダを開く"),
        "打开当前目录" => ("Open Current Folder", "開啟目前目錄", "現在のフォルダを開く"),
        "收起时间轴" => ("Close Timeline", "收合時間軸", "タイムラインを閉じる"),
        "收起文件面板" => ("Close Files Panel", "收合檔案面板", "ファイルパネルを閉じる"),
        "收起右侧面板" => ("Close Right Drawer", "收合右側面板", "右パネルを閉じる"),
        "收起工作区面板" => ("Close Drawer", "收合工作區面板", "パネルを閉じる"),
        "会话素材" => ("Session Media", "工作階段素材", "セッション素材"),
        "项目文件与预览" => ("Project Files & Preview", "專案檔案與預覽", "プロジェクトファイルとプレビュー"),
        "文件与会话素材" => ("Files & Session Media", "檔案與工作階段素材", "ファイルとセッション素材"),
        "此目录暂无文件" => ("No files in this directory", "此目錄暫無檔案", "このフォルダにファイルはありません"),
        "当前终端未设置工作目录" => ("No working directory set for current terminal", "目前終端機未設定工作目錄", "作業ディレクトリが設定されていません"),
        "当前目录未设置" => ("Directory not set", "目前目錄未設定", "ディレクトリ未設定"),
        "插入路径到当前终端" => ("Insert path into terminal", "插入路徑到目前終端機", "パスをターミナルへ挿入"),
        "@插入" => ("@Insert", "@插入", "@挿入"),
        "插入终端" => ("Insert", "插入終端機", "挿入"),
        "重新插入当前终端" => ("Re-insert into terminal", "重新插入目前終端機", "ターミナルへ再挿入"),
        "复制图片" => ("Copy Image", "複製圖片", "画像をコピー"),
        "已复制图片到剪贴板" => ("Copied image to clipboard", "已複製圖片到剪貼簿", "画像をクリップボードにコピーしました"),
        "已复制图片路径" => ("Copied image path", "已複製圖片路徑", "画像パスをコピーしました"),
        "已复制路径" => ("Copied path", "已複製路徑", "パスをコピーしました"),
        "已复制当前路径" => ("Copied current path", "已複製目前路徑", "現在のパスをコピーしました"),
        "已复制当前目录路径" => ("Copied current directory path", "已複製目前目錄路徑", "現在のディレクトリをコピーしました"),
        "已复制工作目录" => ("Copied working directory", "已複製工作目錄", "作業ディレクトリをコピーしました"),
        "已复制启动命令" => ("Copied launch command", "已複製啟動命令", "起動コマンドをコピーしました"),
        "已复制全文" => ("Copied full text", "已複製全文", "全文をコピーしました"),
        "已复制代码" => ("Copied code", "已複製程式碼", "コードをコピーしました"),
        "已复制到剪贴板" => ("Copied to clipboard", "已複製到剪貼簿", "クリップボードにコピーしました"),
        "已复制历史提问" => ("Copied prompt from history", "已複製歷史提問", "履歴のプロンプトをコピーしました"),
        "已插入路径到当前终端" => ("Inserted path into terminal", "已插入路徑到目前終端機", "パスをターミナルへ挿入しました"),
        "打开位置" => ("Reveal in Explorer", "開啟位置", "場所を開く"),
        "使用系统默认程序打开" => ("Open with System Default", "使用系統預設程式開啟", "既定のアプリで開く"),
        "已使用系统默认程序打开" => ("Opened with system default app", "已使用系統預設程式開啟", "既定のアプリで開きました"),
        "在大窗口中展开预览" => ("Pop out Preview Modal", "在大視窗中展開預覽", "大きいモーダルでプレビュー"),
        "收回右侧栏边看边聊" => ("Dock Preview in Right Drawer", "收回右側欄邊看邊聊", "右パネルへ戻して表示"),
        "← 返回列表" => ("← Back to List", "← 返回列表", "← 一覧へ戻る"),
        "返回" => ("Back", "返回", "戻る"),
        "预览" => ("Preview", "預覽", "プレビュー"),
        "源码" => ("Source", "原始碼", "ソース"),
        "复制全文" => ("Copy All", "複製全文", "全文コピー"),
        "复制" => ("Copy", "複製", "コピー"),
        "粘贴" => ("Paste", "貼上", "貼り付け"),
        "全选输出" => ("Select All", "全選輸出", "すべて選択"),
        "关闭预览 (Esc)" => ("Close Preview (Esc)", "關閉預覽 (Esc)", "プレビューを閉じる (Esc)"),
        "上一张" => ("Previous Image", "上一張", "前の画像"),
        "下一张" => ("Next Image", "下一張", "次の画像"),
        "上一篇" => ("Previous Doc", "上一篇", "前の文書"),
        "下一篇" => ("Next Doc", "下一篇", "次の文書"),
        "此文件不适合内置预览" => ("This file cannot be previewed inline", "此檔案不適合內建預覽", "このファイルは内蔵プレビュー非対応です"),
        "无法预览此文件" => ("Unable to preview this file", "無法預覽此檔案", "プレビューできません"),
        "文件超过 512 KiB，当前仅显示开头部分" => ("File exceeds 512 KiB; showing the beginning only", "檔案超過 512 KiB，目前僅顯示開頭部分", "512 KiB を超えるため先頭のみ表示しています"),

        // ── Agent Statuses ──
        "思考中" => ("Thinking", "思考中", "思考中"),
        "待确认" => ("Needs Approval", "待確認", "確認待ち"),
        "等待确认" => ("Waiting Approval", "等待確認", "確認待ち"),
        "等待人工确认" => ("Waiting for human approval", "等待人工確認", "承認待ち"),
        "完成" => ("Done", "完成", "完了"),
        "已完成" => ("Completed", "已完成", "完了"),
        "本轮已完成" => ("Turn completed", "本輪已完成", "ターン完了"),
        "回合完成" => ("Turn Complete", "回合完成", "ターン完了"),
        "异常" => ("Error", "異常", "エラー"),
        "执行异常" => ("Execution error", "執行異常", "実行エラー"),
        "空闲" => ("Idle", "閒置", "待機中"),
        "已结束" => ("Exited", "已結束", "終了"),
        "开始运行" => ("Started", "開始執行", "実行開始"),
        "已继续执行" => ("Resumed", "已繼續執行", "実行を再開"),
        "提交新一轮对话" => ("Submitted new prompt", "提交新一輪對話", "新しいプロンプトを送信"),
        "用户提问" => ("User Prompt", "使用者提問", "ユーザー入力"),
        "工具" => ("Tool", "工具", "ツール"),
        "未知" => ("Unknown", "未知", "不明"),

        // ── Settings Modal ──
        "视觉与终端" => ("Appearance & Terminal", "視覺與終端機", "外観とターミナル"),
        "工作流" => ("Workflow", "工作流", "ワークフロー"),
        "数据与信息" => ("Data & About", "資料與關於", "データと情報"),
        "外观与壁纸" => ("Appearance & Wallpaper", "外觀與桌布", "外観と壁紙"),
        "16 套精选深浅主题、界面字体与自定义 GPU 背景壁纸，实时预览" => (
            "16 curated dark & light themes, UI font, language, and GPU wallpaper with live preview",
            "16 套精選深淺主題、介面字型、語言與自訂 GPU 背景桌布，即時預覽",
            "16種のテーマ、UIフォント、言語、GPU壁紙をリアルタイムプレビュー",
        ),
        "终端设置" => ("Terminal", "終端機設定", "ターミナル設定"),
        "配置默认启动方式、Shell、鼠标右键与剪贴板交互、12 套 ANSI 配色与排印光标" => (
            "Default launch mode, Shell, mouse & clipboard behavior, 12 ANSI schemes, typography & cursor",
            "設定預設啟動方式、Shell、滑鼠右鍵與剪貼簿互動、12 套 ANSI 配色與排版游標",
            "既定の起動方式、Shell、右クリック・クリップボード、12種ANSI配色、フォントとカーソル",
        ),
        "工作区与智能体" => ("Workspace & Agents", "工作區與智慧體", "ワークスペース"),
        "配置 AI 智能体运行态/子代理监测、侧边栏行为并查看快捷键" => (
            "Configure AI agent & subagent monitoring, Herdr engine, sidebar layout, and shortcuts",
            "設定 AI 智慧體執行態/子代理監測、側邊欄行為並查看快捷鍵",
            "AIエージェント・サブエージェント監視、Herdr、サイドバー設定とショートカット",
        ),
        "备份与关于" => ("Backup & About", "備份與關於", "バックアップと情報"),
        "导出或恢复 JSON 数据备份，查看本地存储目录与版本信息" => (
            "Export or restore JSON configuration backups, inspect data directory and updates",
            "匯出或恢復 JSON 資料備份，查看本地儲存目錄與版本資訊",
            "JSON設定のバックアップ/復元、保存先フォルダ、バージョンと更新確認",
        ),
        "关闭设置" => ("Close Settings", "關閉設定", "設定を閉じる"),
        "恢复默认" => ("Reset Defaults", "恢復預設", "初期値に戻す"),
        "保存设置" => ("Save Settings", "儲存設定", "設定を保存"),
        "设置已保存" => ("Settings saved", "設定已儲存", "設定を保存しました"),
        "主题与配色" => ("Theme & Language", "主題、語言與配色", "テーマ・言語・配色"),
        "界面语言" => ("Display Language", "介面語言", "表示言語"),
        "切换界面显示语言（支持简体中文、English、繁體中文、日本語，即时生效）" => (
            "Switch UI display language (Simplified Chinese, English, Traditional Chinese, Japanese — applies immediately)",
            "切換介面顯示語言（支援簡體中文、English、繁體中文、日本語，即時生效）",
            "UIの表示言語を切り替えます（簡体字中国語・英語・繁体字中国語・日本語、即時反映）",
        ),
        "外观模式" => ("Color Mode", "外觀模式", "カラーモード"),
        "切换深色（10 套）或浅色（6 套）整体界面风格" => (
            "Switch between Dark (10 palettes) and Light (6 palettes) appearance",
            "切換深色（10 套）或淺色（6 套）整體介面風格",
            "ダーク（10種）とライト（6種）の全体テーマを切替",
        ),
        "深色" => ("Dark", "深色", "ダーク"),
        "浅色" => ("Light", "淺色", "ライト"),
        "深色精选配色（10 套）" => ("Curated Dark Palettes (10)", "深色精選配色（10 套）", "厳選ダークパレット（10種）"),
        "浅色精选配色（6 套）" => ("Curated Light Palettes (6)", "淺色精選配色（6 套）", "厳選ライトパレット（6種）"),
        "点击卡片即可全局实时预览" => ("Click any card for instant live preview", "點擊卡片即可全域即時預覽", "カードをクリックで即時プレビュー"),
        "界面字体" => ("UI Font", "介面字型", "UIフォント"),
        "界面显示字体" => ("Interface Font", "介面顯示字型", "インターフェースフォント"),
        "从本机已安装字体中选择，优先推荐清晰中文字体" => (
            "Choose from installed system fonts; crisp CJK fonts are listed first",
            "從本機已安裝字型中選擇，優先推薦清晰中文字型",
            "インストール済みフォントから選択（視認性の高いフォントを上位表示）",
        ),
        "自定义背景壁纸" => ("Custom Wallpaper", "自訂背景桌布", "カスタム壁紙"),
        "启用自定义壁纸" => ("Enable Custom Wallpaper", "啟用自訂桌布", "カスタム壁紙を有効化"),
        "使用本地图片作为终端 GPU 背景层，支持 PNG / JPG / WebP / GIF" => (
            "Use a local image as GPU terminal background (PNG / JPG / WebP / GIF)",
            "使用本地圖片作為終端機 GPU 背景層，支援 PNG / JPG / WebP / GIF",
            "ローカル画像をGPU背景として表示（PNG / JPG / WebP / GIF）",
        ),
        "壁纸图片文件" => ("Wallpaper Image", "桌布圖片檔案", "壁紙画像ファイル"),
        "选择终端背景壁纸（PNG / JPG / WebP / GIF）" => (
            "Select terminal background wallpaper (PNG / JPG / WebP / GIF)",
            "選擇終端機背景桌布（PNG / JPG / WebP / GIF）",
            "ターミナル背景画像を選択（PNG / JPG / WebP / GIF）",
        ),
        "选择图片…" => ("Browse Image…", "選擇圖片…", "画像を選択…"),
        "移除" => ("Remove", "移除", "削除"),
        "关联文件夹…" => ("Linked Folders…", "關聯資料夾…", "関連フォルダ…"),
        "关联文件夹" => ("Linked Folders", "關聯資料夾", "関連フォルダ"),
        "关联的文件夹" => ("Linked Folders", "關聯的資料夾", "関連付けられたフォルダ"),
        "把其他文件夹关联进来，智能体就能在同一工作空间跨项目读取参考资料，无需重复拷贝文件。" => (
            "Link extra folders so agents can read cross-project references in the same workspace without copying files.",
            "把其他資料夾關聯進來，智慧體就能在同一工作空間跨專案讀取參考資料，無需重複拷貝檔案。",
            "他のフォルダを関連付けると、ファイルをコピーせず同一ワークスペースから参照できます。",
        ),
        "主目录" => ("Primary", "主目錄", "メイン"),
        "还没有关联任何文件夹。" => ("No linked folders yet.", "還沒有關聯任何資料夾。", "関連付けられたフォルダはまだありません。"),
        "添加文件夹" => ("Add Folder", "新增資料夾", "フォルダを追加"),
        "更换文件夹" => ("Change Folder", "更換資料夾", "フォルダを変更"),
        "管理关联文件夹" => ("Manage Linked Folders", "管理關聯資料夾", "関連フォルダを管理"),
        "同时挂载为项目子目录（.clideck-links）" => (
            "Also mount as project subfolders (.clideck-links)",
            "同時掛載為專案子目錄（.clideck-links）",
            "プロジェクト内サブフォルダ (.clideck-links) にもマウント",
        ),
        "默认通过 --add-dir 参数与文件抽屉零入侵关联；开启后将用 NTFS 目录联接点免拷贝映射并自动写入 .git/info/exclude，兼容任意 CLI 工具。" => (
            "Zero-footprint by default via --add-dir & Files Drawer. Enable to map via NTFS junctions + .git/info/exclude for any CLI.",
            "預設透過 --add-dir 參數與檔案抽屜零入侵關聯；開啟後將用 NTFS 目錄聯接點免拷貝映射並自動寫入 .git/info/exclude，相容任意 CLI 工具。",
            "既定は --add-dir とファイルパネルで非侵襲連携。オンにすると NTFS ジャンクションで任意 CLI に対応します。",
        ),
        "关联文件夹已保存" => ("Linked folders saved", "關聯資料夾已儲存", "関連フォルダを保存しました"),
        "不能关联项目自身主目录" => ("Cannot link the project's own primary directory", "不能關聯專案自身主目錄", "プロジェクト自身のメインフォルダは関連付けできません"),
        "不能关联主目录的父级或子级目录（防止递归循环）" => (
            "Cannot link a parent or subfolder of the primary directory",
            "不能關聯主目錄的父級或子級目錄（防止遞迴循環）",
            "メインフォルダの親または子フォルダは関連付けできません",
        ),
        "该文件夹已在关联列表中" => ("This folder is already linked", "該資料夾已在關聯列表中", "このフォルダは既に関連付けられています"),
        "所选路径不是有效文件夹" => ("Selected path is not a valid folder", "所選路徑不是有效資料夾", "有効なフォルダではありません"),
        "清空" => ("Clear", "清空", "クリア"),
        "壁纸实时预览" => ("Wallpaper Live Preview", "桌布即時預覽", "壁紙ライブプレビュー"),
        "壁纸已加载并实时预览" => ("Wallpaper loaded with live preview", "桌布已載入並即時預覽", "壁紙を読み込み・プレビュー中"),
        "尚未选择本地壁纸图片（支持 PNG / JPG / WebP / GIF）" => (
            "No wallpaper image selected yet (PNG / JPG / WebP / GIF)",
            "尚未選擇本地桌布圖片（支援 PNG / JPG / WebP / GIF）",
            "壁紙画像が未選択です（PNG / JPG / WebP / GIF）",
        ),
        "铺满整个右侧工作区" => ("Fill Entire Workspace", "鋪滿整個右側工作區", "ワークスペース全体に広げる"),
        "开启后壁纸覆盖整个工作区底板；关闭时仅应用于终端窗格内部" => (
            "Cover the whole workspace stage when enabled; otherwise only inside terminal panes",
            "開啟後桌布覆蓋整個工作區底板；關閉時僅套用於終端機窗格內部",
            "オンでワークスペース全体に適用、オフでターミナル内のみ適用",
        ),
        "图片适配方式" => ("Image Fit", "圖片適配方式", "画像フィット"),
        "铺满裁剪无黑边，完整显示保留原图构图" => (
            "Cover fills without bars; Contain preserves full composition",
            "鋪滿裁切無黑邊，完整顯示保留原圖構圖",
            "カバーは余白なし、全体表示は元の構図を維持",
        ),
        "铺满裁剪" => ("Cover", "鋪滿裁切", "カバー"),
        "完整显示" => ("Contain", "完整顯示", "全体表示"),
        "壁纸透明度与文字遮罩" => ("Opacity & Readability Dim", "桌布透明度與文字遮罩", "不透明度と文字マスク"),
        "左：图片透明度（推荐 25–50%）；右：文字可读性遮罩" => (
            "Left: image opacity (25–50% recommended); Right: text readability dim",
            "左：圖片透明度（推薦 25–50%）；右：文字可讀性遮罩",
            "左：画像の不透明度（25〜50%推奨）、右：文字視認用暗幕",
        ),
        "降低透明度" => ("Decrease opacity", "降低透明度", "不透明度を下げる"),
        "提高透明度" => ("Increase opacity", "提高透明度", "不透明度を上げる"),
        "减弱遮罩" => ("Decrease dim", "減弱遮罩", "暗幕を弱める"),
        "加强遮罩" => ("Increase dim", "加強遮罩", "暗幕を強める"),

        // ── Palette Labels & Descriptions ──
        "终端翡翠" => ("Terminal Emerald", "終端翡翠", "ターミナルエメラルド"),
        "深邃黑曜石与翡翠终端绿" => ("Deep obsidian with emerald accent", "深邃黑曜石與翡翠終端綠", "深い黒曜石とエメラルドグリーン"),
        "暗夜靛蓝" => ("Night Indigo", "暗夜靛藍", "ナイトインディゴ"),
        "经典 Tokyo Night 沉静靛蓝" => ("Calm Tokyo Night indigo", "經典 Tokyo Night 沉靜靛藍", "落ち着いた Tokyo Night インディゴ"),
        "摩卡微光" => ("Catppuccin Mocha", "摩卡微光", "モカグロー"),
        "柔和低对比暖紫摩卡" => ("Soft low-contrast warm mocha", "柔和低對比暖紫摩卡", "柔らかな低コントラストモカ"),
        "森林暗夜" => ("Forest Night", "森林暗夜", "フォレストナイト"),
        "低眩光深苔藓绿护眼配色" => ("Low-glare deep moss green", "低眩光深苔蘚綠護眼配色", "目に優しい深苔グリーン"),
        "石墨绯红" => ("Graphite Red", "石墨緋紅", "グラファイトレッド"),
        "温润炭灰配赤陶暖红" => ("Warm charcoal with terracotta red", "溫潤炭灰配赤陶暖紅", "温かみのある炭灰とテラコッタ"),
        "极简碳黑" => ("Carbon Black", "極簡碳黑", "カーボンブラック"),
        "纯粹中性碳黑配清澈钴蓝" => ("Pure neutral carbon & cobalt", "純粹中性碳黑配清澈鈷藍", "純粋なカーボン黒とコバルト"),
        "德古拉紫" => ("Dracula Purple", "德古拉紫", "ドラキュラパープル"),
        "经典暗紫 Dracula 霓虹撞色" => ("Classic Dracula neon purple", "經典暗紫 Dracula 霓虹撞色", "定番の Dracula ネオンパープル"),
        "北欧霜蓝" => ("Nord Frost", "北歐霜藍", "ノードフロスト"),
        "清冽极地灰蓝低疲劳配色" => ("Crisp arctic slate-blue", "清冽極地灰藍低疲勞配色", "澄んだ北極スレートブルー"),
        "暗夜玫瑰" => ("Rosé Pine", "暗夜玫瑰", "ローズパイン"),
        "柔雾紫黑与玫瑰金 Rosé Pine" => ("Muted plum & rose gold", "柔霧紫黑與玫瑰金 Rosé Pine", "霧紫とローズゴールド"),
        "GitHub 深色" => ("GitHub Dark", "GitHub 深色", "GitHub ダーク"),
        "经典代码托管高辨识暗色" => ("High-clarity GitHub dark", "經典程式碼託管高辨識暗色", "高視認性の GitHub ダーク"),
        "翡翠薄雾" => ("Emerald Mist", "翡翠薄霧", "エメラルドミスト"),
        "微冷雾白与清透翡翠绿" => ("Cool mist white & emerald", "微冷霧白與清透翡翠綠", "涼やかな霧白とエメラルド"),
        "暖白纸笺" => ("Warm Paper", "暖白紙箋", "ウォームペーパー"),
        "柔和纸质暖米白与赤赭" => ("Soft warm paper & ochre", "柔和紙質暖米白與赤赭", "柔らかな和紙色と赤赭"),
        "奶油森绿" => ("Cream Green", "奶油森綠", "クリームグリーン"),
        "温润淡绿底色配松林翠" => ("Gentle sage cream & pine", "溫潤淡綠底色配松林翠", "穏やかな淡緑と松葉色"),
        "极简纯白" => ("Apple Pure", "極簡純白", "ピュアホワイト"),
        "通透纯净白底与系统蓝" => ("Clean pure white & system blue", "通透純淨白底與系統藍", "澄んだ純白とシステムブルー"),
        "北欧雪白" => ("Nord Snow", "北歐雪白", "ノードスノー"),
        "冷冽雪暴白配深海青蓝" => ("Crisp snow white & fjord blue", "冷冽雪暴白配深海青藍", "雪白とフィヨルドブルー"),
        "浅玫晨曦" => ("Rosé Dawn", "淺玫晨曦", "ローズドーン"),
        "暖柔羊皮纸与浅玫瑰红" => ("Warm parchment & soft rose", "暖柔羊皮紙與淺玫瑰紅", "温かな羊皮紙色と淡ローズ"),

        // ── Settings: Terminal Tab ──
        "启动方式与 Shell" => ("Launch Mode & Shell", "啟動方式與 Shell", "起動方式と Shell"),
        "默认打开方式" => ("Default Open Mode", "預設開啟方式", "既定の起動モード"),
        "双击侧边栏项目时的默认启动目标" => ("Default target when double-clicking a project", "雙擊側邊欄專案時的預設啟動目標", "プロジェクトをダブルクリックした時の起動先"),
        "内置终端" => ("Embedded", "內建終端機", "内蔵ターミナル"),
        "外部终端" => ("External", "外部終端機", "外部ターミナル"),
        "默认 Shell 环境" => ("Default Shell", "預設 Shell 環境", "既定の Shell"),
        "自动探测本机可用的 PowerShell / CMD / Git Bash / WSL" => ("Auto-detect PowerShell / CMD / Git Bash / WSL", "自動偵測本機可用的 PowerShell / CMD / Git Bash / WSL", "PowerShell / CMD / Git Bash / WSL を自動検出"),
        "外部终端程序" => ("External Terminal App", "外部終端機程式", "外部ターミナルアプリ"),
        "使用外部终端打开或 Shift+Enter 时拉起的程序" => ("Program launched on External Open or Shift+Enter", "使用外部終端機開啟或 Shift+Enter 時拉起的程式", "外部で開く / Shift+Enter で起動するアプリ"),
        "终端历史指令隔离" => ("Shell History Isolation", "終端機歷史指令隔離", "コマンド履歴の分離"),
        "控制 PowerShell / Git Bash 中按 ↑ 回看历史命令的范围（默认仅本次标签页有效，不串台、不写盘）" => (
            "Scope of Up-Arrow shell history in PowerShell / Git Bash (default: per-tab only)",
            "控制 PowerShell / Git Bash 中按 ↑ 回看歷史命令的範圍（預設僅本次分頁有效，不串台、不寫入磁碟）",
            "PowerShell / Git Bash の↑キー履歴の範囲（既定：タブ単位で分離）",
        ),
        "仅本次标签页" => ("Per Tab", "僅本次分頁", "タブ単位"),
        "按项目隔离" => ("Per Project", "按專案隔離", "プロジェクト単位"),
        "系统全局" => ("System Global", "系統全域", "システム全体"),
        "鼠标与剪贴板交互" => ("Mouse & Clipboard", "滑鼠與剪貼簿互動", "マウスとクリップボード"),
        "选中文本自动复制" => ("Copy on Select", "選取文字自動複製", "選択時に自動コピー"),
        "在终端内用鼠标滑动选中或双击选词后自动复制到剪贴板" => (
            "Automatically copy text when selected in the terminal",
            "在終端機內用滑鼠滑動選取或雙擊選詞後自動複製到剪貼簿",
            "ターミナル内でテキストを選択すると自動でコピー",
        ),
        "终端右键行为" => ("Right-Click Action", "終端機右鍵行為", "右クリック動作"),
        "弹出菜单支持复制/粘贴/全选/查找/分屏等；智能或粘贴模式下按 Shift+右键 仍可呼出菜单" => (
            "Menu opens actions; in Smart/Paste mode hold Shift+Right-Click for the menu",
            "彈出選單支援複製/貼上/全選/尋找/分割等；智慧或貼上模式下按 Shift+右鍵 仍可呼出選單",
            "メニュー表示。スマート/貼付モードでも Shift+右クリック でメニュー表示",
        ),
        "弹出菜单" => ("Context Menu", "彈出選單", "メニュー"),
        "智能复制/粘贴" => ("Smart Copy/Paste", "智慧複製/貼上", "スマートコピー/貼付"),
        "直接粘贴" => ("Direct Paste", "直接貼上", "直接貼り付け"),
        "点击定位输入光标" => ("Click to Move Cursor", "點擊定位輸入游標", "クリックでカーソル移動"),
        "在当前输入行轻点即可移动光标（拖动仍正常框选复制，点击上方输出区不触发）" => (
            "Click on the active input line to jump the cursor (drag selection & output clicks stay untouched)",
            "在目前輸入行輕點即可移動游標（拖動仍正常框選複製，點擊上方輸出區不觸發）",
            "現在の入力行をクリックしてカーソル移動（ドラッグ選択や出力エリアには干渉しません）",
        ),
        "左键点击" => ("Left Click", "左鍵點擊", "左クリック"),
        "Alt + 左键" => ("Alt + Click", "Alt + 左鍵", "Alt + クリック"),
        "禁用" => ("Off", "停用", "オフ"),
        "终端配色、排印与实时预览" => ("Terminal Colors, Typography & Preview", "終端機配色、排版與即時預覽", "ターミナル配色・フォント・プレビュー"),
        "终端 ANSI 配色方案" => ("ANSI Color Scheme", "終端機 ANSI 配色方案", "ANSI カラースキーム"),
        "可独立于界面主题选择 12 套精选终端色板" => ("Choose from 12 curated terminal palettes independently", "可獨立於介面主題選擇 12 套精選終端機色板", "UIテーマと独立して12種のターミナル配色を選択"),
        "跟随界面主题（推荐）" => ("Follow UI Theme (Recommended)", "跟隨介面主題（推薦）", "UIテーマに連動（推奨）"),
        "终端等宽字体" => ("Terminal Monospace Font", "終端機等寬字型", "ターミナル等幅フォント"),
        "推荐 Cascadia Mono / JetBrains Mono / Consolas" => ("Recommended: Cascadia Mono / JetBrains Mono / Consolas", "推薦 Cascadia Mono / JetBrains Mono / Consolas", "推奨：Cascadia Mono / JetBrains Mono / Consolas"),
        "终端字号与行高" => ("Font Size & Line Height", "終端機字號與行高", "フォントサイズと行間"),
        "下拉选择或微调字号，按需切换终端行距" => ("Adjust terminal font size and line spacing", "下拉選擇或微調字號，按需切換終端機行距", "ターミナルの文字サイズと行間を調整"),
        "减小字号" => ("Decrease font size", "減小字號", "文字を小さく"),
        "增大字号" => ("Increase font size", "增大字號", "文字を大きく"),
        "紧凑 1.10×" => ("Compact 1.10×", "緊湊 1.10×", "狭め 1.10×"),
        "标准 1.22×" => ("Standard 1.22×", "標準 1.22×", "標準 1.22×"),
        "宽松 1.38×" => ("Relaxed 1.38×", "寬鬆 1.38×", "広め 1.38×"),
        "舒适 1.55×" => ("Airy 1.55×", "舒適 1.55×", "ゆったり 1.55×"),
        "光标样式" => ("Cursor Style", "游標樣式", "カーソル形状"),
        "终端默认光标形状（支持方块、竖线与下划线）" => ("Default terminal cursor shape (Block, Beam, or Underline)", "終端機預設游標形狀（支援方塊、豎線與底線）", "既定のカーソル形状（ブロック・縦線・下線）"),
        "方块" => ("Block", "方塊", "ブロック"),
        "竖线" => ("Beam", "豎線", "縦線"),
        "下划线" => ("Underline", "底線", "下線"),
        "中文等宽 0123456789" => ("Monospace CJK 0123456789", "中文等寬 0123456789", "等幅テスト 0123456789"),

        // ── Settings: Workspace & Agents Tab ──
        "AI 智能体与侧边栏" => ("AI Agents & Sidebar", "AI 智慧體與側邊欄", "AIエージェントとサイドバー"),
        "智能体运行态与子代理监测" => ("Agent & Subagent Monitor", "智慧體執行態與子代理監測", "エージェント・サブエージェント監視"),
        "开启后启动轻量本地 Hook 监听并自动注入 CLIDECK_* / CLI_MANAGER_NOTIFY_* 环境变量" => (
            "Runs a lightweight local Hook listener and injects CLIDECK_* env vars automatically",
            "開啟後啟動輕量本地 Hook 監聽並自動注入 CLIDECK_* / CLI_MANAGER_NOTIFY_* 環境變數",
            "軽量ローカルHookを起動し CLIDECK_* 環境変数を自動注入",
        ),
        "后台完成时任务栏图标高亮提醒" => ("Flash Taskbar on Background Completion", "背景完成時工作列圖示高亮提醒", "バックグラウンド完了時にタスクバー点滅"),
        "后台智能体进入完成、待确认或异常状态时高亮任务栏图标" => (
            "Highlight taskbar icon when a background agent finishes, needs approval, or errors",
            "背景智慧體進入完成、待確認或異常狀態時高亮工作列圖示",
            "バックグラウンドのエージェント完了・承認待ち・エラー時に通知",
        ),
        "显示 Git 分支标签" => ("Show Git Branch Badge", "顯示 Git 分支標籤", "Git ブランチを表示"),
        "在项目树与底部状态栏展示当前 Git 分支（直读 .git/HEAD，零额外进程）" => (
            "Display current Git branch in sidebar and status bar (reads .git/HEAD directly, zero processes)",
            "在專案樹與底部狀態列展示目前 Git 分支（直讀 .git/HEAD，零額外處理程序）",
            "サイドバーとステータスバーに Git ブランチを表示（.git/HEAD 直接読取）",
        ),
        "启动时自动恢复上次工作区布局" => ("Auto-Restore Last Workspace on Startup", "啟動時自動恢復上次工作區版面", "起動時に前回のワークスペースを自動復元"),
        "重启 CliDeck 时自动还原上次打开的项目标签与分屏比例" => (
            "Automatically reopen your last workspace tabs and split ratios on launch",
            "重啟 CliDeck 時自動還原上次開啟的專案分頁與分割比例",
            "起動時に前回のタブ構成と分割比率を自動で復元",
        ),
        "侧边栏默认宽度" => ("Default Sidebar Width", "側邊欄預設寬度", "サイドバーの既定幅"),
        "可直接拖动分隔线，或在此选择常用预设宽度" => ("Drag the splitter directly or pick a preset width", "可直接拖動分隔線，或在此選擇常用預設寬度", "境界線をドラッグするかプリセット幅を選択"),
        "紧凑（230 px）" => ("Compact (230 px)", "緊湊（230 px）", "コンパクト (230 px)"),
        "标准（260 px · 推荐）" => ("Standard (260 px)", "標準（260 px · 推薦）", "標準 (260 px・推奨)"),
        "宽敞（290 px）" => ("Wide (290 px)", "寬敞（290 px）", "広め (290 px)"),
        "超宽（330 px）" => ("Extra Wide (330 px)", "超寬（330 px）", "超ワイド (330 px)"),
        "点击关闭按钮 (X) 行为" => ("Window Close Button (X) Action", "點擊關閉按鈕 (X) 行為", "閉じるボタン (X) の動作"),
        "防止误点右上角关闭按钮中断终端与智能体会话（按 Ctrl+Shift+Q 可随时主动退出）" => (
            "Prevent accidental closure of running terminals (press Ctrl+Shift+Q to quit anytime)",
            "防止誤點右上角關閉按鈕中斷終端機與智慧體工作階段（按 Ctrl+Shift+Q 可隨時主動結束）",
            "誤クリックによる終了を防止（Ctrl+Shift+Q でいつでも終了可能）",
        ),
        "每次询问" => ("Ask Every Time", "每次詢問", "毎回確認"),
        "最小化到任务栏" => ("Minimize to Taskbar", "最小化到工作列", "タスクバーに最小化"),
        "直接退出" => ("Quit Directly", "直接結束", "直接終了"),
        "Herdr Core 引擎" => ("Herdr Core Engine", "Herdr Core 引擎", "Herdr Core エンジン"),
        "刷新 Herdr Core 状态" => ("Refresh Herdr Core Status", "重新整理 Herdr Core 狀態", "Herdr Core 状態を更新"),
        "重新检测" => ("Re-check", "重新偵測", "再検出"),
        "更新 Herdr Core" => ("Update Herdr Core", "更新 Herdr Core", "Herdr Core を更新"),
        "更新中…" => ("Updating…", "更新中…", "更新中…"),
        "高频操作与快捷键" => ("Keyboard Shortcuts", "高頻操作與快捷鍵", "キーボードショートカット"),
        "快捷面板（搜索项目与动作）" => ("Command Palette (Projects & Actions)", "快速面板（搜尋專案與動作）", "コマンドパレット（検索と操作）"),
        "新建终端标签 / 关闭标签" => ("New Terminal Tab / Close Tab", "新增終端機分頁 / 關閉分頁", "新規タブ / タブを閉じる"),
        "左右分屏 / 上下分屏" => ("Split Right / Split Down", "左右分割 / 上下分割", "右分割 / 下分割"),
        "切换标签页 / 缩放字号" => ("Switch Tabs / Zoom Font", "切換分頁 / 縮放字號", "タブ切替 / 文字拡大縮小"),
        "直达第 1–9 个标签 / 切侧栏" => ("Jump to Tab 1–9 / Toggle Sidebar", "直達第 1–9 個分頁 / 切側欄", "タブ 1–9 へ移動 / サイドバー切替"),
        "拖拽标签到窗格边缘" => ("Drag Tab to Pane Edge", "拖曳分頁到窗格邊緣", "タブをペイン端へドラッグ"),
        "终端内多行输入换行（不提交）" => ("Multiline Newline in Terminal", "終端機內多行輸入換行（不提交）", "ターミナル内で改行（送信せず）"),

        // ── Settings: Backup & About Tab ──
        "数据备份与存储" => ("Backup & Storage", "資料備份與儲存", "バックアップと保存先"),
        "JSON 配置备份" => ("JSON Config Backup", "JSON 設定備份", "JSON 設定バックアップ"),
        "导出全部项目与分组配置，或从备份文件完整恢复" => (
            "Export all projects and groups, or restore cleanly from a JSON backup",
            "匯出全部專案與群組設定，或從備份檔案完整恢復",
            "全プロジェクト・グループ設定を書き出しまたは復元",
        ),
        "导出备份" => ("Export Backup", "匯出備份", "エクスポート"),
        "恢复备份…" => ("Restore Backup…", "恢復備份…", "バックアップを復元…"),
        "本地数据目录" => ("Local Data Directory", "本地資料目錄", "ローカルデータ保存先"),
        "软件更新" => ("Software Updates", "軟體更新", "ソフトウェア更新"),
        "关于 CliDeck" => ("About CliDeck", "關於 CliDeck", "CliDeck について"),
        "自动更新检测" => ("Check for Updates", "自動更新偵測", "アップデート確認"),
        "检查更新" => ("Check Now", "檢查更新", "更新を確認"),
        "检查中…" => ("Checking…", "檢查中…", "確認中…"),
        "重试检查" => ("Retry", "重試檢查", "再試行"),
        "重新检查" => ("Re-check", "重新檢查", "再確認"),
        "查看并更新" => ("View & Update", "查看並更新", "詳細と更新"),
        "查看进度" => ("View Progress", "查看進度", "進捗を表示"),
        "立即安装" => ("Install Now", "立即安裝", "今すぐインストール"),
        "在 GitHub 查看" => ("View on GitHub", "在 GitHub 查看", "GitHub で見る"),
        "轻量原生 GPU 多项目与 AI CLI 终端工作台 · Pure Rust + GPUI + ConPTY" => (
            "Lightweight native GPU workspace for multi-project AI CLIs · Pure Rust + GPUI + ConPTY",
            "輕量原生 GPU 多專案與 AI CLI 終端機工作台 · Pure Rust + GPUI + ConPTY",
            "軽量ネイティブ GPU マルチプロジェクト & AI CLI ワークベンチ · Pure Rust + GPUI + ConPTY",
        ),

        // ── Project / Group / Snippets / Palette / Confirm Modals ──
        "为同一目录配置不同 AI CLI 入口" => ("Configure an AI CLI entry for any directory", "為同一目錄設定不同 AI CLI 入口", "任意のフォルダに AI CLI エントリーを設定"),
        "项目名称" => ("Project Name", "專案名稱", "プロジェクト名"),
        "留空时使用目录名" => ("Leave blank to use folder name", "留空時使用目錄名", "空欄の場合はフォルダ名を使用"),
        "所属分组" => ("Group", "所屬群組", "所属グループ"),
        "根级项目" => ("Root Level", "根層級專案", "ルート階層"),
        "继承分组路径" => ("Inherit Group Path", "繼承群組路徑", "グループパスを継承"),
        "开启后自动使用所属分组绑定的默认目录，修改分组目录时子项目同步生效" => (
            "Automatically uses the parent group's default folder; stays in sync when the group path changes",
            "開啟後自動使用所屬群組綁定的預設目錄，修改群組目錄時子專案同步生效",
            "親グループに設定した既定フォルダを自動で継承します",
        ),
        "关闭时默认零入侵（自动附加 --add-dir 参数并在右侧文件抽屉浏览）；开启后免拷贝映射进 .clideck-links，兼容不支持 --add-dir 的工具" => (
            "Off by default (zero footprint via --add-dir & Files drawer). Enable to map without copying via NTFS junctions for any CLI",
            "關閉時預設零入侵（自動附加 --add-dir 參數並在右側檔案抽屜瀏覽）；開啟後免拷貝映射進 .clideck-links，相容不支援 --add-dir 的工具",
            "既定オフ（--add-dir とファイルパネルで非侵襲連携）。オンにするとコピーなしで .clideck-links にマップ",
        ),
        "目录路径" => ("Directory Path", "目錄路徑", "ディレクトリパス"),
        "选择项目目录" => ("Select project directory", "選擇專案目錄", "プロジェクトフォルダを選択"),
        "选择" => ("Select", "選擇", "選択"),
        "选择目录" => ("Browse", "選擇目錄", "フォルダ選択"),
        "CLI 智能体类型" => ("CLI Agent Type", "CLI 智慧體類型", "CLI エージェント種類"),
        "（可拖动卡片排序）" => ("(Drag cards to reorder)", "（可拖動卡片排序）", "（ドラッグで並替可）"),
        "收起更多" => ("Show Less", "收起更多", "折りたたむ"),
        "本地交互终端" => ("Local Shell", "本地互動終端機", "ローカルシェル"),
        "自定义命令" => ("Custom Command", "自訂命令", "カスタムコマンド"),
        "自定义命令或可执行路径" => ("Custom command or executable path", "自訂命令或可執行路徑", "カスタムコマンドまたは実行パス"),
        "附加启动参数" => ("Extra Launch Arguments", "附加啟動參數", "追加起動引数"),
        "例如 --resume" => ("e.g. --resume", "例如 --resume", "例: --resume"),
        "Shell 环境" => ("Shell", "Shell 環境", "Shell 環境"),
        "跟随全局默认" => ("Follow Global Default", "跟隨全域預設", "全体設定に従う"),
        "Windows PowerShell（默认）" => ("Windows PowerShell (Default)", "Windows PowerShell（預設）", "Windows PowerShell（既定）"),
        "使用 Herdr 编排模式（持久化 + 多智能体互通）" => (
            "Use Herdr Orchestration (persistent + multi-agent comms)",
            "使用 Herdr 編排模式（持久化 + 多智慧體互通）",
            "Herdr 連携モードを使用（永続化 + マルチエージェント通信）",
        ),
        "启动时按需拉起 herdr-core，关闭标签仅断开视图，后台智能体持续运行" => (
            "Starts herdr-core on demand; closing tab detaches view while agent stays alive",
            "啟動時按需拉起 herdr-core，關閉分頁僅斷開檢視，背景智慧體持續執行",
            "必要時に herdr-core を起動。タブを閉じてもエージェントはバックグラウンド維持",
        ),
        "自定义启动命令（优先执行）" => ("Custom Startup Command (overrides CLI)", "自訂啟動命令（優先執行）", "カスタム起動コマンド（優先実行）"),
        "环境变量（JSON / KEY=VALUE）" => ("Environment Variables (JSON / KEY=VALUE)", "環境變數（JSON / KEY=VALUE）", "環境変数（JSON / KEY=VALUE）"),
        "每行 KEY=VALUE，或粘贴 JSON 对象" => ("One KEY=VALUE per line, or paste a JSON object", "每行 KEY=VALUE，或貼上 JSON 物件", "1行ごとに KEY=VALUE または JSON オブジェクト"),
        "置顶显示" => ("Pin to Top", "釘選顯示", "先頭にピン留め"),
        "保存项目" => ("Save Project", "儲存專案", "プロジェクトを保存"),
        "项目已保存" => ("Project saved", "專案已儲存", "プロジェクトを保存しました"),
        "项目已删除" => ("Project deleted", "專案已刪除", "プロジェクトを削除しました"),
        "新建分组" => ("New Group", "新增群組", "新規グループ"),
        "组织项目，并为子项目绑定默认目录" => ("Organize projects and bind a default folder", "組織專案，並為子專案綁定預設目錄", "プロジェクトを整理し既定フォルダを設定"),
        "分组名称" => ("Group Name", "群組名稱", "グループ名"),
        "父级分组" => ("Parent Group", "父級群組", "親グループ"),
        "绑定默认目录" => ("Default Folder", "綁定預設目錄", "既定フォルダ"),
        "可选：绑定默认目录" => ("Optional: bind default directory", "可選：綁定預設目錄", "任意：既定フォルダを指定"),
        "保存分组" => ("Save Group", "儲存群組", "グループを保存"),
        "分组已保存" => ("Group saved", "群組已儲存", "グループを保存しました"),
        "快捷 Prompt 片段库" => ("Prompt Snippets", "快捷 Prompt 片段庫", "プロンプト集"),
        "快捷 Prompt 与指令片段库" => ("Prompt & Command Snippets", "快捷 Prompt 與指令片段庫", "プロンプト・コマンド集"),
        "搜索标题、分类或内容…" => ("Search title, category, or content…", "搜尋標題、分類或內容…", "タイトル・分類・内容を検索…"),
        "新建片段" => ("New Snippet", "新增片段", "新規作成"),
        "新建 Prompt 片段" => ("New Prompt Snippet", "新增 Prompt 片段", "新規プロンプト"),
        "编辑 Prompt 片段" => ("Edit Prompt Snippet", "編輯 Prompt 片段", "プロンプトを編集"),
        "编辑片段" => ("Edit Snippet", "編輯片段", "編集"),
        "删除片段" => ("Delete Snippet", "刪除片段", "削除"),
        "关闭片段库" => ("Close Snippets", "關閉片段庫", "閉じる"),
        "未找到匹配的 Prompt 片段" => ("No matching prompt snippets", "未找到相符的 Prompt 片段", "一致するプロンプトがありません"),
        "填入" => ("Insert", "填入", "挿入"),
        "群发分屏" => ("Broadcast Splits", "群發分割畫面", "全分割へ送信"),
        "标题" => ("Title", "標題", "タイトル"),
        "分类" => ("Category", "分類", "カテゴリ"),
        "通用" => ("General", "通用", "全般"),
        "规划" => ("Planning", "規劃", "設計"),
        "代码" => ("Coding", "程式碼", "コード"),
        "排障" => ("Debug", "排障", "デバッグ"),
        "润色" => ("Polish", "潤飾", "推敲"),
        "Prompt 内容" => ("Prompt Content", "Prompt 內容", "プロンプト本文"),
        "例如：先分析再修改" => ("e.g. Analyze before editing", "例如：先分析再修改", "例：先に分析してから修正"),
        "输入多行 Prompt 或命令…" => ("Enter multiline prompt or command…", "輸入多行 Prompt 或命令…", "複数行のプロンプトやコマンドを入力…"),
        "保存片段" => ("Save Snippet", "儲存片段", "保存"),
        "片段已保存" => ("Snippet saved", "片段已儲存", "スニペットを保存しました"),
        "已填入当前终端" => ("Inserted into active terminal", "已填入目前終端機", "現在のターミナルへ入力しました"),
        "搜索项目或快捷动作…" => ("Search projects or quick actions…", "搜尋專案或快捷動作…", "プロジェクトまたは操作を検索…"),
        "没有匹配的项目或动作" => ("No matching projects or actions", "沒有相符的專案或動作", "一致する項目がありません"),
        "打开设置" => ("Open Settings", "開啟設定", "設定を開く"),
        "快捷操作" => ("Quick Action", "快捷操作", "クイック操作"),
        "退出 CliDeck" => ("Quit CliDeck", "結束 CliDeck", "CliDeck を終了"),
        "最小化窗口" => ("Minimize Window", "最小化視窗", "ウィンドウを最小化"),
        "记住选择" => ("Remember my choice", "記住選擇", "この選択を記憶"),
        "退出程序" => ("Quit", "結束程式", "終了"),
        "安全退出 CliDeck" => ("Safely Quit CliDeck", "安全結束 CliDeck", "CliDeck を安全に終了"),
        "只删除项目入口，不会删除磁盘上的文件。" => ("Removes only the entry; files on disk stay untouched.", "只刪除專案入口，不會刪除磁碟上的檔案。", "登録のみ削除され、ディスク上のファイルは保持されます。"),
        "子项目与子分组将安全保留至父级，磁盘目录不受影响。" => ("Child projects & groups move up safely; disk folders are untouched.", "子專案與子群組將安全保留至父級，磁碟目錄不受影響。", "子項目は親階層へ移動され、ディスクは影響を受けません。"),
        "恢复 JSON 备份" => ("Restore JSON Backup", "恢復 JSON 備份", "JSON バックアップを復元"),
        "恢复将替换当前的所有项目与分组" => ("Restoring will replace all current projects and groups", "恢復將替換目前的所有專案與群組", "復元すると現在の全プロジェクトとグループが置き換わります"),
        "继续前请确认已导出当前数据。恢复失败会保留当前工作区。" => (
            "Export your current data first. On failure, your workspace remains intact.",
            "繼續前請確認已匯出目前資料。恢復失敗會保留目前工作區。",
            "事前に現在データのエクスポートを推奨します。失敗時は現状を維持します。",
        ),
        "替换并恢复" => ("Replace & Restore", "替換並恢復", "置換して復元"),
        "JSON 备份已恢复" => ("JSON backup restored", "JSON 備份已恢復", "JSON バックアップを復元しました"),
        "选择目标分组；原有项目配置保持不变" => ("Choose destination group; project settings stay unchanged", "選擇目標群組；原有專案設定保持不變", "移動先グループを選択（プロジェクト設定は維持）"),
        "发现 CliDeck 新版本" => ("New CliDeck Update Available", "發現 CliDeck 新版本", "CliDeck の新しいバージョン"),
        "正在下载更新" => ("Downloading Update", "正在下載更新", "アップデートをダウンロード中"),
        "更新已就绪" => ("Update Ready", "更新已就緒", "アップデート準備完了"),
        "下载更新" => ("Download Update", "下載更新", "ダウンロード"),
        "稍后再说" => ("Later", "稍後再說", "後で"),
        "后台继续下载" => ("Continue in Background", "背景繼續下載", "バックグラウンドで続行"),
        "取消下载" => ("Cancel Download", "取消下載", "ダウンロード中止"),
        "稍后安装" => ("Install Later", "稍後安裝", "後でインストール"),
        "稍后安装（保留当前会话）" => ("Install Later (Keep Sessions)", "稍後安裝（保留目前工作階段）", "後でインストール（セッション維持）"),
        "立即退出并安装" => ("Quit & Install Now", "立即結束並安裝", "今すぐ終了してインストール"),
        "仍要结束会话并安装" => ("End Sessions & Install", "仍要結束工作階段並安裝", "セッションを終了してインストール"),
        "简要更新日志" => ("Release Highlights", "簡要更新日誌", "主な変更点"),
        "本次更新包含体验优化与问题修复。" => ("Includes UX refinements and bug fixes.", "本次更新包含體驗最佳化與問題修復。", "体験の改善と不具合修正が含まれています。"),
        "即时切换" => ("Instant", "即時切換", "即時切替"),
        "上移" => ("Move Up", "上移", "上へ移動"),
        "下移" => ("Move Down", "下移", "下へ移動"),
        "外部打开" => ("Open Externally", "外部開啟", "外部で開く"),
        "子项目可继承此目录；未绑定时继续查找父级分组。" => (
            "Child projects can inherit this folder; if unbound, parent groups are checked.",
            "子專案可繼承此目錄；未綁定時繼續查找父級群組。",
            "子プロジェクトがこのフォルダを継承します（未設定時は親グループを参照）。",
        ),
        "请填写分组名称" => ("Please enter a group name", "請填寫群組名稱", "グループ名を入力してください"),
        "未绑定目录" => ("No folder bound", "未綁定目錄", "フォルダ未設定"),
        "可选：覆盖 CLI 与附加参数" => (
            "Optional: overrides CLI tool & extra args",
            "可選：覆蓋 CLI 與附加參數",
            "任意：CLI と追加引数を上書き",
        ),
        "自定义 CLI" => ("Custom CLI", "自訂 CLI", "カスタム CLI"),
        "配色" => ("Color", "配色", "カラー"),
        "默认" => ("Default", "預設", "既定"),
        "请填写片段标题" => ("Please enter a snippet title", "請填寫片段標題", "スニペット名を入力してください"),
        "请填写 Prompt 内容" => ("Please enter prompt content", "請填寫 Prompt 內容", "プロンプト本文を入力してください"),
        "没有可用的终端" => ("No active terminal available", "沒有可用的終端機", "利用可能なターミナルがありません"),
        "退出" => ("Quit", "結束", "終了"),
        "已最小化到任务栏（按 Ctrl+Shift+Q 可彻底退出）" => (
            "Minimized to taskbar (press Ctrl+Shift+Q to quit)",
            "已最小化到工作列（按 Ctrl+Shift+Q 可徹底結束）",
            "タスクバーへ最小化しました（Ctrl+Shift+Q で完全終了）",
        ),
        "正在取消下载…" => ("Cancelling download…", "正在取消下載…", "ダウンロードを中止中…"),
        "已发送到外部终端。运行中列表记录本次打开的项目；可右键移除。" => (
            "Launched in external terminal. Tracked in Running list; right-click to remove.",
            "已傳送到外部終端機。執行中列表記錄本次開啟的專案；可右鍵移除。",
            "外部ターミナルで起動しました。実行中一覧から右クリックで解除できます。",
        ),
        "正在处理数据，请稍候…" => ("Processing data, please wait…", "正在處理資料，請稍候…", "処理中です。しばらくお待ちください…"),
        "目标分屏已关闭" => ("Target split pane was closed", "目標分割窗格已關閉", "対象の分割ペインは閉じられました"),
        "正在检测本机 Herdr Core 状态…" => ("Detecting local Herdr Core status…", "正在偵測本機 Herdr Core 狀態…", "ローカル Herdr Core を検出中…"),
        "未检测到 herdr-core，请先安装或将其加入系统 PATH" => (
            "herdr-core not found. Install it or add it to PATH.",
            "未偵測到 herdr-core，請先安裝或加入系統 PATH",
            "herdr-core が見つかりません。インストールまたは PATH へ追加してください。",
        ),
        "未检测到 herdr-core" => ("herdr-core not found", "未偵測到 herdr-core", "herdr-core が見つかりません"),
        "正在热更新 Herdr Core（运行中的后台终端不受影响）…" => (
            "Hot-updating Herdr Core (running background terminals stay alive)…",
            "正在熱更新 Herdr Core（執行中的背景終端機不受影響）…",
            "Herdr Core をホットアップデート中（稼働中セッションは維持されます）…",
        ),
        "已在外部终端打开" => ("Opened in external terminal", "已在外部終端機開啟", "外部ターミナルで開きました"),
        "当前终端已退出" => ("Current terminal has exited", "目前終端機已結束", "現在のターミナルは終了しました"),
        "当前终端处于全屏 TUI 模式，不支持历史回滚定位" => (
            "Fullscreen TUI mode does not support scrollback jump",
            "目前終端機處於全螢幕 TUI 模式，不支援歷史回捲定位",
            "全画面 TUI モードでは履歴スクロール移動に非対応です",
        ),
        "匹配到的历史会话尾部暂无用户提问记录" => (
            "No user prompts found in the recent tail of matched session",
            "相符的歷史工作階段尾部暫無使用者提問記錄",
            "一致した履歴の末尾にユーザープロンプトが見つかりません",
        ),
        "关闭列表" => ("Close List", "關閉列表", "一覧を閉じる"),
        "已刷新 Herdr Core 状态" => ("Refreshed Herdr Core status", "已重新整理 Herdr Core 狀態", "Herdr Core の状態を更新しました"),
        "不支持的图片格式，请选择 PNG / JPG / WebP / GIF" => (
            "Unsupported image format. Choose PNG / JPG / WebP / GIF.",
            "不支援的圖片格式，請選擇 PNG / JPG / WebP / GIF",
            "未対応の画像形式です（PNG / JPG / WebP / GIF を選択してください）",
        ),
        "选择 JSON 备份文件" => ("Select JSON Backup File", "選擇 JSON 備份檔案", "JSON バックアップファイルを選択"),
        "壁纸图片体积超过 20 MB，请选择更小的图片" => (
            "Wallpaper exceeds 20 MB limit; choose a smaller image",
            "桌布圖片體積超過 20 MB，請選擇較小的圖片",
            "壁紙画像が 20 MB を超えています。小さい画像を選択してください",
        ),
        "壁纸图片分辨率超过 2500 万像素上限" => (
            "Wallpaper exceeds 25 MP resolution limit",
            "桌布圖片解析度超過 2500 萬像素上限",
            "壁紙画像が 2500 万ピクセルの上限を超えています",
        ),
        "智能体运行态" => ("Agent Runtime", "智慧體執行態", "エージェント状態"),
        "当前状态：" => ("Status: ", "目前狀態：", "現在の状態："),
        "文件大小：" => ("File size: ", "檔案大小：", "ファイルサイズ："),
        "图片预览不可用：" => ("Image preview unavailable: ", "圖片預覽無法使用：", "画像プレビュー不可："),
        "正在连接 Herdr Core…" => ("Connecting to Herdr Core…", "正在連線 Herdr Core…", "Herdr Core に接続中…"),
        "正在恢复会话…" => ("Restoring session…", "正在恢復工作階段…", "セッションを復元中…"),
        "点击关闭按钮时执行：" => ("When clicking the Close button:", "點擊關閉按鈕時執行：", "閉じるボタン押下時の動作："),
        "正在连接 GitHub 检查最新版本…" => (
            "Connecting to GitHub to check for updates…",
            "正在連線 GitHub 檢查最新版本…",
            "GitHub に接続して最新バージョンを確認中…",
        ),
        "未检测到 herdr-core（安装后即可开启按需多智能体编排）" => (
            "herdr-core not detected (install to enable on-demand multi-agent orchestration)",
            "未偵測到 herdr-core（安裝後即可開啟按需多智慧體編排）",
            "herdr-core 未検出（インストールでオンデマンド連携を有効化）",
        ),
        "已安装" => ("Installed", "已安裝", "インストール済み"),
        "先下载安装包，下载完成后由你确认再执行安装" => (
            "Downloads the installer first; asks for confirmation before installing",
            "先下載安裝包，下載完成後由您確認再執行安裝",
            "先にインストーラーをダウンロードし、完了後に確認してから実行します",
        ),
        "下载中…" => ("Downloading…", "下載中…", "ダウンロード中…"),
        "正在连接服务器…" => ("Connecting to server…", "正在連線伺服器…", "サーバーに接続中…"),
        "下载过程完全在后台进行，不会影响当前运行中的终端与智能体；下载完成后会提示你确认安装。" => (
            "Download runs in the background without interrupting terminals or agents; you will be prompted before installing.",
            "下載過程完全在背景進行，不會影響目前執行中的終端機與智慧體；下載完成後會提示確認安裝。",
            "ダウンロードはバックグラウンドで行われ、稼働中のセッションには影響しません。完了後に確認します。",
        ),
        "你可以关闭此窗口继续工作，右下角会实时显示下载进度" => (
            "You can close this dialog and keep working; progress stays visible in the status bar",
            "您可以關閉此視窗繼續工作，右下角會即時顯示下載進度",
            "このウィンドウを閉じても作業を続けられます（ステータスバーに進捗表示）",
        ),
        "现在安装会关闭 CliDeck 并结束所有本地内置终端（Herdr 编排会话在后台保持存活）。强烈建议等当前 Codex / Claude 任务结束后再点击右下角安装。" => (
            "Installing now closes CliDeck and local embedded terminals (Herdr sessions stay alive in the background). Finish active agent tasks first if possible.",
            "現在安裝會關閉 CliDeck 並結束所有本地內建終端機（Herdr 編排工作階段在背景保持存活）。建議等待目前任務完成後再安裝。",
            "今すぐインストールすると CliDeck と内蔵ターミナルが終了します（Herdr セッションは維持）。進行中のタスク完了後の実行を推奨します。",
        ),
        "当前无活跃终端，点击下方按钮将安全退出 CliDeck 并启动安装向导覆盖升级，原有项目与设置不受影响。" => (
            "No active terminals. Click below to safely quit CliDeck and launch the upgrade installer; projects and settings are preserved.",
            "目前無活躍終端機，點擊下方按鈕將安全結束 CliDeck 並啟動安裝精靈覆蓋升級，原有專案與設定不受影響。",
            "稼働中のターミナルはありません。下のボタンで安全に終了し、設定とプロジェクトを保持したまま上書き更新します。",
        ),
        "请确认是否中断当前终端会话并安装更新" => (
            "Confirm closing active terminal sessions to install the update",
            "請確認是否中斷目前終端機工作階段並安裝更新",
            "稼働中のターミナルを終了して更新をインストールするか確認してください",
        ),
        "确认后将退出程序并启动安装向导" => (
            "Quits CliDeck and launches the installer wizard upon confirmation",
            "確認後將結束程式並啟動安裝精靈",
            "確認後にアプリを終了しインストーラーを起動します",
        ),
        "终端翡翠（黑曜石）" => ("Terminal Emerald (Obsidian)", "終端翡翠（黑曜石）", "ターミナルエメラルド（黒曜石）"),
        "Tokyo Night（深靛蓝）" => ("Tokyo Night (Deep Indigo)", "Tokyo Night（深靛藍）", "Tokyo Night（深靛藍）"),
        "Dracula（德古拉紫）" => ("Dracula (Neon Purple)", "Dracula（德古拉紫）", "Dracula（ネオンパープル）"),
        "Nord（北欧极地）" => ("Nord (Arctic Frost)", "Nord（北歐極地）", "Nord（北極フロスト）"),
        "Gruvbox Dark（复古暖调）" => ("Gruvbox Dark (Warm Retro)", "Gruvbox Dark（復古暖調）", "Gruvbox Dark（レトロ暖色）"),
        "Rosé Pine（暗夜玫瑰）" => ("Rosé Pine (Muted Plum)", "Rosé Pine（暗夜玫瑰）", "Rosé Pine（ローズパイン）"),
        "Solarized Light（护眼纸笺）" => ("Solarized Light (Warm Paper)", "Solarized Light（護眼紙箋）", "Solarized Light（ウォームペーパー）"),
        "GitHub Light（浅色清爽）" => ("GitHub Light (Crisp Light)", "GitHub Light（淺色清爽）", "GitHub Light（クリアライト）"),
        "已打开链接" => ("Opened link", "已開啟連結", "リンクを開きました"),
        "链接目标不存在：" => ("Link target not found: ", "連結目標不存在：", "リンク先が見つかりません："),
        "文档内锚点暂不支持自动跳转" => (
            "In-document anchor scrolling is not yet supported",
            "文件內錨點暫不支援自動跳轉",
            "文書内アンカーへの自動スクロールには未対応です",
        ),
        _ => return None,
    };
    match locale {
        Locale::ZhCn => None,
        Locale::En => Some(entry.0),
        Locale::ZhTw => Some(entry.1),
        Locale::Ja => Some(entry.2),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LOCALE_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn locale_switch_translates_core_strings_across_all_languages() {
        let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_locale("zh-CN");
        assert_eq!(tr("项目"), "项目");

        set_locale("en");
        assert_eq!(tr("项目"), "Projects");
        assert_eq!(tr("设置"), "Settings");
        assert_eq!(tr("拆出为独立标签"), "Detach to Standalone Tab");

        set_locale("zh-TW");
        assert_eq!(tr("项目"), "專案");
        assert_eq!(tr("设置"), "設定");

        set_locale("ja");
        assert_eq!(tr("项目"), "プロジェクト");
        assert_eq!(tr("设置"), "設定");

        set_locale("zh-CN");
    }

    #[test]
    fn herdr_grouping_and_terminal_reset_strings_cover_all_locales() {
        let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for (locale, project, agent, reset) in [
            ("zh-CN", "按项目", "按智能体", "重置终端状态"),
            ("en", "By Project", "By Agent", "Reset Terminal State"),
            ("zh-TW", "按專案", "按智慧體", "重設終端機狀態"),
            ("ja", "プロジェクト別", "エージェント別", "ターミナル状態をリセット"),
        ] {
            set_locale(locale);
            assert_eq!(tr("按项目"), project);
            assert_eq!(tr("按智能体"), agent);
            assert_eq!(tr("重置终端状态"), reset);
        }
        set_locale("zh-CN");
    }

    #[test]
    fn terminal_operation_strings_cover_all_locales() {
        let labels = [
            "查找选中内容",
            "导出终端输出",
            "同步输入",
            "同步输入到所有分屏",
            "关闭同步输入",
            "已开启多窗格同步输入",
            "已关闭多窗格同步输入",
            "清屏",
            "已导出终端日志：{filename}（路径已复制）",
            "终端会话不可用",
            "无法创建终端日志文件",
        ];
        for locale in [Locale::En, Locale::ZhTw, Locale::Ja] {
            for label in labels {
                let translated = lookup(locale, label)
                    .unwrap_or_else(|| panic!("missing {locale:?} translation for {label}"));
                assert!(!translated.is_empty());
                assert_ne!(translated, label, "{locale:?}: {label}");
            }
            let exported = lookup(locale, "已导出终端日志：{filename}（路径已复制）").unwrap();
            assert!(exported.contains("{filename}"));
        }
    }

    #[test]
    fn herdr_group_switcher_strings_cover_all_locales() {
        let _guard = LOCALE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        for (locale, herdr, group_project, group_agent, switcher, project_tip, agent_tip) in [
            (
                "zh-CN",
                "Herdr 活跃会话",
                "按项目分类",
                "按智能体分类",
                "切换 Herdr 会话分类方式",
                "当前：按项目分类 · 点击切换",
                "当前：按智能体分类 · 点击切换",
            ),
            (
                "en",
                "Herdr Sessions",
                "Group by Project",
                "Group by Agent",
                "Switch Herdr session grouping",
                "Grouping: By Project · Click to switch",
                "Grouping: By Agent · Click to switch",
            ),
            (
                "zh-TW",
                "Herdr 活躍工作階段",
                "按專案分類",
                "按智慧體分類",
                "切換 Herdr 工作階段分類方式",
                "目前：按專案分類 · 點擊切換",
                "目前：按智慧體分類 · 點擊切換",
            ),
            (
                "ja",
                "Herdr セッション",
                "プロジェクト別に分類",
                "エージェント別に分類",
                "Herdr セッション分類を切替",
                "現在：プロジェクト別 · クリックで切替",
                "現在：エージェント別 · クリックで切替",
            ),
        ] {
            set_locale(locale);
            assert_eq!(tr("Herdr 活跃会话"), herdr);
            assert_eq!(tr("按项目分类"), group_project);
            assert_eq!(tr("按智能体分类"), group_agent);
            assert_eq!(tr("切换 Herdr 会话分类方式"), switcher);
            assert_eq!(tr("当前：按项目分类 · 点击切换"), project_tip);
            assert_eq!(tr("当前：按智能体分类 · 点击切换"), agent_tip);
        }
        set_locale("zh-CN");
    }

    #[test]
    fn palettes_and_terminal_schemes_translate_across_all_locales() {
        for palette in crate::ui::theme::PALETTES {
            for locale in [Locale::En, Locale::ZhTw, Locale::Ja] {
                assert!(
                    lookup(locale, palette.label).is_some(),
                    "missing {locale:?} translation for palette label {:?}",
                    palette.label
                );
                assert!(
                    lookup(locale, palette.description).is_some(),
                    "missing {locale:?} translation for palette desc {:?}",
                    palette.description
                );
            }
        }
        for scheme in crate::ui::theme::TERMINAL_SCHEMES {
            if scheme.label.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)) {
                for locale in [Locale::En, Locale::ZhTw, Locale::Ja] {
                    assert!(
                        lookup(locale, scheme.label).is_some(),
                        "missing {locale:?} translation for terminal scheme {:?}",
                        scheme.label
                    );
                }
            }
        }
    }
}
