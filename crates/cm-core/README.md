# cm-core

同步、零 GUI、零网络的核心数据层。M1 仅存储 `groups` / `projects` 两张表；所有文件操作均使用调用者提供的路径或明确解析的数据目录。

```rust
use cm_core::{db::Database, model::{Group, Project}};

# fn example() -> cm_core::Result<()> {
let mut database = Database::open_in_memory()?;
let group = Group::new("Tools");
database.create_group(&group)?;

let mut project = Project::new("Compiler", "C:/code");
project.group_id = Some(group.id.clone());
project.cli_tool = "codex".into();
database.create_project(&project)?;

let backup = database.export_json()?;
database.import_json(&backup)?;
# Ok(())
# }
```

- `Database::open_data_dir(Some(path))` 支持便携目录；未传目录时按 `CLIDECK_DATA_DIR`、`TERMDECK_DATA_DIR`、`CLI_MANAGER_V2_DATA_DIR`、`~/.clideck/` 的顺序解析。数据库默认名为 `clideck.db`（兼容读取既有 `termdeck.db` / `cli-manager-v2.db`）。
- `Group::new` / `Project::new` 生成 UUID v4 和 UTC RFC3339 时间（`model::now_timestamp()`）；`create_*` / `update_*` 使用调用者提交的完整记录。`set_project_pinned` / `move_project` 会更新 `updated_at`，手动 `update_project` 按记录原样保存时间字段。
- 所有修改接口接收 `&mut Database`。不存在的修改目标返回 `CoreError::NotFound`；重复 ID、非法引用、分组环、控制字符与无效环境 JSON 都会返回错误。
- 删除分组会把直接项目和子组提升到原父组，保留后代。多条写入操作与 schema 迁移均在 SQLite 事务中完成。
- `reorder_siblings` 需要给出指定父级下所有组 ID 和项目 ID，各出现一次；组从 0 排序，项目接续其后。同级显示仍按 `(sort_order, name.to_lowercase())` 排序。
- JSON 快照是 `{ "version": 1, "groups": [...], "projects": [...] }`。`export_json_to_file` 使用同目录临时文件 + `sync_all` + Windows 重试原子落盘；`import_json` 是完整替换恢复：校验失败或事务执行失败均保留恢复前的数据。显式空数组可恢复空工作区。
- `Database::import_v1(path)` / `import_v1::import_v1` 以 SQLite 只读标志打开旧库，按 ID 跳过目标已有记录；返回导入数量、冲突跳过数、SSH 跳过数。缺列使用默认值，悬空组引用提升到根。旧库损坏、引用环、无效环境 JSON 或未知路径模式会使本次导入整体失败并回滚。
- `AppSettings::load_or_recover(path)` / `SnippetStore::load_or_recover(path)` 在配置损坏时自动重命名备份 `.corrupt.<timestamp>` 并回落默认值返回启动告警，不阻断启动；所有持久化保存（`settings.toml` / `snippets.json` / `workspace_session.json`）统一经由 `atomic_file::write_atomic` 原子写入。
- `linked_dirs` 提供跨项目关联文件夹校验、共享目录聚合与零提权原生 Win32 `DeviceIoControl(FSCTL_SET_REPARSE_POINT)` NTFS 目录联接点管理，并自动写入私有 `.git/info/exclude` 而不修改 `.gitignore`。
- `read_git_branch` 最多检查起始目录及 4 个祖先；遇到 `.git` 后停止向上搜索，支持目录或安全 `gitdir:` 文件（拒绝 UNC/设备路径与非法分支名），只读取最多 8 KiB 的 HEAD，不启动 git 进程。
- `build_project_tree` 搜索项目名、CLI、有效路径和祖先组名；Open/Pinned 过滤不会保留没有可见项目的分支，普通 All 视图保留空组。`project_count` 为当前可见的后代项目数。

运行 `cargo test -p cm-core` 验证。本模块测试只使用内存 SQLite 或 tempfile，不操作用户的真实数据目录。
