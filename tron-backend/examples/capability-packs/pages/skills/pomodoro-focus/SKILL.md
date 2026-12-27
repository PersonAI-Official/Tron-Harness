---
name: pomodoro-focus
description: 使用番茄专注工作台（Pomodoro Focus）的番茄钟工具开始、查询、暂停和重置专注计时。用户提到番茄钟、专注计时、番茄工作法、休息计时，或想把当前任务拆成专注时段时使用。
metadata:
  version: 1.0.1
---

# 番茄专注工作台

这个能力包提供四个沙箱化（WASM）的番茄钟工具，和一个只属于本包的「番茄钟助手」内部 Agent。计时状态保存在能力包的 WASM 实例内，由后台按墙钟时间懒计算：即使没有界面打开，`pomodoro_status` 也会反映已经流逝的时间。

工具在对话中的调用名带有包命名空间：`example.pomodoro-focus__pomodoro_start`、`example.pomodoro-focus__pomodoro_status`、`example.pomodoro-focus__pomodoro_pause`、`example.pomodoro-focus__pomodoro_reset`。如果当前 Agent 已绑定本包工具，直接调用即可；如果工具列表里没有它们，请让用户在「Agent 管理」中为本 Agent 勾选「番茄专注」分类或本包工具（本包的专属 Agent 默认已绑定）。

## 工具

- `pomodoro_start`（命令）：开始或重新开始一段专注。参数 `minutes` 可选（1–180，默认 25，也默认沿用上次的专注长度），`breakMinutes` 可选（1–60，默认 5）。**暂停时**不带 `minutes` 调用会从暂停点继续剩余时间；带 `minutes` 则按新的专注时段重新开始。专注结束后自动记一次 `completedSessions`，并立刻进入休息阶段；休息结束后回到空闲的专注计时。
- `pomodoro_status`（查询）：返回当前 `phase`（`focus` / `break`）、`running`、`remainingSeconds`、`durationSeconds`、`completedSessions`、`startedAt`（Unix 秒，空闲时为 null）、`focusMinutes`、`breakMinutes`、`progress`、`summary`。回答任何关于当前计时的问题前先调用它。
- `pomodoro_pause`（命令）：暂停，保留剩余时间与已完成次数；再次调用 `pomodoro_start` 且不传 `minutes` 会从暂停点继续剩余时间（传 `minutes` 则开始新的专注时段）。
- `pomodoro_reset`（命令）：回到空闲的专注状态，保留 `completedSessions`；传 `clearStats: true` 时同时清零完成次数。

## 使用约定

1. 用户说「启动一个 25 分钟番茄钟」时调用 `pomodoro_start`，把 `minutes` 设为 25；没有说明时长就用默认 25。用户说「休息一下」时可以用 `pomodoro_start` 开始新的专注时段，或在理由充分时说明当前休息状态。
2. 工具返回内容包含 `summary` 与结构化字段。回答时复述真实的 `remainingSeconds`（换算成分钟/秒）、`phase` 和 `completedSessions`，不要编造。
3. 用户要求「看看还剩多久」「现在是什么状态」时先调用 `pomodoro_status`；不要凭上一次回答猜测。
4. 暂停用 `pomodoro_pause`；重置用 `pomodoro_reset`。重置统计是破坏性操作，先得到用户明确同意再传 `clearStats: true`。
5. 工具报错（例如 `minutes` 超出 1–180）时如实说明并给出合法范围，不要反复用同一参数重试。
6. 一次只保持一个番茄钟计时：暂停时不带 `minutes` 的 `pomodoro_start` 是续跑；带 `minutes` 的 `pomodoro_start` 会替换当前专注时段。重复调用前先确认用户意图。

## 与界面联动

- 顶栏倒计时胶囊、可拖拽的专注浮窗、侧栏今日专注微件、主工作台与起始页卡片都订阅同一个后端状态；工具调用完成后通过 SSE `tool.completed` 事件即时刷新。
- 工具结果卡片由 `chat.tool-card` 插槽渲染，原始 JSON 可通过「查看原始 JSON」回退查看。
- 右侧「专注任务」面板读取 `/api/v1/tasks`，首次使用时宿主会弹出原生权限确认（`host.tasks.read`）。用户拒绝后不要绕过权限；可在能力包详情页或专注设置页重新授予。
- 「专注设置」页可在本地调整专注时长、休息时长与每日目标；开始计时时会按设置传入 `minutes` / `breakMinutes`。
