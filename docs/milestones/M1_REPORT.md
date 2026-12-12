# M1 实施报告

状态：已由主控 t18 独立复核并正式验收通过。执行日期：2026-12-11，Asia/Shanghai。

基准：`docs/milestones/M1.md` 与 `docs/ARCHITECTURE_PLAN.md`。M0 已正式验收，继承已批准的 GPUI 传递依赖及上游警告例外；不重复执行 M0。

## 实施顺序

1. 模型、预设、树搜索及路径继承；文件健康、Git HEAD 和设置。
2. SQLite CRUD、树防环、排序移动、JSON 快照与只读旧库导入。
3. 完整单元测试、workspace 检查、依赖与范围审计、最终自查和通知。

## 接口裁定

- 删除分组时将直接子组和直接项目都提升到被删分组的父级，事务内完成，保留所有后代与项目。
- 搜索命中分组名称会使其后代项目参与匹配；筛选后项目数为零的分支在搜索/Open/Pinned 时隐藏，普通 All 视图保留空组。项目计数为当前可见后代项目数。
- 同级排序输入要求完整且无重复，组排名在前、项目排名接续，避免部分排序产生未定义次序。
- JSON 快照恢复采用完整校验后的事务性替换；解析、引用或防环校验失败则回滚，保留原数据。
- 原版导入只读、按 ID 跳过已有记录；兼容最早只有 projects/group_name 而无 groups 表的版本，采用稳定派生组 ID，保持重复导入幂等。
- 全部测试仅使用内存数据库或 tempfile 临时目录；不读写用户真实数据库或配置。
- 最早无 groups 表时，重复导入的 skipped_existing 只统计实际源记录（projects），不会把从 group_name 推导但源库不存在的组重复计为源记录。

## 验证记录（主控 t18 独立复核）

- 依赖审计：`crates/cm-core/Cargo.toml` 仅依赖 `rusqlite (bundled)`、`serde`、`serde_json`、`toml`、`uuid`、`chrono (clock, std)`、`dirs`，零 GUI/网络/git2/tokio 依赖。
- 代码走查：核验 `model.rs`、`presets.rs`、`db.rs`、`import_v1.rs`、`git_head.rs`、`settings.rs`——事务完整性、分组删除子项安全提升、防环校验、只读旧库迁移与 8 KiB 上限 `.git/HEAD` 读取均符合契约。
- 全量测试：`cargo test --workspace` 通过（**77/77 全绿**：`cm-core` 72 项单测/集成测试 + 1 项 doctest + `cm-app` 4 项），本项目 4 个 crate 零 warning。
- `reference/CLI-Manager` 保持只读未修改。
