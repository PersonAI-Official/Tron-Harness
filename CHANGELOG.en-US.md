# Release notes

For each release, add `## [version] - YYYY-MM-DD` at the top of the entries.
The version must match `revision` in `version.properties`. Use level-three headings
and Markdown lists within each entry. Maintain Chinese content in `CHANGELOG.md`
and English content here. Both files must contain the same versions, including the current version.
The build bundles all released versions for offline reading, ordered newest first by version number.
Startup reminders show only the installed version; Settings shows the full history.
The dialog follows the interface language.

Historical versions are reconstructed from changes to `version.properties`.
Dates refer to those commits, not verified installer publication dates. Independently
versioned frontend packages are not product releases.
`0.1.0-SNAPSHOT` describes the development baseline when unified versioning was introduced;
subsequent development is summarized under `1.0.0`. The `1.0.2` entry also includes later
commits with that version number and the release-notes feature.

<!-- History sources: 0.1.0-SNAPSHOT through a5c7b167; 1.0.0: a5c7b167..a430ff1c;
1.0.1: a430ff1c..c59763ac; committed 1.0.2 changes: c59763ac..3dd760d3.
Use direct HTTPS image URLs in Markdown, e.g. ![Feature demo](https://example.com/demo.gif).
Remote images require a network connection and are not bundled with the text. -->

## [1.1.4] - 2026-12-07

### Agents & Chat

- **Background command duration filtering**: Configured a unified 10-second async handoff threshold for system command tools and filtered the background commands list to show only commands that genuinely outlived the foreground wait window.
- **Refined chat window and work rail behavior**: Adjusted container wrapping for non-floating chat windows, added localized copy for invalid tool calls, and improved session activity and work-rail status synchronization.
- Upgraded `@personai/agent-ui-*` UI packages to `1.0.0-preview.39`.

### Workspace & Navigation

- **Batch archive sessions**: Added "Archive sessions" to workspace and work topic context menus to archive all sessions within a workspace (including child workspaces) or topic without archiving the workspace or topic itself.
- **Inline topic renaming**: Added an inline edit control on the topic detail page to rename a work topic directly.
- **Navigation menu rename & migration**: Renamed the built-in "MCP Servers" menu to "Space MCP" across frontend locales and database migration `0015_1_1_4.sql`.

### Documentation & Build

- **Added early-access upgrade notice**: Documented early-access installer overwrite and upgrade precautions in `README.md` and `README.zh-CN.md`.
- **Normalized release tag workflow**: Updated `.github/workflows/build.yml` to trigger and validate semantic version tags without a `v` prefix (e.g. `1.1.4`).

## [1.1.3] - 2026-12-07

### Desktop & Interaction

- **Sidebar drag-and-drop reordering**: Added drag-and-drop reordering for work topics, workspaces (including nested workspaces), and chat sessions in the sidebar with persisted display order; pinned and unpinned items are sorted independently.
- **Workspace edit dialog**: Upgraded workspace "Rename" to "Edit", allowing updates to both the workspace name and folder path with directory path conflict validation.
- **Refined Windows and Linux window controls**: Replaced the native Window Controls Overlay with a hidden native title bar and hover-revealed custom window controls in the top-right toolbar (minimize, maximize/restore, exit full screen, and close) synced with light and dark themes.
- **Improved online update notice**: Added an early-development stage note to the desktop update popup and settings card reminding users to uninstall and manually reinstall if an upgrade fails.
- Upgraded `@personai/agent-ui-*` UI packages to `1.0.0-preview.37`.

### Agents & Compatibility Fixes

- **Fixed Windows path canonicalization**: Standardized local path canonicalization with `dunce::canonicalize` and automatically stripped redundant `\\?\` and `\\?\UNC\` verbatim prefixes from historical persisted records across workspaces, external session imports, MCP servers, and skills.
- **Fixed Windows external agent CLI resolution**: Filtered `PATHEXT` to skip extensionless files and script shims (such as `.ps1`, `.js`, and `.vbs`) in favor of spawnable `.com`, `.exe`, `.bat`, and `.cmd` executables, and improved `dsh` command resolution and runtime compatibility.
- **Build metadata**: Added `homepage` metadata to the root and Electron package manifests for Linux installer builds.

## [1.1.2] - 2026-12-02

### Observability

- Added the Observability Collection & Storage Settings dialog: independently toggle trace and metric collection and reporting (both disabled by default), and configure retention days, max retained traces, and max disk limit with automatic cleanup and space reclamation when limits are exceeded.

### PersonAI

- **Reduced heartbeat token consumption**: Fixed pre-checks to run via scripts, waking up PersonAI only when conditions are met.

### Agents & Chat

- **External session import & cross-agent handoff**: Added one-click import of unarchived historical sessions from local OpenCode, Codex, and DeepSeek Harness (`dsh`) (via first-run onboarding and "Settings → Session Management"), along with bidirectional context handoff between internal and external agents.
- **Session overview panel**: Added a session overview panel to inspect working directories (with quick terminal launch), running background async commands and agent terminals, effective skills, and todo step progress.
- **Structured artifact preview**: Added rendered/source view switching and node expand/collapse for YAML/JSON artifacts in the preview dialog.
- **Refactored context layout & token estimation**: Clearly displays total context window, `max_tokens` output reserve, unallocated safety reserve, and global compaction trigger ratio (90% by default) for more accurate budget allocation.
- **OpenCode migrated to v2 serve protocol**: Migrated the OpenCode external agent from `opencode run` to the server protocol (`opencode serve` + SSE event streaming), returning structured error reasons in seconds (such as authentication failures with the corresponding environment variable name or unavailable models), with the `build` agent and auto-approval policy enabled by default.
- **Compatible with dsh v0.2.3+**: Fixed an issue where `dsh` external agent calls failed with `ctx.agents.roots is not a function`.
- Added support for **viewing and stopping running background commands** on the session details page.
- Improved hover tooltip responsiveness for the model selector in the chat composer.
- Fixed clicking "View trace" in run failure notice cards triggering a full-page reload and redirecting back to the sign-in page.
- Short-term memory performance optimization: reduced database interactions and storage usage.
- **Right-click context menu in the session list**, with only the **Archive** button shown on each session item by default.
- Fixed an issue where multiple links could not be added to a topic.

### Workspace, Terminal & Settings

- **Removed the "Apps" module**: Removed the Apps management page and app associations from topics and tasks to keep focus on topics and workspaces.
- **Terminal workspace picker**: Prompts to choose a target workspace directory when opening a terminal in sessions with multiple workspaces.
- **Settings search**: Added a search bar in the Settings sidebar to quickly find and highlight matching settings items and pages.
- **Resource & skill management improvements**: Renamed "File Management" to "Resource Management" with logical categories, provenance metadata, resource preview, and category/scope filters; added skill file browsing and path filtering on the skill detail page, source filtering in the skills list, and per-agent skill assignment for PersonAI.
- Improved system notifications to trigger whenever new notifications arrive in the notification center.

### Tool Execution

- **Chat attachment & RAG enhancements**: Added direct chat attachment reading tools and improved RAG knowledge retrieval capabilities for agents.
- Optimized the asynchronous mechanism for long-running tasks to prevent agents from repeatedly polling script execution status and rapidly exhausting context and tokens.

## [1.1.1] - 2026-11-25

### Fixes

- Fixed task and automation execution by starting runs in the backend.
- Increased the desktop startup timeout for native and WSL backends to 10 minutes to avoid reporting failures during slow startups.

## [1.1.0] - 2026-11-24

### Desktop startup

- Convert existing SQLite databases to incremental reclamation 10 minutes after the service starts. The desktop app shows a full-screen notice during conversion.

### Agents & Chat

- Introduced Plan Mode and deliverable file previews, and improved the visualization of chat context budgets, memory usage, and short-term memory.
- Added configurable native toolsets for agents. Agents can now use different native tools depending on their use cases, rather than relying exclusively on the `tool_search` mechanism, improving execution efficiency.
- Optimized file editing tools to prevent concurrent write conflicts.
- Fixed an issue where the intelligent terminal repeatedly issued the same commands.
- Fixed issues preventing tasks and automations from running.
- Renamed "Good Buddy" to "Personal Assistant" and improved task and session management.

### Remote Access & Capability Packs

- Added encrypted remote access over both local networks and the internet, allowing users to participate in chats, upload attachments, and manage paired devices from mobile devices. Download [PersonAI-Mobile](https://personai.chat/person-ai-index).
- Launched the Capability Center, enabling users to upload and share their own capability packs.
- Added support for queuing capability pack operations while agents are busy.
- Improved workspace deletion and cleanup, task boards, and capability directory loading performance.
- Introduced a computer-use capability pack powered by CUA Driver, supporting Windows, macOS, and Linux.

### Internationalization & Stability

- Completed missing localization strings.
- Improved remote connectivity, message streaming, and interaction history recovery. Fixed an issue where chat execution errors were not preserved in conversation history.
- Optimized the Windows startup process and long-path data cleanup.

### Automation & Task Execution

- Added support for sequential and parallel automation execution modes, with sequential execution enabled by default.
- Added support for permanently deleting automations.
- Added an **Execution History** sidebar to automation details, allowing users to view execution statuses, summaries, and associated sessions.
- Added a **Task History** sidebar to task details, allowing users to review task execution sessions.

## [1.0.2] - 2026-11-11

### Added

- Displayed the current version's release notes in the center of the app on startup.
- After clicking **Got it**, the current version is no longer shown automatically; release notes for a new version appear after upgrading.
- Added a **View release notes** entry in Settings, where users can review all versions with the latest first.
- Added English release notes that switch with the interface language.

### User experience

- Bundled release notes with the app so they can be read offline.
- Allowed users to close the dialog and read it later; unacknowledged release notes appear again the next time the app opens.
- Kept the dialog centered, with long notes scrolling within a fixed height while the title and confirmation button remain visible.

### Fixes and improvements

- Fixed HTTPS downloads and redirects in the WSL backend, and added download timeout and cancellation handling.
- Fixed Windows update downloads, installer-helper startup, and app restart flows to avoid exiting when a download fails or the installer helper encounters an error.
- Clarified manual installation instructions for macOS and Linux update packages, which can be opened directly or in their containing folder after download.
- Improved the backend environment troubleshooting entry point so users can start a chat from Settings with diagnostic information attached.
- Adjusted speed, cache, and context statistics to the actual width of the chat composer, preventing crowding in narrow panels.
- Fixed an issue where the app remained in a waiting state after browser authorization was approved.
- Improved model input capability descriptions and converted built-in agent avatars to WebP to reduce asset size.

## [1.0.1] - 2026-11-11

### Workspaces and conversations

- Expanded archive management for conversations, topics and projects, including viewing and restoring archived containers and cleaning up related tabs.
- Added file references and automatic note saving to topics to reduce lost edits when switching pages.
- Bound new workspaces to a task flow so task boards follow the workspace configuration.
- Added upcoming-run previews to automation settings to help verify schedules.
- Simplified sidebar navigation and Settings layouts, added hold-to-show shortcut hints, and standardized Enter and Esc behavior in dialogs.

### Models and extensions

- Made context-window sizes required for configured models and provided editable presets.
- Loaded capability-pack pages in isolation and showed their navigation entries according to activation status.
- Reused app-managed storage connections across runtime reloads and improved storage shutdown and reclamation.

### Desktop experience

- Unified startup and profile-selection screens with theme synchronization and reduced-motion preferences.
- Installed only missing WSL dependencies, skipped APT requests when dependencies were already available, and clarified network failure messages.
- Added diagnostic chats for backend-environment failures, including the failed stage, distribution and error details.
- Improved standalone WSL backend builds and Linux installer configuration.

## [1.0.0] - 2026-11-10

### Agents and collaboration

- Integrated the Agent Framework runtime to unify agent sessions, tool execution and capability management.
- Added PersonAI onboarding and configuration, background wakeups, delegated tasks and result notifications, with guidance during execution.
- Gave subagents independent sessions with background execution, status inspection and human intervention.
- Added explicit skill and goal commands in chat, along with active-page and working-directory context for agents.
- Added tool permissions, command-risk explanations and batch approvals, with private password entry for elevated commands.

### Models, memory and knowledge

- Expanded Person-AI profile selection, account authorization and device recovery, with automatic model routing and custom providers.
- Unified context budgets, block ordering and percentage allocations, with views of system prompts, tool definitions and context details.
- Unified chat memory and long-term memory retrieval, simplified memory management, and improved session summaries and compaction.
- Expanded knowledge-base parsing, indexing and retrieval, including embedding-model bindings and reranking-model routing.
- Centralized capability-pack, skill and tool management and integrated capability-pack menus into navigation configuration.

### Chat and workspace

- Added A2UI interactions, attachments and voice input, and improved streaming replies, history replay, question continuations and turn deletion.
- Expanded cascading archival and permanent deletion for topics, projects and conversations while protecting linked project directories when deleting topics or folders.
- Added native directory selection, working-directory switching, and tabs and sidebars that retain their state.
- Added paired light and dark themes, importable skins, background and motion settings, and improved Settings layouts and shortcuts.

### Desktop and runtime visibility

- Added online updates, plus tray residency and startup settings on Windows and Linux.
- Supported Windows local and WSL backends and improved macOS, Windows and Linux builds and installers.
- Unified desktop window controls, draggable toolbars and sidebar layouts, and fixed startup-overlay stalls.
- Added persistent traces, execution logs, process-memory and disk-usage views, with clearer failure reasons and call details.
- Added incremental SQLite space reclamation and optimized database reads, conversation-history loading and realtime event connections.

## [0.1.0-SNAPSHOT] - 2026-09-16

### Development baseline

- Introduced unified product versioning across the frontend, backend, desktop shell and API, and adjusted initial setup defaults.
- Provided foundational interfaces for workspaces, applications, chat, prompts, models, resources and navigation management.
- Integrated the Person-AI model provider, with conversation attachments, image previews and interactions that request user input.
- Added file-operation panels and external-editor entry points, with support for multiple file panels.
- Improved smart-terminal, SSH and nested-shell interactions and fixed Chinese input-method and command-history issues.
- Added font and shortcut settings, conversation-draft persistence and saved right-panel state.
