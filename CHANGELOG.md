# 升级日志

每次发布在条目顶部添加 `## [版本号] - YYYY-MM-DD`，版本号须与
`version.properties` 的 `revision` 一致。条目内使用三级标题和 Markdown 列表；
应用构建时打包全部已发布版本，按版本号从新到旧排列，随安装包离线提供。
启动提醒只展示当前版本，设置入口展示全部版本。中文维护在本文件，
英文维护在 `CHANGELOG.en-US.md`；两份文件须包含相同的版本条目，弹窗随界面语言切换。

当前条目 `0.1.0-nightly` 是 Agent Framework 与 Tron 全库架构重构的早期预览（Nightly）基线；
重构前的历史条目已全部移除，不随安装包提供。

## [0.1.0-nightly] - 2026-12-16

### 数据库架构

- **零物理外键**：Framework 核心表与 Tron 全部业务表不再声明 `FOREIGN KEY` / `REFERENCES ... ON DELETE`，仅保留逻辑外键列与复合索引；关联数据的清理与校验由存储层在同一事务内显式级联完成。
- **零 SQLite 方言私有 SQL**：移除 `json_extract`、`json_set`、`json_each`、`json_valid`、`strftime` 以及包含 JSON 函数的触发器；需要在 SQL 中过滤、排序、聚合或局部更新的字段全部抽离为规范化标量列，纯透传负载保留为 `TEXT` JSON 列并由 Rust 反序列化。DDL 与连接层方言严格隔离在存储适配器内部，为 PostgreSQL 能力包直接就绪。
- **物理三分法**：核心业务与 Agent 主库（`tron.db`）、高频可观测性独立库（`telemetry.db`，带 TTL 清理）、大文件与大结果（本地文件系统 `artifacts/`）分开存储。

### Framework 与 Tron 存储边界

- **存储访问全部经由 Framework 契约**：`tron-backend` 不再通过 `host.shared_database()` 对 `ef_*` / `ef_telemetry_*` 表执行裸 SQL 或跨库 `JOIN`；Agent 会话、Run、历史、交互、上下文、摘要、大对象、指标与链路的访问 100% 通过 `eliteforge-agent-core` / `contracts` 的抽象 Trait 执行。
- **TelemetryStore 标准化**：链路过滤、根 Span 查询、按 workspace / session / agent 属性统计与祖先回溯纳入 `TelemetryStore` 标准方法，内部以关系型属性索引表实现，取代宿主侧的 `json_extract` 函数索引与 SQLite 直连。

### 单一数据源与活跃态 Checkpoint

- **活跃态 Checkpoint**：`ef_run_checkpoints` 只保留运行中或等待审批的活跃态游标，Run 进入终态时在同一事务内删除，空闲时恒为 0 行。
- **消息与工具调用为唯一数据源**：`ef_messages` + `ef_tool_calls` 同时服务 UI 展示与模型上下文，新增 `model_context_json` 列实现供应商私有上下文的物理隔离。
- **移除冗余表**：彻底删除 `ef_events`、`ef_conversations` 与 `ef_history_transcript_spans`。

### Schema 与短期记忆

- **单一规范化建表脚本**：`tron-backend/migrations/nightly.sql` 取代 `0001`–`0017` 增量迁移，同时清除历史遗留表、全部触发器与方言 `CHECK` 约束。
- **短期记忆检视与实时推送**：新增 `context_snapshots` 表（配合 `context_snapshot_blobs` 内容寻址去重，按会话仅保留最近若干条），取代 `ef_events('tron.context-view')`；AG-UI 实时 SSE 改为纯内存 `ProtocolBuffer`，不再落库回放。

### 发布与升级

- **Nightly 预发布通道**：产品版本为 `0.1.0-nightly`，由滚动 `nightly` Tag 或 `*-nightly` Tag 触发构建，GitHub Release 标记为预发布（`--prerelease`）并命名为 `Nightly (0.1.0-nightly)`；正式版 Tag 仍须与 `version.properties` 一致，并发布为非预发布版本。
- **不兼容历史数据**：本次重构不提供数据迁移，升级前请先清空 `~/.tron` 目录再重新初始化。
