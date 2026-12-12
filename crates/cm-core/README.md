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

- `Database::open_data_dir(Some(path))` 支持便携目录；未传目录时按 `CLI_MANAGER_V2_DATA_DIR`、`~/.cli-manager-v2/` 的顺序解析。数据库名为 `cli-manager-v2.db`。
- `Group::new` / `Project::new` 生成 UUID v4 和 UTC RFC3339 时间；`create_*` / `update_*` 使用调用者提交的完整记录。`set_project_pinned` / `move_project` 会更新 `updated_at`，手动 `update_project` 按记录原样保存时间字段。
- 所有修改接口接收 `&mut Database`。不存在的修改目标返回 `CoreError::NotFound`；重复 ID、非法引用、分组环和无效环境 JSON 都会返回错误。
- 删除分组会把直接项目和子组提升到原父组，保留后代。多条写入操作在 SQLite 事务中完成。
- `reorder_siblings` 需要给出指定父级下所有组 ID 和项目 ID，各出现一次；组从 0 排序，项目接续其后。同级显示仍按 `(sort_order, name.to_lowercase())` 排序。
- JSON 快照是 `{ "version": 1, "groups": [...], "projects": [...] }`。`import_json` 是完整替换恢复：校验失败或事务执行失败均保留恢复前的数据。显式空数组可恢复空工作区。
- `Database::import_v1(path)` / `import_v1::import_v1` 以 SQLite 只读标志打开旧库，按 ID 跳过目标已有记录；返回导入数量、冲突跳过数、SSH 跳过数。缺列使用默认值，悬空组引用提升到根。旧库损坏、引用环、无效环境 JSON 或未知路径模式会使本次导入整体失败并回滚。
- 最早只有 `projects.group_name` 的旧库会推导稳定组 ID；`skipped_existing` 只统计实际读到的源记录。`detect_legacy_databases` 按用户目录、APPDATA、LOCALAPPDATA 探测常见旧库路径。
- `AppSettings::load(path)` / `save(path)` 读写 TOML；缺失文件返回默认设置，缺失字段按默认值补齐，无效 TOML 或设置值返回错误。保存先写同目录临时文件，再 rename 替换，并清理失败时的临时文件。
- `read_git_branch` 最多检查起始目录及 4 个祖先；遇到 `.git` 后停止向上搜索，支持目录或 `gitdir:` 文件，只读取最多 8 KiB 的 HEAD。不会启动 git 进程。
- `build_project_tree` 搜索项目名、CLI、有效路径和祖先组名；Open/Pinned 过滤不会保留没有可见项目的分支，普通 All 视图保留空组。`project_count` 为当前可见的后代项目数。

运行 `cargo test -p cm-core` 验证。本模块测试只使用内存 SQLite 或 tempfile，不操作用户的真实数据目录。
