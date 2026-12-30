# Contributing to Tron Harness

**English** · [简体中文](CONTRIBUTING.zh-CN.md)

Thank you for your interest in contributing to **Tron Harness**! We welcome contributions of all kinds—bug fixes, features, documentation, capability packs, and changes built together with AI agents.

## Table of Contents

- [Ways to Contribute](#ways-to-contribute)
- [Repository Overview](#repository-overview)
- [Development Setup](#development-setup)
- [Development Conventions](#development-conventions)
- [Common Commands](#common-commands)
- [Pull Request Workflow](#pull-request-workflow)
- [Build Caches and Cleanup](#build-caches-and-cleanup)
- [Release Process](#release-process)
- [License](#license)

## Ways to Contribute

- **Report bugs** — Open an issue with clear reproduction steps, environment details (OS, native vs. WSL2, version), and relevant logs.
- **Suggest improvements** — Describe the workflow problem you are solving and the expected behavior.
- **Submit code or documentation** — Follow the setup and pull request workflow below.
- **Build capability packs** — Share reusable tools, skills, menus, and pages for specific domains.

## Repository Overview

Tron is a single repository built with **Rust + React + Electron**; agent execution is powered by the [EliteForge Agent Framework](https://gitee.com/person-ai/eliteforge-agent-framework). The frontend handles interaction, the backend carries business logic and agent execution, and Electron manages desktop windows and the backend environment.

```text
Tron/
├─ tron-frontend/       React + TypeScript interface and chat component packages
├─ tron-backend/        Rust services, business logic, and agent runtime integration
│  ├─ crates/           Tron native capability packs
│  └─ examples/         Capability pack examples
├─ electron/            Desktop shell, WSL2 connection, and installer configuration
├─ scripts/             Version sync and WSL build scripts
└─ Makefile             Entry points for install, run, check, and build
```

## Development Setup

The CI workflow uses the following toolchain versions:

- **Node.js**: `24`
- **Rust**: `1.95.0`
- **GNU Make**: required to run unified project commands
- **Linux system libraries** (for backend builds on Ubuntu/Debian):
  ```bash
  sudo apt-get update && sudo apt-get install -y pkg-config libwayland-dev libdbus-1-dev
  ```

Install dependencies and start the development servers:

```bash
make install
make dev-api
```

You can override default ports when they are already in use while keeping frontend and backend configurations aligned:

```bash
make dev-api PORT=8081 FE_PORT=5174
```

## Development Conventions

Start with [AGENTS.md](AGENTS.md) and read the nested `AGENTS.md` files in the directories you modify ([`tron-frontend/AGENTS.md`](tron-frontend/AGENTS.md), [`tron-backend/AGENTS.md`](tron-backend/AGENTS.md)). For architecture and stack details, see the [frontend stack](tron-frontend/docs/前端技术栈.md) and the [backend stack](tron-backend/docs/后端技术栈.md).

Key conventions to follow:

- **Makefile entry points** — Prefer `Makefile` targets for install, dev, check, build, and cleanup tasks.
- **Backend API responses** — Return JSON responses using `ApiResponse<T>` (`tron-backend/src/response.rs`), and define dedicated DTOs per HTTP endpoint instead of reusing unrelated structs.
- **Internationalization (i18n)** — Store user-facing backend strings in `tron-backend/locales/*.yml` and reference them via `tron_i18n::t!`. Add both `zh-CN` and `en` entries for any new or updated key, pass locale explicitly (`Accept-Language`, session locale, `AgentRunContext.locale`), and verify with `make be-i18n-check`.
- **Frontend lockfile integrity** — Never commit local relative paths (such as `../../...` or `file:../...`) in `tron-frontend/package-lock.json`. All external packages must resolve from a remote registry so CI can run `npm ci` cleanly.
- **SQLite space reclamation** — Open business databases through `framework_storage::SharedDatabase::open` so `auto_vacuum=INCREMENTAL` and background reclamation stay active.
- **Keep the repo clean** — Do not commit scratch design notes, brainstorming files, or other process documents into the repository.

## Common Commands

| Command | Purpose |
| --- | --- |
| `make help` | Show all common commands and parameters |
| `make fe-check` | Type-check TypeScript and build the frontend |
| `make be-check` | Compile-check the backend |
| `make be-i18n-check` | Verify translation resources and referenced keys |
| `make desktop-check` | Check desktop scripts and validate the existing WSL and update flows |
| `make harness-capability-check` | Compile-check Tron's native capability packs |
| `make version-check` | Check that component versions are consistent |
| `make openapi` | Export the OpenAPI description |

## Pull Request Workflow

1. Fork the repository and create a topic branch from the latest target branch.
2. Keep changes focused and follow the conventions in the directories you modify.
3. Run the relevant checks locally before opening a PR. GitHub Actions CI runs:
   ```bash
   make version-check
   make fe-check
   make be-i18n-check
   make be-check
   ```
   If your change touches desktop scripts or native capability packs, also run `make desktop-check` and `make harness-capability-check`.
4. Open a pull request with a clear summary of what changed and why.
5. Make sure all GitHub Actions CI checks pass, and address review feedback promptly.

## Build Caches and Cleanup

By default, the Makefile keeps user-level build caches in `~/rust-cache/sccache` and `~/rust-cache/ccache`, or `%USERPROFILE%/rust-cache/` on Windows. Override the root with `RUST_CACHE_DIR`, or set `SCCACHE_DIR` and `CCACHE_DIR` separately.

When `sccache` is installed, Makefile builds enable it automatically. Direct Cargo commands remain controlled by the caller: export `RUSTC_WRAPPER=sccache` and `SCCACHE_DIR` when they should use the same cache.

Cargo artifacts live in `tron-backend/target`; frontend workspace packages are cached by Turbo. `make be-clean-package` cleans only backend crate build artifacts; `make fe-clean`, `make web-clean`, and `make desktop-clean` clean their respective outputs. `make clean` cleans everything and also removes Tron temporary files and desktop dependencies; these commands keep user-level build caches as well as the frontend `.turbo` directory and workspace package `dist` outputs.

## Release Process

Versions are managed centrally in `version.properties`; update them with `make version VERSION=x.y.z` and update both `CHANGELOG.md` and `CHANGELOG.en-US.md` before cutting a formal release.

Pull requests and pushes to `main` or `master` trigger the `CI` workflow. Running the GitHub Actions `Build packages` workflow manually builds desktop installers and the x86_64 WSL backend.

Tag pushes matching `[0-9]*.[0-9]*.[0-9]*` (without a `v` prefix), `nightly`, or `*-nightly` trigger the `Build packages` workflow:

- Formal SemVer tags (e.g., `1.2.0`) must match `version.properties` and publish a regular GitHub Release with release notes extracted from `CHANGELOG.en-US.md` and a `SHA256SUMS` manifest.
- Rolling `nightly`, `*-nightly`, and SemVer tags with a pre-release suffix publish as pre-releases.
- Review the generated artifacts carefully after the workflow completes. Ensure the release workflow finishes cleanly.
- macOS packages currently use ad-hoc signing; configure proper signing and notarization before public distribution.

### WSL2 Backend Distribution

The Windows desktop app uses the Person-AI version service for its first WSL download. After building with `make be-build-wsl WSL_ARCH=all`, upload the backend binaries under `output/wsl2/<version>/<Rust target>/` to the corresponding Tron product version and register the package types:

| Distribution | x86_64 | ARM64 |
| --- | --- | --- |
| Ubuntu | `WSL_UBUNTU_X64` | `WSL_UBUNTU_ARM64` |
| Debian | `WSL_DEBIAN_X64` | `WSL_DEBIAN_ARM64` |

A binary for the same architecture can be registered as both an Ubuntu and a Debian package. The latest version returned by the version service must match the desktop version and include packages for the required platforms before the desktop app can complete its first installation.

## License

Tron Harness is licensed under the [MIT + NO ANTHROPIC License (MITNA-1.0)](LICENSE) (`LicenseRef-MITNA-1.0`). By submitting a contribution, you agree that your contribution will be licensed under the same terms.

> **Important Statement:** This project will **never** support Anthropic-related protocols, APIs, models, or model providers.
