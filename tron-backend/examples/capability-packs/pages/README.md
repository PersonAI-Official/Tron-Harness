# 番茄专注工作台 · Pomodoro Focus

Tron 的端到端参考能力包（`example.pomodoro-focus`）：一个沙箱化的 WASM 番茄钟后端 +
一个自带专属内部 Agent + 一份 Skill + **全部 11 个原生插槽** + 一个 `mode: "iframe"`
整页详情页。它同时是 `tron/surfaces.json`、`tron/agents.json`、`tron/navigation.json`
以及 `window.__TRON_UI_RUNTIME__` 写法的活参考。

## 目录

```text
pages/                         ← 真正被打包（zip）的能力包根目录
  manifest.json
  README.md
  skills/pomodoro-focus/SKILL.md
  tron/surfaces.json           ← version 1 的插槽声明（entry/style/13 个 surface）
  tron/agents.json             ← version 1 的专属内部 Agent（隔离模式）
  tron/navigation.json         ← 2 个 PackPage + 1 个 Widget（pack:…/focus-widget）
  ui/client.js                 ← 单文件 ES module，window.__TRON_UI_RUNTIME__；12 个原生组件
  ui/client.css                ← 仅使用宿主主题 CSS 变量
  ui/details.html              ← iframe 页面：普通 <form onSubmit> + 内联 JS + MessageChannel 桥
  wasm/pomodoro.wasm           ← wasm32-wasip2 组件（由下方源码构建后复制）
pomodoro-wasm/                 ← WASM 源码（不打包，避免 zip 体积膨胀）
  Cargo.toml  src/lib.rs  Cargo.lock
```

`manifest.json.resources` 只列出**文件**（`manifest.json` 本身和 `skills` 目录由框架按
`skills: ["skills"]` 单独校验）；`tron/surfaces.json` 中的 `entry`、`style` 与所有 `ui/*`
静态资源都在 `ui/` 下并且出现在 `resources` 里。`pomodoro-wasm/` 在 `pages/` 之外，
因此 `build_capability_archive` 不会把它或 `target/` 打进 zip。

## 快速开始

```sh
# 一条命令：重编 pomodoro-wasm → 复制新产物到 pages/wasm/pomodoro.wasm →
# 校验 tron/{surfaces,agents,navigation}.json → 打包 zip
cd Tron
make capability-pages-example
# → output/capability-pages-example.zip
```

`examples/package_pages.rs` 会先以 `cargo build --target wasm32-wasip2 --release`
重编 `pomodoro-wasm`（不会打包旧 `.wasm`），然后按 Tron 后端接受的形状校验
`tron/surfaces.json`、`tron/agents.json`、`tron/navigation.json`（包括导航
目标必须落在已声明的插槽上），最后才交给 Framework 的
`build_capability_archive` 写 zip。失败时不会覆盖旧 zip。

在 Tron 的「设置 → 能力包」里导入 `output/capability-pages-example.zip` 并启用。
升级时修改 `manifest.json.version` 后重新打包；已安装版本不可变。

> 需要 Rust 的 `wasm32-wasip2` target：`rustup target add wasm32-wasip2`。
> WASM crate 以 path 依赖引用本仓库的
> `eliteforge-agent-framework/crates/framework/eliteforge-agent-capability-wasm-sdk`，
> 自身带空的 `[workspace]` 表，不进入 Tron 的构建图。

## WASM 后端工具（Tier 2b）

`wasm/pomodoro.wasm` 实现 `tron:capability@1.0.0` 的 `tool-provider`，在 WASM 线性内存中
维护一份番茄钟状态机（`phase` `focus`/`break`、`running`、`remainingSeconds`、
`durationSeconds`、`completedSessions`、`startedAt`）。宿主对每个活跃实例复用同一个
wasmtime store，所以状态在多次工具调用之间保留；每个调用都按墙钟时间懒推进
（`pomodoro_status` 也能反映无人看管期间流逝的时间）。

| 工具 | 类型 | 参数 | 行为 |
| --- | --- | --- | --- |
| `pomodoro_start` | command | `minutes?` 1–180（默认 25 或上次时长），`breakMinutes?` 1–60（默认 5） | 开始/重启一段专注。**暂停时**不带 `minutes` 调用 = 继续剩余时间；带 `minutes` = 开始新的专注时段。专注归零 → `completedSessions + 1` 并自动进入休息；休息结束 → 回到空闲专注。 |
| `pomodoro_status` | query | 无 | 返回 `{phase, running, remainingSeconds, durationSeconds, completedSessions, startedAt, focusMinutes, breakMinutes, progress, now, summary}`。 |
| `pomodoro_pause` | command | 无 | 暂停，保留剩余时间；`pomodoro_start`（不带 minutes）继续。 |
| `pomodoro_reset` | command | `clearStats?` 默认 false | 回到空闲的全长专注计时，默认保留 `completedSessions`；`clearStats: true` 时清零。 |

Agent 对话中看到的调用名带包命名空间：
`example.pomodoro-focus__pomodoro_start` / `__pomodoro_status` / `__pomodoro_pause` /
`__pomodoro_reset`（WasmToolProvider 的 namespace 是 manifest id）。

前端 `ui/client.js` 直调的是 surfaces 端点（无需 `manifest.tools` 声明）：

```text
POST /api/v1/capabilities/packs/example.pomodoro-focus/tools/pomodoro_start/invoke
     body: { "arguments": { "minutes": 25, "breakMinutes": 5 } }
  →  data: { toolName: "…__pomodoro_start", callName: "…__pomodoro_start", ok: true, output: <状态 JSON> }
```

并订阅 `GET /api/v1/capabilities/packs/example.pomodoro-focus/events` 的 SSE
（`tool.completed` / `pack.invalidated`）。任何入口（包括对话里的番茄钟助手）完成一次
番茄钟工具调用，所有插槽都会通过 SSE 即时刷新倒计时。

## 11 个原生插槽（13 个 surface）

| slot | surface id | 组件与行为 |
| --- | --- | --- |
| `page`（native，keepAlive） | `dashboard` | 工作台：圆环倒计时、开始/暂停/继续/重置、快捷时长、今日统计、专注任务、笔记、iframe 详情页入口、助手入口；写入 `ctx.context.setPageContext`。 |
| `page`（iframe） | `details` | `ui/details.html`：无 action/method 的普通 `<form onSubmit>` + `preventDefault`，内联 JS，经 `window.tronPage.request` 调工具、`setPageContext`/`openAssistant`；CSP 下无外部请求。 |
| `topbar.action` | `topbar-pill` | 顶栏实时倒计时胶囊；按 phase/running 变色，点击进入工作台。 |
| `shell.overlay` | `float-timer` | 使用宿主 `ctx.ui.FloatingPanelFrame`（带拖拽、缩放、位置持久化），不可用时回退到自带的轻量拖拽框；可隐藏/在设置页恢复。 |
| `sidebar.widget` | `focus-widget` | 侧栏「今日专注」：完成数 / 每日目标、进度、状态、开始/暂停按钮。 |
| `right-panel.tab` | `task-focus` | scopes = global/chat/topic/task；`ctx.api.request("/api/v1/tasks")`（首次触发宿主 `host.tasks.read` 原生授权弹窗），列出任务、设为当前专注任务、带入对话（草稿不自动发送）；拒绝/失败给出重试与说明。 |
| `bottom-panel.tab` | `event-log` | 实时事件日志：SSE `tool.completed`、`pack.invalidated`、本地 `note.saved` / `task.focus`，可清空、可手动同步。 |
| `workspace.home` | `home-card` | 起始页卡片：15/25/45 分钟一键开始、今日目标进度、打开工作台/问助手。 |
| `settings.page` | `settings` | 专注/休息时长、每日目标（localStorage，下次 start 生效）；重置/清空统计；浮窗开关；重新触发任务授权；笔记管理；助手入口。 |
| `chat.composer.action` | `composer-chip` | 「专注上下文」：`ctx.chat.insertDraft(..., "append")` + `ctx.chat.attachContext(...)`，**不自动发送**；旁边可开助手预填。 |
| `chat.tool-card` | `tool-card` | `matchTools` = 4 个完整 WASM 调用名（`example.pomodoro-focus__pomodoro_*`，精确匹配）；富卡片渲染阶段/剩余时间/进度/完成数/开始时间；宿主自动提供「查看原始 JSON」回退。 |
| `chat.message.action` | `note-action` | `messageRoles: ["user","assistant"]`、`placement: "actions"`；把消息内容存入本机专注笔记，按钮变为「已记笔记」，可在设置页查看/删除。 |
| `chat.message.action`（addon） | `note-addon` | `messageRoles: ["assistant"]`、`placement: "addon"`；助手回复下方的可折叠内联抽屉，展开后预览回复并可一键「保存这条回复」到同一份专注笔记。 |

`surfaces.json.permissions` = `["tools.call","agent.read","host.tasks.read","host.chat.run"]`，
与 `manifest.json.permissions` 完全一致（必须是其子集）。其中只有 `host.tasks.read`
（`GET /api/v1/tasks`）会触发宿主原生授权；`host.chat.run` 供 `ctx.chat.*` 桥使用；
`tools.call` 覆盖本包 invoke；没有任何 http/storage 等 WASM 沙箱权限需求。

## 自带 Agent 与 Skill

- `tron/agents.json`：`isolatePackCapabilities: true`，一个 `code: "pomodoro-coach"` 的
  「番茄钟助手 / Pomodoro Coach」，`bindPackTools/bindPackMcp/bindPackSkills` 均为 true。
  激活后宿主创建最终 code `pack-example-pomodoro-focus-pomodoro-coach` 的平台内部 Agent，
  仅绑定本包工具与 `pomodoro-focus` Skill；停用/卸载时联动禁用/删除，且不与 `main-agent`
  的全局工具/技能继承互相污染。
- `skills/pomodoro-focus/SKILL.md`：工具语义、何时先查 `pomodoro_status`、暂停/继续/重置
  约定、与插槽的联动说明。通过 Tron skill 校验（frontmatter `metadata.version` 为字符串）。

## 导航

`tron/navigation.json` 声明域 `POMODORO_FOCUS` 与 3 个菜单：

- `POMODORO_DASHBOARD` → `PackPage` `dashboard`
- `POMODORO_DETAILS` → `PackPage` `details`
- `POMODORO_TODAY_WIDGET` → `Widget` `pack:example.pomodoro-focus/focus-widget`（侧栏展开内嵌 / 折叠 Flyout）

`PackPage` 的 `pageCode` 只写本包 surface id，包身份由宿主限定；Widget 的
`pack:<packId>/<surfaceId>` 会被宿主重写到本包前缀。

## 本地状态与隐私

- 计时状态只存在本包 WASM 实例内；前端不持久化倒计时。
- 设置、专注笔记、上次聚焦任务存在宿主同源 `localStorage`，键前缀
  `tron.capability.example.pomodoro-focus.*`；可在设置页清空。
- iframe 页面没有任何网络访问（`connect-src 'none'`、`form-action 'none'`），工具调用与
  `setPageContext` 均经 `window.tronPage` 的 MessageChannel RPC 代理给宿主。
- 前端不接触凭证；所有请求走 `ctx.api.request` 的宿主管控通道与权限分类。
