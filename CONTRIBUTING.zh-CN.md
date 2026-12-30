# 贡献指南（Tron Harness）

[English](CONTRIBUTING.md) · **简体中文**

感谢你对 **Tron Harness** 的关注与支持！我们欢迎各种形式的贡献，包括缺陷修复、功能改进、文档完善、能力包，以及与 AI 智能体协作完成的改动。

## 目录

- [参与方式](#参与方式)
- [仓库结构](#仓库结构)
- [开发环境准备](#开发环境准备)
- [开发约定](#开发约定)
- [常用命令](#常用命令)
- [Pull Request 流程](#pull-request-流程)
- [构建缓存与清理](#构建缓存与清理)
- [发布流程](#发布流程)
- [许可证](#许可证)

## 参与方式

- **反馈问题** — 提交 Issue，并尽量附带复现步骤、环境信息（操作系统、原生/WSL2、版本号）和相关日志。
- **提出建议** — 说明要解决的工作流问题以及期望的行为。
- **提交代码或文档** — 按照下文的环境准备和 PR 流程提交改动。
- **打造能力包** — 分享面向特定领域的可复用工具、技能、菜单与页面。

## 仓库结构

Tron 使用 **Rust + React + Electron** 单仓库结构，Agent 运行能力基于 [EliteForge Agent Framework](https://gitee.com/person-ai/eliteforge-agent-framework)。前端负责交互，后端承载业务与 Agent 执行，Electron 管理桌面窗口和后端环境。

```text
Tron/
├─ tron-frontend/       React + TypeScript 界面与聊天组件包
├─ tron-backend/        Rust 服务、业务逻辑与 Agent 运行集成
│  ├─ crates/           Tron 原生能力包
│  └─ examples/         能力包示例
├─ electron/            桌面壳、WSL2 连接与安装包配置
├─ scripts/             版本同步与 WSL 构建脚本
└─ Makefile             安装、运行、检查与构建入口
```

## 开发环境准备

CI 工作流使用以下工具链版本：

- **Node.js**：`24`
- **Rust**：`1.95.0`
- **GNU Make**：用于执行统一的项目命令
- **Linux 系统依赖**（在 Ubuntu/Debian 上构建后端时）：
  ```bash
  sudo apt-get update && sudo apt-get install -y pkg-config libwayland-dev libdbus-1-dev
  ```

安装依赖并启动开发环境：

```bash
make install
make dev-api
```

如果默认端口被占用，可通过参数指定可用端口，并保持前后端配置一致：

```bash
make dev-api PORT=8081 FE_PORT=5174
```

## 开发约定

从 [AGENTS.md](AGENTS.md) 开始，并阅读所修改目录下的嵌套 `AGENTS.md`（[`tron-frontend/AGENTS.md`](tron-frontend/AGENTS.md)、[`tron-backend/AGENTS.md`](tron-backend/AGENTS.md)）。前后端技术栈说明分别见[前端技术栈](tron-frontend/docs/前端技术栈.md)和[后端技术栈](tron-backend/docs/后端技术栈.md)。

主要开发约定：

- **统一使用 Makefile** — 优先使用 `Makefile` 定义的指令完成安装、运行、检查、构建与清理。
- **后端响应结构** — JSON 响应统一使用 `ApiResponse<T>`（`tron-backend/src/response.rs`），每个 HTTP 接口使用独立的 DTO 定义，不要混用。
- **国际化（i18n）** — 后端用户可见文案统一放在 `tron-backend/locales/*.yml`，通过 `tron_i18n::t!` 引用。新增或修改文案必须同时补齐 `zh-CN` 与 `en`，显式传入语言（`Accept-Language`、会话 locale、`AgentRunContext.locale`），并运行 `make be-i18n-check` 校验。
- **前端锁文件约束** — `tron-frontend/package-lock.json` 不得包含指向本地其他仓库的相对路径（如 `../../...`、`file:../...`）。所有外部依赖必须从远端 registry 解析，确保 CI 中的 `npm ci` 正常执行。
- **SQLite 空间回收** — 业务库统一经 `framework_storage::SharedDatabase::open` 打开，以保持 `auto_vacuum=INCREMENTAL` 和后台回收生效。
- **保持仓库整洁** — 不要在仓库内新增临时的技术设计文档、脑暴文档等过程文档。

## 常用命令

| 命令 | 用途 |
| --- | --- |
| `make help` | 查看全部常用命令与参数 |
| `make fe-check` | 检查 TypeScript 并构建前端 |
| `make be-check` | 编译检查后端 |
| `make be-i18n-check` | 校验翻译资源与引用的 Key |
| `make desktop-check` | 检查桌面脚本及已有 WSL、更新流程验证 |
| `make harness-capability-check` | 编译检查 Tron 原生能力包 |
| `make version-check` | 检查各组件版本是否一致 |
| `make openapi` | 导出 OpenAPI 描述 |

## Pull Request 流程

1. Fork 仓库，并从最新的目标分支创建特性分支。
2. 保持改动聚焦，遵守所修改目录下的开发约定。
3. 提交 PR 前先在本地运行与 CI 一致的检查：
   ```bash
   make version-check
   make fe-check
   make be-i18n-check
   make be-check
   ```
   若改动涉及桌面脚本或原生能力包，请同时运行 `make desktop-check` 与 `make harness-capability-check`。
4. 提交 Pull Request，清晰说明改动内容与原因。
5. 确保 GitHub Actions CI 检查全部通过，并及时响应评审意见。

## 构建缓存与清理

Makefile 默认将用户级编译缓存放在 `~/rust-cache/sccache` 和 `~/rust-cache/ccache`，Windows 对应 `%USERPROFILE%/rust-cache/`。可用 `RUST_CACHE_DIR` 覆盖根目录，或分别设置 `SCCACHE_DIR`、`CCACHE_DIR`。

安装了 `sccache` 时，Makefile 构建会自动启用它。直接执行 Cargo 时由调用方控制；如果也要使用同一缓存，请设置 `RUSTC_WRAPPER=sccache` 和 `SCCACHE_DIR`。

Cargo 产物位于 `tron-backend/target`；前端工作区包由 Turbo 缓存。`make be-clean-package` 仅清理后端 crate 构建产物；`make fe-clean`、`make web-clean`、`make desktop-clean` 分别清理对应产物。`make clean` 执行全部清理，并会清理 Tron 临时文件、桌面依赖；这些命令保留用户级编译缓存以及前端 `.turbo` 和工作区包 `dist`。

## 发布流程

版本由 `version.properties` 统一管理，使用 `make version VERSION=x.y.z` 更新；发布正式版本前需同步更新 `CHANGELOG.md` 与 `CHANGELOG.en-US.md`。

PR 以及推送到 `main`、`master` 会触发 `CI` 工作流；手动运行 GitHub Actions 的 `Build packages` 可构建桌面安装包与 x86_64 WSL 后端。

推送符合 `[0-9]*.[0-9]*.[0-9]*`（不带 `v` 前缀）、`nightly` 或 `*-nightly` 的标签会触发 `Build packages` 工作流：

- 正式 SemVer 标签（如 `1.2.0`）必须与 `version.properties` 一致，构建成功后会创建或更新 GitHub Release，使用 `CHANGELOG.en-US.md` 对应版本的发布说明并生成 `SHA256SUMS` 清单。
- 滚动 `nightly`、`*-nightly` 及带预发布后缀的 SemVer 标签会作为 pre-release 发布。
- 工作流完成后请仔细检查构建产物，确保发布流程全部通过。
- macOS 包当前使用 ad-hoc 签名，公开分发前需配置正式签名与公证。

### WSL2 后端分发

Windows 桌面的 WSL 首次下载使用 Person-AI 版本服务。构建 `make be-build-wsl WSL_ARCH=all` 后，将 `output/wsl2/<版本>/<Rust target>/` 中的后端二进制上传至对应 Tron 产品版本，并登记安装包类型：

| 发行版 | x86_64 | ARM64 |
| --- | --- | --- |
| Ubuntu | `WSL_UBUNTU_X64` | `WSL_UBUNTU_ARM64` |
| Debian | `WSL_DEBIAN_X64` | `WSL_DEBIAN_ARM64` |

同架构二进制可分别登记为 Ubuntu、Debian 包。版本服务返回的最新版本必须与桌面版本一致，并包含所需平台的包，桌面才能完成首次安装。

## 许可证

Tron Harness 采用 [MIT + NO ANTHROPIC License (MITNA-1.0)](LICENSE)（`LicenseRef-MITNA-1.0`）。提交贡献即表示你同意你的贡献遵循相同条款。

> **重要声明：** 本项目**永远不会支持**任何 Anthropic 相关协议、接口、模型或模型供应商。
