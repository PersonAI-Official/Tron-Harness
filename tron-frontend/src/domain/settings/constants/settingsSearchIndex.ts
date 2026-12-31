import {
  isFixedShellShortcut,
  shellShortcutActions,
} from "@/shared/lib/keyboardShortcuts";
import { userSystemConfigGroups } from "@/domain/settings/model/userSystemConfig";

export interface SettingSearchEntry {
  /** Stable DOM target id matching `[data-setting-id="<id>"]` on the target page. */
  id: string;
  /** Route pathname of the owning settings page (e.g. `/settings/appearance`). */
  href: string;
  /** i18n key for the owning settings page title. */
  pageTitleKey: string;
  /** i18n key for this specific setting's label. */
  titleKey: string;
  /** Optional i18n key for this setting's description / hint. */
  descriptionKey?: string;
  /** Extra multilingual keywords / synonyms to improve recall. */
  keywords?: readonly string[];
}

/**
 * Supplemental bilingual keywords & synonyms for top-level settings navigation pages,
 * keyed by route `href`.
 */
export const settingsNavKeywords: Readonly<Record<string, readonly string[]>> = {
  "/settings/general": ["general", "system", "update", "version", "notification", "wsl", "environment", "通用", "更新", "版本", "通知", "环境", "系统配置"],
  "/settings/appearance": ["appearance", "theme", "skin", "dark", "light", "font", "size", "background", "wallpaper", "sidebar", "motion", "animation", "typing", "typewriter", "外观", "主题", "皮肤", "深色", "浅色", "字体", "字号", "背景", "壁纸", "动效", "动画", "打字"],
  "/settings/shortcuts": ["shortcuts", "hotkey", "keybinding", "keyboard", "快捷键", "热键", "按键", "键盘"],
  "/settings/update-sources": ["update", "source", "sources", "mirror", "github", "personai", "release", "wsl", "更新源", "更新源管理", "更新", "镜像", "版本"],
  "/settings/model-providers": ["model", "provider", "llm", "openai", "gemini", "deepseek", "api key", "endpoint", "模型", "供应商", "大模型", "密钥"],
  "/settings/automatic-routers": ["router", "routing", "auto", "voice", "stt", "tts", "vision", "路由", "自动路由", "语音"],
  "/settings/context-layout": ["context", "layout", "memory", "prompt", "上下文", "上下文配置"],
  "/settings/prompts": ["prompt", "system prompt", "template", "提示词", "模板"],
  "/settings/task-flows": ["task", "flow", "workflow", "pipeline", "任务流", "工作流"],
  "/settings/resources": ["resource", "file", "asset", "shared", "公共资源", "资源", "文件"],
  "/settings/agents": ["agent", "bot", "assistant", "subagent", "智能体", "助手"],
  "/settings/tools": ["tool", "function", "plugin", "工具", "插件"],
  "/settings/skills": ["skill", "skills", "技能", "技能中心"],
  "/settings/capability-packs": ["capability", "pack", "center", "marketplace", "能力中心", "能力包"],
  "/settings/capability-configuration": ["capability", "configuration", "config", "能力配置"],
  "/settings/variables": ["variable", "env", "secret", "public", "公共变量", "环境变量", "变量"],
  "/settings/observability/dashboard": ["observability", "dashboard", "monitor", "telemetry", "可观测", "仪表盘", "监控"],
  "/settings/observability/traces": ["trace", "tracing", "span", "链路", "追踪"],
  "/settings/observability/metrics": ["metric", "metrics", "stats", "指标", "统计"],
  "/settings/observability/logs": ["log", "logs", "logging", "日志"],
  "/settings/code-repositories": ["git", "repo", "repository", "github", "gitlab", "gitee", "code", "代码仓库", "仓库"],
  "/settings/external-accounts": ["external", "account", "accounts", "oauth", "oauth2", "google", "gmail", "connect", "authorization", "外部账号", "账号", "授权", "连接"],
  "/settings/mcp-servers": ["mcp", "server", "protocol", "tool", "MCP服务", "服务"],
  "/admin/workspace": ["workspace", "space", "tenant", "admin", "工作空间", "空间"],
  "/settings/session-management": ["session", "chat", "history", "conversation", "会话管理", "会话", "聊天记录"],
  "/admin/navigation/domains": ["navigation", "domain", "menu", "菜单领域", "导航领域"],
  "/admin/navigation/menus": ["menu", "pool", "definition", "菜单定义", "菜单池"],
  "/admin/navigation/menu-tree": ["menu", "tree", "arrangement", "layout", "菜单编排", "菜单树"],
};

const systemConfigFieldEntries: readonly SettingSearchEntry[] = userSystemConfigGroups.flatMap((group) => [
  {
    id: `general.system-config.${group.id}`,
    href: "/settings/general",
    pageTitleKey: "shell:settings.items.general",
    titleKey: `pages:settingsGeneral.systemConfig.categories.${group.id}.label`,
    descriptionKey: "pages:settingsGeneral.systemConfig.description",
    keywords: ["system config", "backend", group.id, "后端配置", "系统配置"],
  },
  ...group.paths.map((path) => {
    const fieldKey = path.replaceAll(".", "_");
    return {
      id: `general.system-config.${group.id}.${fieldKey}`,
      href: "/settings/general",
      pageTitleKey: "shell:settings.items.general",
      titleKey: `pages:settingsGeneral.systemConfig.fields.${fieldKey}`,
      keywords: [path, group.id, "system config", "后端配置", "系统配置"],
    };
  }),
]);

const shortcutEntries: readonly SettingSearchEntry[] = shellShortcutActions
  .filter((action) => !isFixedShellShortcut(action) || action === "activateTab1")
  .map((action) => {
    const fixed = isFixedShellShortcut(action);
    const key = fixed ? "switchTabs" : action;
    return {
      id: `shortcuts.${action}`,
      href: "/settings/shortcuts",
      pageTitleKey: "shell:settings.items.shortcuts",
      titleKey: `pages:settingsShortcuts.shortcuts.${key}.label`,
      descriptionKey: `pages:settingsShortcuts.shortcuts.${key}.description`,
      keywords: ["shortcut", "hotkey", "keybinding", action, "快捷键"],
    };
  });

export const settingsSearchEntries: readonly SettingSearchEntry[] = [
  // General
  {
    id: "general.update",
    href: "/settings/general",
    pageTitleKey: "shell:settings.items.general",
    titleKey: "pages:settingsGeneral.update.title",
    keywords: ["update", "upgrade", "version", "release", "check update", "更新", "升级", "版本"],
  },
  {
    id: "general.backend-environment",
    href: "/settings/general",
    pageTitleKey: "shell:settings.items.general",
    titleKey: "pages:backendEnvironment.title",
    descriptionKey: "pages:backendEnvironment.description",
    keywords: ["wsl", "linux", "local", "runtime", "backend", "environment", "运行环境", "本机"],
  },
  ...(userSystemConfigGroups.length > 0
    ? [
        {
          id: "general.system-config",
          href: "/settings/general",
          pageTitleKey: "shell:settings.items.general",
          titleKey: "pages:settingsGeneral.systemConfig.title",
          descriptionKey: "pages:settingsGeneral.systemConfig.description",
          keywords: ["system", "config", "backend", "后端配置", "系统配置"],
        },
        ...systemConfigFieldEntries,
      ]
    : []),
  {
    id: "general.notifications",
    href: "/settings/general",
    pageTitleKey: "shell:settings.items.general",
    titleKey: "pages:settingsGeneral.browserNotifications.title",
    keywords: ["notification", "alert", "desktop", "browser", "push", "通知", "系统通知", "提醒"],
  },
  {
    id: "general.agui-work-replay",
    href: "/settings/general",
    pageTitleKey: "shell:settings.items.general",
    titleKey: "pages:settingsGeneral.aguiWorkReplay.title",
    descriptionKey: "pages:settingsGeneral.aguiWorkReplay.description",
    keywords: ["chat", "replay", "reasoning", "thinking", "enter", "steer", "queue", "聊天", "工作过程", "思考"],
  },
  {
    id: "general.agui-work-replay.turns",
    href: "/settings/general",
    pageTitleKey: "shell:settings.items.general",
    titleKey: "pages:settingsGeneral.aguiWorkReplay.recentWorkTurns",
    keywords: ["turns", "replay", "history", "limit", "最近工作过程数"],
  },
  {
    id: "general.agui-work-replay.reasoning",
    href: "/settings/general",
    pageTitleKey: "shell:settings.items.general",
    titleKey: "pages:settingsGeneral.aguiWorkReplay.showReasoningCards",
    descriptionKey: "pages:settingsGeneral.aguiWorkReplay.showReasoningCardsHint",
    keywords: ["reasoning", "thinking", "cot", "chain of thought", "思考过程", "思考卡片"],
  },
  {
    id: "general.agui-work-replay.enter-mode",
    href: "/settings/general",
    pageTitleKey: "shell:settings.items.general",
    titleKey: "pages:settingsGeneral.aguiWorkReplay.runningEnterSubmitMode",
    descriptionKey: "pages:settingsGeneral.aguiWorkReplay.runningEnterSubmitModeHint",
    keywords: ["enter", "submit", "steer", "queue", "send", "回车", "队列", "调整"],
  },

  // Appearance
  {
    id: "appearance.skins",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.skins",
    descriptionKey: "pages:settingsAppearance.skinHint",
    keywords: ["theme", "skin", "dark", "light", "color", "mode", "import", "主题", "皮肤", "深色", "浅色", "夜间模式"],
  },
  {
    id: "appearance.font-size",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.fontSize",
    descriptionKey: "pages:settingsAppearance.fontSizeTips",
    keywords: ["font", "size", "px", "text", "scale", "字体", "字号", "大小", "会话标题", "工作主题", "工作区", "随聊", "session title", "work topics", "projects", "chats"],
  },
  {
    id: "appearance.background",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.backgroundImage",
    keywords: ["background", "wallpaper", "image", "blur", "opacity", "particles", "snow", "stars", "aurora", "背景", "壁纸", "图片", "特效", "粒子", "星空", "极光"],
  },
  {
    id: "appearance.background-effect",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.backgroundEffect",
    keywords: ["background", "effect", "particles", "snowfall", "stars", "aurora", "背景特效", "粒子", "雪花", "星空", "极光"],
  },
  {
    id: "appearance.sidebar",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.sidebar",
    descriptionKey: "pages:settingsAppearance.sidebarDescription",
    keywords: ["sidebar", "opacity", "blur", "glass", "左侧栏", "侧边栏", "透明度", "模糊"],
  },
  {
    id: "appearance.session-status-style",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.sessionStatusStyle",
    descriptionKey: "pages:settingsAppearance.sessionStatusStyleDescription",
    keywords: ["session", "status", "style", "border", "cyber", "arc", "classic", "icon", "loading", "会话状态", "会话状态样式", "赛博双弧", "传统模式", "边框"],
  },
  {
    id: "appearance.motion",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.motion",
    descriptionKey: "pages:settingsAppearance.motionDescription",
    keywords: ["motion", "animation", "reduced", "transition", "动效", "动画", "减少动态效果"],
  },
  {
    id: "appearance.typing-effect",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.typingEffect",
    keywords: ["typing", "particles", "glow", "ripple", "effect", "打字", "打字特效", "粒子", "光晕", "涟漪"],
  },
  {
    id: "appearance.agent-reply-effect",
    href: "/settings/appearance",
    pageTitleKey: "shell:settings.items.appearance",
    titleKey: "pages:settingsAppearance.agentReplyEffect",
    keywords: ["agent", "reply", "typewriter", "speed", "stream", "回复特效", "逐字", "打字机"],
  },

  // Shortcuts
  ...shortcutEntries,
];
