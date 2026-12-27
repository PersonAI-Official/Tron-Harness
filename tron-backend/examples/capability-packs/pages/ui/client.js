/**
 * 番茄专注工作台 — Tron 原生能力包 UI 单文件入口（ES module）。
 *
 * 该文件由能力包的 `tron/surfaces.json` 声明为 `entry`，宿主通过 Blob URL
 * 动态 import 后调用 `export function apply(ctx)`。所有 React 依赖均来自
 * `window.__TRON_UI_RUNTIME__`（宿主唯一的 React / jsxRuntime / DynamicIcon /
 * FloatingPanelFrame 实例），本文件不 import 任何包，也不访问宿主内部模块。
 *
 * 注册的 12 个原生组件覆盖全部 11 个插槽（13 个 surface），与
 * `tron/surfaces.json` 的 surface id 一一对应：
 *   dashboard        page (native, keepAlive)
 *   topbar-pill      topbar.action
 *   float-timer      shell.overlay
 *   focus-widget     sidebar.widget
 *   task-focus       right-panel.tab
 *   event-log        bottom-panel.tab
 *   home-card        workspace.home
 *   settings         settings.page
 *   composer-chip    chat.composer.action
 *   tool-card        chat.tool-card
 *   note-action      chat.message.action
 *   note-addon       chat.message.action (placement: addon 内联抽屉)
 *
 * `details` 是 `mode: "iframe"` 的整页 surface，由宿主的 CapabilityIframePage
 * 加载 `ui/details.html`，不在本文件中注册组件。
 *
 * 后端状态：本包 WASM 后端（`wasm/pomodoro.wasm`）暴露 4 个工具
 * `pomodoro_start` / `pomodoro_status` / `pomodoro_pause` / `pomodoro_reset`。
 * 这里通过 `ctx.api.request` 调用
 *   POST /api/v1/capabilities/packs/example.pomodoro-focus/tools/{name}/invoke
 * （body `{ arguments: {...} }`），并用 `ctx.events.subscribe` 监听 SS
 * `tool.completed` 事件来同步其它入口（例如对话中的番茄钟助手）触发的状态变化。
 */

const PACK_ID = "example.pomodoro-focus";
const PACK_VERSION = "1.0.1";
const PACK_NAME = "Pomodoro Focus";
const STORAGE_PREFIX = "tron.capability." + PACK_ID;

const STORAGE_KEYS = {
  settings: STORAGE_PREFIX + ".settings",
  notes: STORAGE_PREFIX + ".notes",
  focusedTask: STORAGE_PREFIX + ".focused-task",
};

const DEFAULT_SETTINGS = {
  focusMinutes: 25,
  breakMinutes: 5,
  dailyGoal: 8,
  overlayHidden: false,
};

const MAX_EVENTS = 60;
const MAX_NOTES = 50;
const EVENT_TOPIC_LABELS = {
  "tool.completed": ["工具完成", "Tool completed"],
  "pack.invalidated": ["能力包已刷新", "Pack reloaded"],
  "note.saved": ["已记笔记", "Note saved"],
  "task.focus": ["聚焦任务", "Task focused"],
};

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

function tx(locale) {
  const zh = String(locale || "zh-CN").toLowerCase().startsWith("zh");
  return (cn, en) => (zh ? cn : en);
}

function clampInt(value, min, max) {
  const number = Number(value);
  if (!Number.isFinite(number)) return min;
  return Math.min(max, Math.max(min, Math.round(number)));
}

function formatClock(totalSeconds) {
  const seconds = Math.max(0, Math.round(Number(totalSeconds) || 0));
  const hours = Math.floor(seconds / 3600);
  const minutes = Math.floor((seconds % 3600) / 60);
  const rest = seconds % 60;
  if (hours > 0) {
    return hours + ":" + String(minutes).padStart(2, "0") + ":" + String(rest).padStart(2, "0");
  }
  return String(minutes).padStart(2, "0") + ":" + String(rest).padStart(2, "0");
}

function formatMinutes(seconds) {
  const minutes = Math.max(0, Math.round((Number(seconds) || 0) / 60));
  return minutes;
}

function formatStartedAt(unixSeconds, locale) {
  if (!unixSeconds) return "—";
  const date = new Date(unixSeconds * 1000);
  if (Number.isNaN(date.getTime())) return "—";
  try {
    return date.toLocaleTimeString(String(locale || "zh-CN").toLowerCase().startsWith("zh") ? "zh-CN" : "en-US", {
      hour: "2-digit",
      minute: "2-digit",
    });
  } catch (error) {
    return date.toTimeString().slice(0, 5);
  }
}

function formatEventTime(timestamp, locale) {
  if (!timestamp) return "--:--:--";
  const date = new Date(timestamp);
  if (Number.isNaN(date.getTime())) return "--:--:--";
  try {
    return date.toLocaleTimeString(String(locale || "zh-CN").toLowerCase().startsWith("zh") ? "zh-CN" : "en-US", {
      hour: "2-digit",
      minute: "2-digit",
      second: "2-digit",
      hour12: false,
    });
  } catch (error) {
    return date.toTimeString().slice(0, 8);
  }
}

function readJson(key, fallback) {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return fallback;
    const value = JSON.parse(raw);
    return value == null ? fallback : value;
  } catch (error) {
    return fallback;
  }
}

function writeJson(key, value) {
  try {
    window.localStorage.setItem(key, JSON.stringify(value));
  } catch (error) {
    // Storage may be unavailable (quota / private mode); the in-memory state still works.
  }
}

function errorMessage(error) {
  if (!error) return "Unknown error";
  if (typeof error === "string") return error;
  if (typeof error.message === "string" && error.message.trim()) return error.message;
  if (typeof error.detail === "string") return error.detail;
  try {
    return JSON.stringify(error);
  } catch (outer) {
    return String(error);
  }
}

/** Agent-visible call name / tool id -> short guest tool name. */
function toolBaseName(name) {
  const value = String(name || "");
  const doubleUnderscore = value.lastIndexOf("__");
  if (doubleUnderscore >= 0) return value.slice(doubleUnderscore + 2);
  const slash = value.lastIndexOf("/");
  return slash >= 0 ? value.slice(slash + 1) : value;
}

/**
 * Extract the pomodoro state object out of a tool result.
 *
 * The surfaces invoke endpoint normalises `ToolOutput.structured` to
 * `data.output`, and our WASM guest returns the state as structured JSON.
 * Chat tool-result strings can be a plain JSON string (or the framework's
 * `{ structured, content: [{ type: "text", text }] }` envelope), so walk the
 * common shapes defensively.
 */
function parseState(value) {
  const seen = new Set();

  function visit(candidate, depth) {
    if (candidate == null || depth > 6) return null;
    if (typeof candidate === "string") {
      const text = candidate.trim();
      if (!text) return null;
      if (text.startsWith("{") || text.startsWith("[")) {
        try {
          return visit(JSON.parse(text), depth + 1);
        } catch (error) {
          return null;
        }
      }
      return null;
    }
    if (Array.isArray(candidate)) {
      for (const item of candidate) {
        const found = visit(item, depth + 1);
        if (found) return found;
      }
      return null;
    }
    if (typeof candidate !== "object") return null;
    if (seen.has(candidate)) return null;
    seen.add(candidate);
    if (typeof candidate.remainingSeconds === "number") return candidate;
    for (const key of ["structured", "output", "state", "result", "data", "content", "value"]) {
      if (key in candidate) {
        const found = visit(candidate[key], depth + 1);
        if (found) return found;
      }
    }
    return null;
  }

  return visit(value, 0);
}

function extractTaskItems(data) {
  if (Array.isArray(data)) return data;
  if (!data || typeof data !== "object") return [];
  for (const key of ["records", "items", "tasks", "list", "rows"]) {
    if (Array.isArray(data[key])) return data[key];
  }
  if (data.data && typeof data.data === "object") return extractTaskItems(data.data);
  return [];
}

function normalizeSettings(raw) {
  const source = raw && typeof raw === "object" ? raw : {};
  return {
    focusMinutes: clampInt(source.focusMinutes == null ? DEFAULT_SETTINGS.focusMinutes : source.focusMinutes, 1, 180),
    breakMinutes: clampInt(source.breakMinutes == null ? DEFAULT_SETTINGS.breakMinutes : source.breakMinutes, 1, 60),
    dailyGoal: clampInt(source.dailyGoal == null ? DEFAULT_SETTINGS.dailyGoal : source.dailyGoal, 1, 24),
    overlayHidden: source.overlayHidden === true,
  };
}

function normalizeNotes(raw) {
  if (!Array.isArray(raw)) return [];
  return raw
    .filter((note) => note && typeof note === "object" && typeof note.text === "string")
    .slice(0, MAX_NOTES)
    .map((note) => ({
      id: String(note.id || note.at || Math.random().toString(36).slice(2)),
      at: typeof note.at === "string" ? note.at : new Date().toISOString(),
      text: note.text,
      messageId: typeof note.messageId === "string" ? note.messageId : "",
      role: typeof note.role === "string" ? note.role : "",
    }));
}

function normalizeFocusedTask(raw) {
  if (!raw || typeof raw !== "object") return null;
  const title = typeof raw.title === "string" && raw.title.trim() ? raw.title : null;
  if (!title) return null;
  return {
    taskCode: typeof raw.taskCode === "string" ? raw.taskCode : "",
    workspaceCode: typeof raw.workspaceCode === "string" ? raw.workspaceCode : "",
    title,
    status: typeof raw.status === "string" ? raw.status : "",
    priority: raw.priority == null ? "" : String(raw.priority),
    progress: Number.isFinite(Number(raw.progress)) ? Number(raw.progress) : 0,
  };
}

function taskTitle(task) {
  if (!task || typeof task !== "object") return "";
  return String(task.title || task.name || task.taskCode || task.code || "Task");
}

/** Localized, human-readable timer line used in page context and drafts. */
function describeTimer(locale, state, settings, remaining, idle) {
  const zh = String(locale || "zh-CN").toLowerCase().startsWith("zh");
  const phaseLabel = state.phase === "break" ? (zh ? "休息" : "break") : (zh ? "专注" : "focus");
  const clock = formatClock(remaining);
  if (idle) {
    return zh
      ? "当前没有进行中的番茄钟（默认 " + settings.focusMinutes + " 分钟，已完成 " + state.completedSessions + " 个番茄钟）"
      : "No pomodoro is running right now (default " + settings.focusMinutes + " min, " + state.completedSessions + " completed sessions so far)";
  }
  if (state.running) {
    return zh
      ? "正在" + phaseLabel + "，剩余 " + clock + "（共 " + formatMinutes(state.durationSeconds) + " 分钟，已完成 " + state.completedSessions + " 个番茄钟）"
      : "Currently in " + phaseLabel + " with " + clock + " left (" + formatMinutes(state.durationSeconds) + " min total, " + state.completedSessions + " completed sessions)";
  }
  return zh
    ? "已暂停" + phaseLabel + "，剩余 " + clock + "（已完成 " + state.completedSessions + " 个番茄钟）"
    : "Paused during " + phaseLabel + " with " + clock + " left (" + state.completedSessions + " completed sessions)";
}

// ---------------------------------------------------------------------------
// apply(ctx)
// ---------------------------------------------------------------------------

export function apply(ctx) {
  const runtime = window.__TRON_UI_RUNTIME__;
  if (!runtime || !runtime.React || !runtime.jsxRuntime) {
    throw new Error("[pomodoro-focus] window.__TRON_UI_RUNTIME__ is unavailable");
  }

  const React = runtime.React;
  const h = React.createElement;
  const DynamicIcon = runtime.DynamicIcon;
  const { useEffect, useMemo, useRef, useState } = React;

  // --- Store -------------------------------------------------------------

  function createStore(initialValue) {
    let value = initialValue;
    const listeners = new Set();
    return {
      get() {
        return value;
      },
      set(patch) {
        const next = typeof patch === "function" ? patch(value) : { ...value, ...patch };
        if (!next || next === value) return;
        value = next;
        for (const listener of Array.from(listeners)) {
          try {
            listener();
          } catch (error) {
            // A broken subscriber must not break the rest of the pack.
          }
        }
      },
      subscribe(listener) {
        listeners.add(listener);
        return () => {
          listeners.delete(listener);
        };
      },
    };
  }

  function useStore(target) {
    const [, forceRender] = React.useReducer((count) => count + 1, 0);
    useEffect(() => target.subscribe(forceRender), [target]);
    return target.get();
  }

  const initialSettings = normalizeSettings(readJson(STORAGE_KEYS.settings, null));
  const initialNotes = normalizeNotes(readJson(STORAGE_KEYS.notes, []));
  const initialFocusedTask = normalizeFocusedTask(readJson(STORAGE_KEYS.focusedTask, null));

  const settingsStore = createStore(initialSettings);
  const store = createStore({
    ready: false,
    error: null,
    busy: null,
    phase: "focus",
    running: false,
    remainingSeconds: initialSettings.focusMinutes * 60,
    durationSeconds: initialSettings.focusMinutes * 60,
    completedSessions: 0,
    startedAt: 0,
    focusMinutes: initialSettings.focusMinutes,
    breakMinutes: initialSettings.breakMinutes,
    fetchedAt: 0,
    events: [],
    notes: initialNotes,
    focusedTask: initialFocusedTask,
    tasks: { status: "idle", workspaceCode: "", items: [], error: null },
  });

  // The countdown clock lives in its own tiny store. Only components that
  // actually render the remaining time subscribe to it, and it only ticks
  // while a pomodoro is running — an idle pack never re-renders the chat's
  // message actions (NoteAction etc.).
  const clockStore = createStore({ clock: Date.now() });

  function updateSettings(patch) {
    settingsStore.set(patch);
    writeJson(STORAGE_KEYS.settings, settingsStore.get());
  }

  function setNotes(notes) {
    const next = notes.slice(0, MAX_NOTES);
    store.set({ notes: next });
    writeJson(STORAGE_KEYS.notes, next);
  }

  function setFocusedTask(task) {
    store.set({ focusedTask: task });
    if (task) writeJson(STORAGE_KEYS.focusedTask, task);
    else {
      try {
        window.localStorage.removeItem(STORAGE_KEYS.focusedTask);
      } catch (error) {
        /* ignore */
      }
    }
  }

  // --- Toast / confirm / navigation --------------------------------------

  function toast(message, tone) {
    try {
      if (ctx.ui && typeof ctx.ui.toast === "function") {
        ctx.ui.toast(message, { tone: tone || "info" });
        return;
      }
    } catch (error) {
      /* fall through to the event log only */
    }
    pushEvent({ topic: "toast", ok: true, data: { message } });
  }

  function navigate(path) {
    try {
      if (ctx.ui && typeof ctx.ui.navigate === "function") {
        ctx.ui.navigate(path);
      } else {
        window.location.assign(path);
      }
    } catch (error) {
      /* ignore navigation failures */
    }
  }

  async function confirmAction(message, title, confirmLabel) {
    try {
      if (ctx.ui && typeof ctx.ui.confirm === "function") {
        return await ctx.ui.confirm(message, {
          title,
          confirmLabel: confirmLabel || tx(ctx.locale)("确定", "Confirm"),
          cancelLabel: tx(ctx.locale)("取消", "Cancel"),
        });
      }
    } catch (error) {
      /* fall back below */
    }
    try {
      return window.confirm(message);
    } catch (error) {
      return false;
    }
  }

  // --- Tool invocation ---------------------------------------------------

  function invokePath(toolName) {
    return "/api/v1/capabilities/packs/" + PACK_ID + "/tools/" + encodeURIComponent(toolName) + "/invoke";
  }

  /**
   * Call one of the pack's WASM tools through the host surfaces endpoint.
   * Returns the normalised state (when the payload is a pomodoro snapshot).
   */
  async function invoke(toolName, args) {
    let data;
    try {
      data = await ctx.api.request(invokePath(toolName), {
        method: "POST",
        body: { arguments: args || {} },
      });
    } catch (error) {
      throw new Error(errorMessage(error));
    }
    // Defensive unwrap: the host bridge returns ApiResponse.data, but tolerate
    // an envelope if a host version passes the whole response through.
    if (data && typeof data === "object" && !("output" in data) && !("ok" in data) && data.data !== undefined) {
      data = data.data;
    }
    const ok = !(data && typeof data === "object" && data.ok === false);
    const payload = data && typeof data === "object" && "output" in data ? data.output : data;
    if (!ok) {
      const message = typeof payload === "string"
        ? payload
        : payload && typeof payload === "object" && typeof payload.message === "string"
          ? payload.message
          : "Pomodoro tool invocation failed";
      throw new Error(message);
    }
    const state = parseState(payload);
    if (state) applyState(state);
    return { state, payload, data };
  }

  function applyState(next) {
    if (!next || typeof next !== "object" || typeof next.remainingSeconds !== "number") return;
    const current = store.get();
    store.set({
      ready: true,
      error: null,
      phase: next.phase === "break" ? "break" : "focus",
      running: Boolean(next.running),
      remainingSeconds: Math.max(0, Math.round(Number(next.remainingSeconds) || 0)),
      durationSeconds: Math.max(0, Math.round(Number(next.durationSeconds) || 0)),
      completedSessions: Math.max(0, Math.round(Number(next.completedSessions) || 0)),
      startedAt: typeof next.startedAt === "number" ? next.startedAt : 0,
      focusMinutes: Number(next.focusMinutes) > 0 ? Math.round(Number(next.focusMinutes)) : current.focusMinutes,
      breakMinutes: Number(next.breakMinutes) > 0 ? Math.round(Number(next.breakMinutes)) : current.breakMinutes,
      fetchedAt: Date.now(),
    });
    clockStore.set({ clock: Date.now() });
  }

  let statusPromise = null;
  let syncTimer = null;

  function syncStatus() {
    if (statusPromise) return statusPromise;
    statusPromise = invoke("pomodoro_status", {})
      .catch((error) => {
        store.set({ error: errorMessage(error) });
      })
      .finally(() => {
        statusPromise = null;
      });
    return statusPromise;
  }

  function syncStatusSoon(delay) {
    if (syncTimer) window.clearTimeout(syncTimer);
    syncTimer = window.setTimeout(() => {
      syncTimer = null;
      syncStatus();
    }, typeof delay === "number" ? delay : 120);
  }

  // --- Timer actions -----------------------------------------------------

  async function startFocus(minutesOverride) {
    if (store.get().busy) return;
    const settings = settingsStore.get();
    const minutes = clampInt(minutesOverride == null ? settings.focusMinutes : minutesOverride, 1, 180);
    const breakMinutes = clampInt(settings.breakMinutes, 1, 60);
    store.set({ busy: "start" });
    try {
      await invoke("pomodoro_start", { minutes, breakMinutes });
      toast(tx(ctx.locale)("番茄钟已开始，" + minutes + " 分钟", "Pomodoro started for " + minutes + " min"), "success");
    } catch (error) {
      store.set({ error: errorMessage(error) });
      toast(errorMessage(error), "error");
    } finally {
      store.set({ busy: null });
    }
  }

  async function resumeFocus() {
    if (store.get().busy) return;
    store.set({ busy: "start" });
    try {
      await invoke("pomodoro_start", {});
      toast(tx(ctx.locale)("继续专注", "Focus resumed"), "success");
    } catch (error) {
      store.set({ error: errorMessage(error) });
      toast(errorMessage(error), "error");
    } finally {
      store.set({ busy: null });
    }
  }

  async function pauseFocus() {
    if (store.get().busy) return;
    store.set({ busy: "pause" });
    try {
      await invoke("pomodoro_pause", {});
      toast(tx(ctx.locale)("已暂停计时", "Timer paused"), "info");
    } catch (error) {
      store.set({ error: errorMessage(error) });
      toast(errorMessage(error), "error");
    } finally {
      store.set({ busy: null });
    }
  }

  async function resetFocus(clearStats) {
    if (store.get().busy) return;
    store.set({ busy: "reset" });
    try {
      await invoke("pomodoro_reset", clearStats ? { clearStats: true } : {});
      toast(clearStats
        ? tx(ctx.locale)("已重置计时并清空统计", "Timer reset and statistics cleared")
        : tx(ctx.locale)("已重置计时", "Timer reset"), "info");
    } catch (error) {
      store.set({ error: errorMessage(error) });
      toast(errorMessage(error), "error");
    } finally {
      store.set({ busy: null });
    }
  }

  // --- Events ------------------------------------------------------------

  let eventSequence = 0;

  function pushEvent(raw) {
    const source = raw && typeof raw === "object" ? raw : {};
    const timestamp = typeof source.timestamp === "string" ? source.timestamp : new Date().toISOString();
    const topic = typeof source.topic === "string" && source.topic ? source.topic : "event";
    const callName = typeof source.callName === "string" ? source.callName : null;
    const toolName = typeof source.toolName === "string" ? source.toolName : callName;
    const item = {
      key: ++eventSequence,
      timestamp,
      topic,
      toolName: toolName || null,
      callName: callName || toolName || null,
      ok: source.ok !== false,
      data: source.data === undefined ? null : source.data,
      local: typeof source.timestamp !== "string",
    };
    store.set((current) => ({ ...current, events: [item, ...current.events].slice(0, MAX_EVENTS) }));
  }

  function onPackEvent(event) {
    if (!event || typeof event !== "object") return;
    const topic = typeof event.topic === "string" ? event.topic : "event";
    pushEvent(event);
    if (topic === "pack.invalidated") return;
    if (topic === "tool.completed") {
      const base = toolBaseName(event.callName || event.toolName || "");
      // A tool call from any entry point (chat agent, another UI) changed the
      // shared WASM state: pull the fresh snapshot. Ignore our own status polls.
      if (base.startsWith("pomodoro_") && base !== "pomodoro_status") {
        syncStatusSoon(120);
      }
    }
  }

  let unsubscribeEvents = null;
  try {
    if (ctx.events && typeof ctx.events.subscribe === "function") {
      unsubscribeEvents = ctx.events.subscribe(onPackEvent);
    }
  } catch (error) {
    /* the event stream is optional for the timer itself; the UI still works */
  }

  // --- Tasks (/api/v1/tasks, host.tasks.read) ----------------------------

  let tasksPromise = null;
  let tasksPromiseWorkspace = null;
  let tasksRequestSeq = 0;

  function activeWorkspaceCode(explicit) {
    const value = typeof explicit === "string" ? explicit : ctx.workspaceCode;
    return typeof value === "string" ? value : "";
  }

  /**
   * `GET /api/v1/tasks` is workspace scoped. Always send `workspaceCode` so a
   * task from another workspace can never leak into this view, and ignore
   * responses that arrive after the workspace has changed again.
   */
  function loadTasks(force, explicitWorkspaceCode) {
    const workspaceCode = activeWorkspaceCode(explicitWorkspaceCode);
    if (!workspaceCode) {
      store.set((state) => ({
        ...state,
        tasks: {
          status: "error",
          workspaceCode: "",
          items: [],
          error: tx(ctx.locale)("当前没有选择工作区，无法读取任务。", "No workspace is selected, so tasks cannot be loaded."),
        },
      }));
      return Promise.resolve();
    }
    if (tasksPromise && tasksPromiseWorkspace === workspaceCode) return tasksPromise;
    const current = store.get().tasks;
    if (!force && current.status === "loaded" && current.workspaceCode === workspaceCode) {
      return Promise.resolve();
    }
    const seq = ++tasksRequestSeq;
    tasksPromiseWorkspace = workspaceCode;
    store.set((state) => ({
      ...state,
      tasks: { status: "loading", workspaceCode, items: [], error: null },
    }));
    const request = (async () => {
      try {
        const data = await ctx.api.request("/api/v1/tasks", {
          method: "GET",
          query: { workspaceCode },
        });
        if (seq !== tasksRequestSeq) return;
        const items = extractTaskItems(data);
        store.set((state) => ({
          ...state,
          tasks: { status: "loaded", workspaceCode, items, error: null },
        }));
      } catch (error) {
        if (seq !== tasksRequestSeq) return;
        store.set((state) => ({
          ...state,
          tasks: { status: "error", workspaceCode, items: [], error: errorMessage(error) },
        }));
      } finally {
        if (seq === tasksRequestSeq) {
          tasksPromise = null;
          tasksPromiseWorkspace = null;
        }
      }
    })();
    tasksPromise = request;
    return request;
  }

  // --- Page context / draft helpers --------------------------------------

  /** Never surface a focused task that belongs to another workspace. */
  function focusedTaskForWorkspace(task, workspaceCode) {
    if (!task) return null;
    const code = typeof workspaceCode === "string" ? workspaceCode : "";
    if (!code) return task.workspaceCode ? null : task;
    return task.workspaceCode === code ? task : null;
  }

  /** Pin a task (from the right-panel tab or the dashboard picker) as focus. */
  function focusOnTask(task, workspaceCode, locale) {
    const next = normalizeFocusedTask({
      taskCode: task.taskCode || task.code || "",
      title: taskTitle(task),
      status: task.status || "",
      priority: task.priority == null ? "" : String(task.priority),
      progress: task.progress,
      workspaceCode,
    });
    if (!next) return false;
    setFocusedTask(next);
    pushEvent({ topic: "task.focus", ok: true, data: { taskCode: next.taskCode, title: next.title } });
    toast(tx(locale)("已聚焦任务：" + next.title, "Focusing on: " + next.title), "success");
    return true;
  }

  function timerSnapshot() {
    const state = store.get();
    const settings = settingsStore.get();
    const now = Date.now();
    const idle = !state.running && (state.startedAt === 0 || state.remainingSeconds >= state.durationSeconds);
    const rawRemaining = state.ready
      ? state.running
        ? Math.max(0, state.remainingSeconds - Math.floor(Math.max(0, now - state.fetchedAt) / 1000))
        : state.remainingSeconds
      : settings.focusMinutes * 60;
    const remaining = idle && state.phase === "focus" ? settings.focusMinutes * 60 : rawRemaining;
    const duration = idle && state.phase === "focus"
      ? settings.focusMinutes * 60
      : Math.max(state.durationSeconds, rawRemaining, 1);
    return { state, settings, idle, remaining, duration };
  }

  function buildPageContext(surfaceId, locale) {
    const snapshot = timerSnapshot();
    const { state, settings, idle, remaining, duration } = snapshot;
    const task = focusedTaskForWorkspace(state.focusedTask, ctx.workspaceCode);
    const timerLine = describeTimer(locale, state, settings, remaining, idle);
    const summary = task
      ? timerLine + "；" + tx(locale)("当前专注任务：", "focused task: ") + "《" + task.title + "》"
      : timerLine;
    return {
      packId: PACK_ID,
      surfaceId,
      title: tx(locale)("番茄专注", "Pomodoro Focus"),
      summary,
      data: {
        phase: state.phase,
        running: state.running,
        remainingSeconds: remaining,
        durationSeconds: duration,
        completedSessions: state.completedSessions,
        focusMinutes: settings.focusMinutes,
        breakMinutes: settings.breakMinutes,
        dailyGoal: settings.dailyGoal,
        focusedTask: task || null,
      },
    };
  }

  function applyPageContext(surfaceId, locale) {
    try {
      if (ctx.context && typeof ctx.context.setPageContext === "function") {
        ctx.context.setPageContext(buildPageContext(surfaceId || "dashboard", locale));
      }
    } catch (error) {
      /* page context is best-effort */
    }
  }

  function clearPageContext() {
    try {
      if (ctx.context && typeof ctx.context.setPageContext === "function") {
        ctx.context.setPageContext(null);
      }
    } catch (error) {
      /* ignore */
    }
  }

  /**
   * Transient composer context for `ctx.chat.attachContext`. Deliberately has
   * NO packId/surfaceId: only a `page` slot surface may establish a PACK_PAGE
   * origin (`ctx.context.setPageContext`). If a page surface is active the
   * host adds the valid origin itself; otherwise this is plain attached context.
   */
  /**
   * Create a PACK_PAGE chat session owned by this pack's dedicated agent
   * (only the `dashboard` page surface is a valid origin). The backend forces
   * sourceType=PACK_PAGE / sourceCode="example.pomodoro-focus/dashboard" from
   * pageContext, the host bridge refreshes the sidebar after success, and
   * `ctx.chat.openSession` appends the active workspaceCode.
   * Requires the declared host.chat.run permission (consent on first use).
   */
  async function createFocusConversation(locale) {
    if (store.get().busy === "session") return;
    if (!ctx.workspaceCode) {
      toast(tx(locale)("当前没有工作区，无法新建专注会话", "No workspace is selected, so a focus session cannot be created"), "warning");
      return;
    }
    store.set({ busy: "session", error: null });
    try {
      const context = buildPageContext("dashboard", locale);
      const agent = ctx.packAgents && ctx.packAgents.length > 0 ? ctx.packAgents[0] : null;
      const session = await ctx.api.request("/api/v1/chats/sessions", {
        method: "POST",
        body: {
          workspaceCode: ctx.workspaceCode,
          agentCode: agent ? agent.code : undefined,
          pageContext: { packId: PACK_ID, surfaceId: "dashboard", summary: context.summary, data: context.data },
        },
      });
      const sessionCode = session && (session.sessionCode || session.session_code);
      if (!sessionCode) throw new Error("Missing sessionCode in the session response");
      if (ctx.chat && typeof ctx.chat.openSession === "function") ctx.chat.openSession(sessionCode);
      toast(tx(locale)("已新建番茄专注会话", "Pomodoro focus session created"), "success");
    } catch (error) {
      store.set({ error: errorMessage(error) });
      toast(errorMessage(error), "error");
    } finally {
      store.set({ busy: null });
    }
  }

  function buildAttachContext(locale, extra) {
    const context = buildPageContext("dashboard", locale);
    return {
      summary: context.summary,
      data: {
        ...context.data,
        currentTask: focusedTaskForWorkspace(store.get().focusedTask, ctx.workspaceCode),
        ...(extra || {}),
      },
    };
  }

  function buildDraftText(locale) {
    const snapshot = timerSnapshot();
    const { state, settings, idle, remaining } = snapshot;
    const zh = String(locale || "zh-CN").toLowerCase().startsWith("zh");
    const task = focusedTaskForWorkspace(state.focusedTask, ctx.workspaceCode);
    const timerLine = describeTimer(locale, state, settings, remaining, idle);
    const clock = formatClock(remaining);
    if (zh) {
      const taskLine = task ? "当前专注任务：《" + task.title + "》。" : "";
      return "【番茄专注】" + timerLine + "。" + taskLine + (idle
        ? "请帮我规划接下来的专注时段（例如启动一个 " + settings.focusMinutes + " 分钟番茄钟）。"
        : "请结合这个专注状态协助我（当前剩余 " + clock + "）。");
    }
    const taskLine = task ? " Current focus task: \"" + task.title + "\"." : "";
    return "[Pomodoro Focus] " + timerLine + "." + taskLine + (idle
      ? " Help me plan the next focus session (for example start a " + settings.focusMinutes + " minute pomodoro)."
      : " Please help me with this focus session (" + clock + " left).");
  }

  // --- Timer hook --------------------------------------------------------

  function computeRemaining(current, now) {
    if (!current.ready) return settingsStore.get().focusMinutes * 60;
    if (!current.running) return current.remainingSeconds;
    const elapsed = Math.max(0, Math.floor((now - current.fetchedAt) / 1000));
    return Math.max(0, current.remainingSeconds - elapsed);
  }

  function useTimer() {
    const current = useStore(store);
    const tick = useStore(clockStore);
    const remaining = computeRemaining(current, tick.clock || Date.now());
    useEffect(() => {
      if (!current.ready) syncStatus();
    }, [current.ready]);
    useEffect(() => {
      if (current.ready && current.running && remaining <= 0) {
        const timer = window.setTimeout(() => syncStatus(), 350);
        return () => window.clearTimeout(timer);
      }
      return undefined;
    }, [current.ready, current.running, remaining <= 0]);
    return { ...current, remaining };
  }

  /**
   * Timer view used by the UI: falls back to the locally configured focus
   * length while idle so changing "focus minutes" in settings is visible
   * before the next start.
   */
  function useTimerView() {
    const timer = useTimer();
    const settings = useStore(settingsStore);
    const idle = !timer.running && (timer.startedAt === 0 || timer.remainingSeconds >= timer.durationSeconds);
    const remaining = idle && timer.phase === "focus" ? settings.focusMinutes * 60 : timer.remaining;
    const duration = idle && timer.phase === "focus"
      ? settings.focusMinutes * 60
      : Math.max(timer.durationSeconds, timer.remaining, 1);
    const progress = duration > 0 ? Math.min(1, Math.max(0, (duration - remaining) / duration)) : 0;
    return { ...timer, settings, idle, remaining, duration, progress };
  }

  // --- Small presentational pieces ---------------------------------------

  function Icon(props) {
    const name = props.name || "timer";
    const size = props.size || 16;
    if (DynamicIcon) {
      try {
        return h(DynamicIcon, { name, size, strokeWidth: props.strokeWidth || 2, "aria-hidden": "true" });
      } catch (error) {
        /* fall through */
      }
    }
    return h("span", { className: "pfz-icon-fallback", "aria-hidden": "true" }, "•");
  }

  function PhaseBadge(props) {
    const locale = props.locale;
    const phase = props.phase === "break" ? "break" : "focus";
    const running = Boolean(props.running);
    const label = phase === "break"
      ? tx(locale)("休息", "Break")
      : tx(locale)("专注", "Focus");
    return h(
      "span",
      { className: "pfz-badge pfz-badge-" + phase + (running ? " is-live" : "") },
      h("span", { className: "pfz-badge-dot" }),
      label + (running ? tx(locale)("中", "ing") : ""),
    );
  }

  function TimerRing(props) {
    const total = Math.max(1, props.duration || 0);
    const progress = Math.min(1, Math.max(0, Number(props.progress) || 0));
    const radius = 56;
    const circumference = 2 * Math.PI * radius;
    return h(
      "svg",
      { className: "pfz-ring " + (props.phase === "break" ? "is-break" : "is-focus"), viewBox: "0 0 128 128", "aria-hidden": "true" },
      h("circle", { className: "pfz-ring-track", cx: 64, cy: 64, r: radius }),
      h("circle", {
        className: "pfz-ring-fill",
        cx: 64,
        cy: 64,
        r: radius,
        strokeDasharray: circumference,
        strokeDashoffset: circumference * (1 - progress),
        transform: "rotate(-90 64 64)",
      }),
    );
  }

  function ErrorNote(props) {
    const locale = props.locale;
    return h(
      "div",
      { className: "pfz-error", role: "alert" },
      h(Icon, { name: "bell", size: 15 }),
      h("span", { className: "pfz-error-text" }, tx(locale)("请求失败：", "Request failed: ") + props.error),
      h(
        "button",
        { type: "button", className: "pfz-btn pfz-btn-ghost pfz-btn-sm", onClick: () => syncStatus() },
        tx(locale)("重试", "Retry"),
      ),
    );
  }

  function ProgressBar(props) {
    const percent = Math.max(0, Math.min(100, Math.round((Number(props.value) || 0) * 100)));
    return h(
      "div",
      { className: "pfz-bar" + (props.tone ? " pfz-bar-" + props.tone : ""), role: "progressbar", "aria-valuemin": 0, "aria-valuemax": 100, "aria-valuenow": percent },
      h("span", { className: "pfz-bar-fill", style: { width: percent + "%" } }),
    );
  }

  /** Shared primary action button for the timer: start / pause / resume. */
  function TimerActionButton(props) {
    const locale = props.locale;
    const timer = props.timer;
    const busy = timer.busy;
    let label;
    let handler;
    let icon;
    if (timer.running) {
      label = tx(locale)("暂停", "Pause");
      handler = pauseFocus;
      icon = "pause";
    } else if (!timer.idle && timer.remaining > 0) {
      label = tx(locale)("继续", "Resume");
      handler = resumeFocus;
      icon = "play";
    } else {
      label = tx(locale)("开始专注", "Start focus");
      handler = () => startFocus();
      icon = "play";
    }
    return h(
      "button",
      {
        type: "button",
        className: "pfz-btn pfz-btn-primary" + (props.small ? " pfz-btn-sm" : ""),
        onClick: handler,
        disabled: Boolean(busy),
        "data-pfz-action": timer.running ? "pause" : timer.idle ? "start" : "resume",
      },
      h(Icon, { name: icon, size: props.small ? 13 : 16 }),
      h("span", null, busy ? tx(locale)("处理中…", "Working…") : label),
    );
  }

  // --- 1. page (native, keepAlive) ---------------------------------------

  function Dashboard(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const timer = useTimerView();
    const state = useStore(store);
    const { notes, error } = state;
    const tasks = state.tasks;
    const workspaceCode = typeof props.workspaceCode === "string" ? props.workspaceCode : (ctx.workspaceCode || "");
    const focusedTask = focusedTaskForWorkspace(state.focusedTask, workspaceCode);
    // Never render a task snapshot loaded for another workspace: right after a
    // workspace switch, `state.tasks` may still hold the previous workspace's
    // items until the reload effect below runs.
    const workspaceTasks = tasks.workspaceCode === workspaceCode
      ? tasks
      : { status: "idle", workspaceCode, items: [], error: null };
    const [showTaskPicker, setShowTaskPicker] = useState(false);
    const settings = timer.settings;
    const goal = Math.max(1, settings.dailyGoal);
    const goalProgress = Math.min(1, timer.completedSessions / goal);

    // Only the dashboard (slot = `page`) publishes the pack's PACK_PAGE origin
    // page context; keepAlive pages stop publishing while not active.
    useEffect(() => {
      if (props.active === false) {
        clearPageContext();
        return undefined;
      }
      applyPageContext("dashboard", locale);
      return () => clearPageContext();
    }, [locale, timer.phase, timer.running, timer.completedSessions, focusedTask && focusedTask.taskCode, props.active]);

    // `/api/v1/tasks` is workspace scoped. If the workspace changes while the
    // picker is open, drop the previous snapshot and reload for the new
    // workspace; a closed picker reloads on next open via toggleTaskPicker.
    useEffect(() => {
      if (!showTaskPicker) return undefined;
      const current = store.get().tasks;
      if (current.workspaceCode !== workspaceCode || current.status === "idle") {
        loadTasks(true, workspaceCode);
      }
      return undefined;
    }, [showTaskPicker, workspaceCode]);

    const quickMinutes = [15, 25, 45, 50];

    function openAssistant() {
      try {
        if (ctx.chat && typeof ctx.chat.openAssistant === "function") {
          ctx.chat.openAssistant({
            prefill: tx(locale)("帮我启动一个 " + settings.focusMinutes + " 分钟番茄钟，并告诉我现在还剩多久。", "Start a " + settings.focusMinutes + " minute pomodoro for me and tell me how much time is left."),
            autoSend: false,
          });
          return;
        }
      } catch (error) {
        /* ignore */
      }
      toast(tx(locale)("请从主界面打开番茄钟助手", "Open the Pomodoro Coach from the main chat window"), "info");
    }

    function toggleTaskPicker() {
      const next = !showTaskPicker;
      setShowTaskPicker(next);
      if (next && (tasks.workspaceCode !== workspaceCode || (tasks.status !== "loaded" && tasks.status !== "loading"))) {
        loadTasks(true, workspaceCode);
      }
    }

    function pickTask(task) {
      // A task that explicitly names another workspace must never be pinned
      // into the current one (the list is already filtered by workspace).
      if (!task || (task.workspaceCode && task.workspaceCode !== workspaceCode)) return;
      if (focusOnTask(task, workspaceCode, locale)) setShowTaskPicker(false);
    }

    return h(
      "div",
      { className: "pfz-page", "data-pfz-page": "dashboard" },
      h(
        "header",
        { className: "pfz-hero" },
        h(
          "div",
          { className: "pfz-hero-text" },
          h(
            "div",
            { className: "pfz-eyebrow" },
            h(Icon, { name: "timer", size: 14 }),
            "POMODORO FOCUS · v" + PACK_VERSION,
          ),
          h("h1", { className: "pfz-title" }, tx(locale)("番茄专注工作台", "Pomodoro Focus workspace")),
          h(
            "p",
            { className: "pfz-subtitle" },
            tx(locale)(
              "25 分钟一个番茄，把今天最重要的事推进下去。计时状态由沙箱化的 WASM 后端工具维护，并在所有插槽间实时同步。",
              "One 25-minute pomodoro at a time. The timer state lives in the sandboxed WASM backend and stays in sync across every surface.",
            ),
          ),
        ),
        h(
          "div",
          { className: "pfz-hero-actions" },
          h(
            "button",
            {
              type: "button",
              className: "pfz-btn pfz-btn-primary",
              onClick: () => createFocusConversation(locale),
              disabled: Boolean(timer.busy),
              title: tx(locale)("用番茄钟助手新建一个来源为 PACK_PAGE 的专注会话", "Create a PACK_PAGE focus session with the Pomodoro Coach agent"),
            },
            h(Icon, { name: "sparkles", size: 15 }),
            tx(locale)("新建专注对话", "New focus chat"),
          ),
          h(
            "button",
            { type: "button", className: "pfz-btn pfz-btn-ghost", onClick: openAssistant },
            h(Icon, { name: "sparkles", size: 15 }),
            tx(locale)("和番茄钟助手聊聊", "Talk to Pomodoro Coach"),
          ),
          h(
            "button",
            {
              type: "button",
              className: "pfz-btn pfz-btn-ghost",
              onClick: () => navigate("/capability-pages/" + PACK_ID + "/details"),
            },
            h(Icon, { name: "file-text", size: 15 }),
            tx(locale)("打开 iframe 详情页", "Open iframe details page"),
          ),
        ),
      ),
      error ? h(ErrorNote, { locale, error }) : null,
      h(
        "div",
        { className: "pfz-grid" },
        h(
          "section",
          { className: "pfz-card pfz-timer-card", "data-pfz-card": "timer" },
          h(
            "div",
            { className: "pfz-timer-head" },
            h(PhaseBadge, { locale, phase: timer.phase, running: timer.running }),
            h(
              "span",
              { className: "pfz-timer-meta" },
              timer.idle
                ? tx(locale)("空闲 · 随时开始", "Idle · ready when you are")
                : timer.running
                  ? tx(locale)("运行中 · 由后端计时", "Running · timed by the backend")
                  : tx(locale)("已暂停 · 保留剩余时间", "Paused · remaining time kept"),
            ),
          ),
          h(
            "div",
            { className: "pfz-ring-wrap" },
            h(TimerRing, { phase: timer.phase, progress: timer.progress, duration: timer.duration }),
            h(
              "div",
              { className: "pfz-ring-center" },
              h("div", { className: "pfz-clock", "data-pfz-clock": "" }, timer.ready ? formatClock(timer.remaining) : "--:--"),
              h(
                "div",
                { className: "pfz-clock-sub" },
                timer.phase === "break"
                  ? tx(locale)("休息", "Break") + " · " + formatMinutes(timer.duration) + tx(locale)(" 分钟", " min")
                  : tx(locale)("专注", "Focus") + " · " + formatMinutes(timer.duration) + tx(locale)(" 分钟", " min"),
              ),
            ),
          ),
          h(
            "div",
            { className: "pfz-timer-actions" },
            h(TimerActionButton, { locale, timer }),
            h(
              "button",
              {
                type: "button",
                className: "pfz-btn pfz-btn-ghost",
                onClick: () => resetFocus(false),
                disabled: Boolean(timer.busy) || (timer.idle && timer.completedSessions === 0),
                title: tx(locale)("回到空闲的专注计时", "Return to an idle focus timer"),
              },
              h(Icon, { name: "rotate-ccw", size: 15 }),
              tx(locale)("重置", "Reset"),
            ),
          ),
          h(
            "div",
            { className: "pfz-quick" },
            h("span", { className: "pfz-quick-label" }, tx(locale)("快速开始", "Quick start")),
            ...quickMinutes.map((minutes) =>
              h(
                "button",
                {
                  key: minutes,
                  type: "button",
                  className: "pfz-chip" + (timer.settings.focusMinutes === minutes ? " is-selected" : ""),
                  onClick: () => startFocus(minutes),
                  disabled: Boolean(timer.busy),
                  title: tx(locale)("开始一个 " + minutes + " 分钟的专注", "Start a " + minutes + " minute focus"),
                },
                minutes + tx(locale)(" 分钟", " min"),
              ),
            ),
          ),
          h(
            "div",
            { className: "pfz-timer-foot" },
            h(
              "span",
              null,
              h(Icon, { name: "flag", size: 13 }),
              tx(locale)(" 本轮开始于 ", " This session started at ") + formatStartedAt(timer.startedAt, locale),
            ),
            h(
              "span",
              null,
              h(Icon, { name: "check-circle", size: 13 }),
              tx(locale)(" 已完成 ", " completed ") + timer.completedSessions + tx(locale)(" 个番茄", " pomodoros"),
            ),
          ),
        ),
        h(
          "div",
          { className: "pfz-col" },
          h(
            "section",
            { className: "pfz-card", "data-pfz-card": "stats" },
            h(
              "div",
              { className: "pfz-card-head" },
              h("h2", { className: "pfz-card-title" }, tx(locale)("今日专注", "Today's focus")),
              h("span", { className: "pfz-muted" }, tx(locale)("目标 ", "Goal ") + goal + tx(locale)(" 个番茄", " pomodoros")),
            ),
            h(
              "div",
              { className: "pfz-stats" },
              h(
                "div",
                { className: "pfz-stat" },
                h("span", { className: "pfz-stat-value" }, String(timer.completedSessions)),
                h("span", { className: "pfz-stat-label" }, tx(locale)("已完成番茄", "Completed")),
              ),
              h(
                "div",
                { className: "pfz-stat" },
                h("span", { className: "pfz-stat-value" }, String(timer.completedSessions * settings.focusMinutes)),
                h("span", { className: "pfz-stat-label" }, tx(locale)("专注分钟", "Focus minutes")),
              ),
              h(
                "div",
                { className: "pfz-stat" },
                h("span", { className: "pfz-stat-value" }, String(Math.max(0, goal - timer.completedSessions))),
                h("span", { className: "pfz-stat-label" }, tx(locale)("距今日目标", "To daily goal")),
              ),
            ),
            h(ProgressBar, { value: goalProgress, tone: "primary" }),
            h(
              "p",
              { className: "pfz-muted pfz-stats-note" },
              tx(locale)(
                "完成一个专注时段会自动记一次番茄并进入休息；休息结束后回到空闲的专注计时。",
                "Finishing a focus block counts a pomodoro and starts the break automatically; after the break the timer returns to idle.",
              ),
            ),
          ),
          h(
            "section",
            { className: "pfz-card", "data-pfz-card": "focused-task" },
            h(
              "div",
              { className: "pfz-card-head" },
              h("h2", { className: "pfz-card-title" }, tx(locale)("当前专注任务", "Focused task")),
              h(
                "button",
                {
                  type: "button",
                  className: "pfz-link",
                  onClick: toggleTaskPicker,
                  "aria-expanded": showTaskPicker ? "true" : "false",
                },
                showTaskPicker
                  ? tx(locale)("收起任务选择", "Hide task picker")
                  : tx(locale)("选择任务 →", "Pick a task →"),
              ),
            ),
            showTaskPicker
              ? h(
                  "div",
                  { className: "pfz-task-picker", "data-pfz-card": "task-picker" },
                  workspaceTasks.status === "loading" || workspaceTasks.status === "idle"
                    ? h("p", { className: "pfz-muted" }, tx(locale)("正在读取任务…（首次会弹出宿主授权框）", "Loading tasks… (the host asks for consent the first time)"))
                    : workspaceTasks.status === "error"
                      ? h(
                          "div",
                          { className: "pfz-task-picker-error", role: "alert" },
                          h("p", { className: "pfz-muted" }, workspaceTasks.error || tx(locale)("无法读取任务", "Could not load tasks")),
                          h(
                            "button",
                            { type: "button", className: "pfz-btn pfz-btn-ghost pfz-btn-sm", onClick: () => loadTasks(true, workspaceCode) },
                            tx(locale)("重试", "Retry"),
                          ),
                        )
                      : workspaceTasks.items.length === 0
                        ? h("p", { className: "pfz-muted" }, tx(locale)("当前工作区还没有任务。", "No tasks in this workspace yet."))
                        : h(
                            "div",
                            { className: "pfz-task-picker-list" },
                            ...workspaceTasks.items.slice(0, 5).map((task) => {
                              const code = task.taskCode || task.code || "";
                              const selected = focusedTask && focusedTask.taskCode === code;
                              return h(
                                "button",
                                {
                                  key: code || taskTitle(task),
                                  type: "button",
                                  className: "pfz-chip" + (selected ? " is-selected" : ""),
                                  onClick: () => pickTask(task),
                                  title: code || taskTitle(task),
                                },
                                taskTitle(task),
                              );
                            }),
                          ),
                )
              : null,
            focusedTask
              ? h(
                  "div",
                  { className: "pfz-focus-task" },
                  h(
                    "div",
                    { className: "pfz-focus-task-main" },
                    h("span", { className: "pfz-focus-task-title" }, focusedTask.title),
                    h("span", { className: "pfz-focus-task-meta" }, [focusedTask.taskCode, focusedTask.status].filter(Boolean).join(" · ")),
                  ),
                  h(
                    "button",
                    {
                      type: "button",
                      className: "pfz-btn pfz-btn-ghost pfz-btn-sm",
                      onClick: () => {
                        setFocusedTask(null);
                        toast(tx(locale)("已取消专注任务", "Focused task cleared"), "info");
                      },
                    },
                    tx(locale)("清除", "Clear"),
                  ),
                )
              : h(
                  "p",
                  { className: "pfz-muted" },
                  tx(locale)(
                    "还没有选择任务。打开右侧「专注任务」标签页，从 /api/v1/tasks 选择一项任务（首次会弹出宿主原生授权框）。",
                    "No task selected yet. Open the \"Focus Tasks\" right-panel tab and pick one from /api/v1/tasks (the host asks for consent the first time).",
                  ),
                ),
          ),
          h(
            "section",
            { className: "pfz-card", "data-pfz-card": "notes" },
            h(
              "div",
              { className: "pfz-card-head" },
              h("h2", { className: "pfz-card-title" }, tx(locale)("专注笔记", "Focus notes")),
              h("span", { className: "pfz-muted" }, notes.length + tx(locale)(" 条", " saved")),
            ),
            notes.length === 0
              ? h(
                  "p",
                  { className: "pfz-muted" },
                  tx(locale)(
                    "在对话消息操作栏点击「记笔记」，内容会保存在本机的专注笔记里。",
                    "Use the \"Save Note\" action under any chat message to collect notes locally.",
                  ),
                )
              : h(
                  "ul",
                  { className: "pfz-note-list" },
                  ...notes.slice(0, 3).map((note) =>
                    h(
                      "li",
                      { key: note.id, className: "pfz-note-item" },
                      h("span", { className: "pfz-note-text" }, note.text),
                      h("span", { className: "pfz-note-time" }, formatEventTime(note.at, locale)),
                    ),
                  ),
                ),
            h(
              "div",
              { className: "pfz-card-actions" },
              h(
                "button",
                { type: "button", className: "pfz-link", onClick: () => navigate("/settings/capability-pages/" + PACK_ID + "/settings") },
                tx(locale)("打开专注设置 →", "Open focus settings →"),
              ),
              h(
                "button",
                {
                  type: "button",
                  className: "pfz-link",
                  onClick: () => updateSettings({ overlayHidden: !settings.overlayHidden }),
                },
                settings.overlayHidden ? tx(locale)("显示专注浮窗", "Show focus overlay") : tx(locale)("隐藏专注浮窗", "Hide focus overlay"),
              ),
            ),
          ),
        ),
      ),
    );
  }

  // --- 2. topbar.action --------------------------------------------------

  function TopbarPill(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const timer = useTimerView();
    const running = timer.running;
    return h(
      "button",
      {
        type: "button",
        className: "pfz-pill" + (running ? " is-live" : "") + (timer.phase === "break" ? " is-break" : ""),
        onClick: () => navigate("/capability-pages/" + PACK_ID + "/dashboard"),
        title: tx(locale)("打开番茄专注工作台", "Open Pomodoro Focus workspace"),
        "data-pfz-slot": "topbar-pill",
      },
      h("span", { className: "pfz-pill-dot" }),
      h(Icon, { name: timer.phase === "break" ? "coffee" : "timer", size: 15 }),
      h("span", { className: "pfz-pill-time" }, timer.ready ? formatClock(timer.remaining) : "--:--"),
      h(
        "span",
        { className: "pfz-pill-label" },
        timer.phase === "break"
          ? tx(locale)("休息", "Break")
          : running
            ? tx(locale)("专注中", "Focus")
            : timer.idle
              ? tx(locale)("番茄钟", "Pomodoro")
              : tx(locale)("已暂停", "Paused"),
      ),
    );
  }

  // --- 3. shell.overlay --------------------------------------------------

  function LocalFloatingFrame(props) {
    const [pos, setPos] = useState(() => {
      const saved = readJson(STORAGE_PREFIX + ".float-fallback", null);
      return saved && Number.isFinite(saved.right) && Number.isFinite(saved.bottom)
        ? { right: saved.right, bottom: saved.bottom }
        : { right: 24, bottom: 96 };
    });
    const drag = useRef(null);
    const moved = useRef(false);

    function onPointerDown(event) {
      if (event.button !== 0) return;
      drag.current = { x: event.clientX, y: event.clientY, right: pos.right, bottom: pos.bottom };
      moved.current = false;
      try {
        event.currentTarget.setPointerCapture(event.pointerId);
      } catch (error) {
        /* ignore */
      }
      event.preventDefault();
    }
    function onPointerMove(event) {
      const start = drag.current;
      if (!start) return;
      moved.current = true;
      const next = {
        right: Math.min(Math.max(8, start.right - (event.clientX - start.x)), Math.max(8, window.innerWidth - 160)),
        bottom: Math.min(Math.max(8, start.bottom - (event.clientY - start.y)), Math.max(8, window.innerHeight - 120)),
      };
      setPos(next);
    }
    function onPointerUp(event) {
      if (!drag.current) return;
      drag.current = null;
      try {
        event.currentTarget.releasePointerCapture(event.pointerId);
      } catch (error) {
        /* ignore */
      }
      if (moved.current) writeJson(STORAGE_PREFIX + ".float-fallback", pos);
    }

    return h(
      "section",
      {
        className: "pfz-float pfz-float-fallback",
        style: { right: pos.right + "px", bottom: pos.bottom + "px" },
        "data-pfz-slot": "float-timer",
        "aria-label": typeof props.title === "string" ? props.title : "Focus Overlay",
      },
      h(
        "div",
        {
          className: "pfz-float-head",
          onPointerDown,
          onPointerMove,
          onPointerUp,
          onPointerCancel: onPointerUp,
        },
        h(Icon, { name: "clock", size: 14 }),
        h("span", { className: "pfz-float-title" }, props.title),
        props.onClose
          ? h(
              "button",
              { type: "button", className: "pfz-iconbtn", onClick: props.onClose, title: tx(ctx.locale)("隐藏浮窗", "Hide overlay"), "data-no-drag": "" },
              h(Icon, { name: "x", size: 13 }),
            )
          : null,
      ),
      h("div", { className: "pfz-float-body" }, props.children),
    );
  }

  function OverlayTimer(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const timer = useTimerView();
    const settings = timer.settings;
    const state = useStore(store);
    const error = state.error;

    if (settings.overlayHidden) return null;

    const Frame = (ctx.ui && ctx.ui.FloatingPanelFrame) || runtime.FloatingPanelFrame || null;

    const content = h(
      "div",
      { className: "pfz-overlay", "data-pfz-slot": "float-timer" },
      h(
        "div",
        { className: "pfz-overlay-top" },
        h(PhaseBadge, { locale, phase: timer.phase, running: timer.running }),
        h("span", { className: "pfz-muted pfz-overlay-session" }, "#" + (timer.completedSessions + (timer.idle ? 0 : 1))),
      ),
      h("div", { className: "pfz-overlay-clock" }, timer.ready ? formatClock(timer.remaining) : "--:--"),
      h(
        "div",
        { className: "pfz-overlay-label" },
        timer.idle
          ? tx(locale)("准备开始一个番茄钟", "Ready for a pomodoro")
          : timer.running
            ? tx(locale)("保持专注，别让这个番茄停下来", "Stay with it — keep this pomodoro going")
            : tx(locale)("已暂停，随时继续", "Paused — resume when ready"),
      ),
      h(ProgressBar, { value: timer.progress, tone: timer.phase === "break" ? "accent" : "primary" }),
      h(
        "div",
        { className: "pfz-overlay-actions" },
        h(TimerActionButton, { locale, timer, small: true }),
        h(
          "button",
          {
            type: "button",
            className: "pfz-iconbtn pfz-iconbtn-border",
            onClick: () => resetFocus(false),
            disabled: Boolean(timer.busy) || (timer.idle && timer.completedSessions === 0),
            title: tx(locale)("重置计时", "Reset timer"),
          },
          h(Icon, { name: "rotate-ccw", size: 14 }),
        ),
        h(
          "button",
          {
            type: "button",
            className: "pfz-iconbtn pfz-iconbtn-border",
            onClick: () => navigate("/capability-pages/" + PACK_ID + "/dashboard"),
            title: tx(locale)("打开完整工作台", "Open the workspace"),
          },
          h(Icon, { name: "arrow-right", size: 14 }),
        ),
      ),
      error ? h("div", { className: "pfz-overlay-error" }, error) : null,
    );

    if (Frame) {
      return h(
        Frame,
        {
          title: tx(locale)("专注浮窗", "Focus Overlay"),
          icon: h(Icon, { name: "clock", size: 14 }),
          storageKey: STORAGE_PREFIX + ".overlay-frame",
          defaultSize: { width: 304, height: 286 },
          minWidth: 260,
          minHeight: 220,
          maxWidth: 480,
          maxHeight: 560,
          onClose: () => updateSettings({ overlayHidden: true }),
          children: content,
        },
      );
    }

    return h(LocalFloatingFrame, { title: tx(locale)("专注浮窗", "Focus Overlay"), onClose: () => updateSettings({ overlayHidden: true }) }, content);
  }

  // --- 4. sidebar.widget -------------------------------------------------

  function SidebarWidget(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const timer = useTimerView();
    const goal = Math.max(1, timer.settings.dailyGoal);
    const progress = Math.min(1, timer.completedSessions / goal);
    return h(
      "div",
      { className: "pfz-widget", "data-pfz-slot": "focus-widget" },
      h(
        "div",
        { className: "pfz-widget-head" },
        h("span", { className: "pfz-widget-icon" }, h(Icon, { name: "clock", size: 15 })),
        h("span", { className: "pfz-widget-title" }, tx(locale)("今日专注", "Today Focus")),
        h(
          "button",
          {
            type: "button",
            className: "pfz-iconbtn",
            onClick: () => navigate("/capability-pages/" + PACK_ID + "/dashboard"),
            title: tx(locale)("打开番茄专注工作台", "Open the Pomodoro Focus workspace"),
          },
          h(Icon, { name: "chevron-right", size: 14 }),
        ),
      ),
      h(
        "div",
        { className: "pfz-widget-score" },
        h("span", { className: "pfz-widget-number" }, String(timer.completedSessions)),
        h("span", { className: "pfz-widget-goal" }, "/ " + goal + tx(locale)(" 番茄", " pomodoros")),
      ),
      h(ProgressBar, { value: progress, tone: timer.phase === "break" ? "accent" : "primary" }),
      h(
        "div",
        { className: "pfz-widget-status" },
        timer.ready
          ? timer.idle
            ? tx(locale)("空闲 · 开始一个番茄", "Idle · start a pomodoro")
            : (timer.phase === "break" ? tx(locale)("休息 ", "Break ") : tx(locale)("专注 ", "Focus ")) + formatClock(timer.remaining)
          : tx(locale)("正在同步计时…", "Syncing timer…"),
      ),
      h(
        "div",
        { className: "pfz-widget-actions" },
        h(TimerActionButton, { locale, timer, small: true }),
      ),
    );
  }

  // --- 5. right-panel.tab ------------------------------------------------

  function TaskFocusPanel(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const state = useStore(store);
    const timer = useTimerView();
    const tasks = state.tasks;
    const workspaceCode = typeof props.workspaceCode === "string" ? props.workspaceCode : (ctx.workspaceCode || "");
    const focusedTask = focusedTaskForWorkspace(state.focusedTask, workspaceCode);
    const scope = props.scope || "global";
    // Never render or select a snapshot that belongs to another workspace: the
    // effect below reloads when the active workspace changes.
    const workspaceTasks = tasks.workspaceCode === workspaceCode
      ? tasks
      : { status: "idle", workspaceCode, items: [], error: null };

    // Tasks are scoped to the active workspace: reload whenever it changes and
    // never fall back to an unscoped /api/v1/tasks request (which lists every
    // workspace's tasks).
    useEffect(() => {
      const snapshot = store.get();
      if (snapshot.focusedTask && snapshot.focusedTask.workspaceCode !== workspaceCode) {
        setFocusedTask(null);
      }
      const current = snapshot.tasks;
      if (!workspaceCode) {
        store.set((value) => ({
          ...value,
          tasks: {
            status: "error",
            workspaceCode: "",
            items: [],
            error: tx(ctx.locale)("当前没有选择工作区，无法读取任务。", "No workspace is selected, so tasks cannot be loaded."),
          },
        }));
        return;
      }
      if (current.workspaceCode !== workspaceCode || current.status === "idle") {
        loadTasks(true, workspaceCode);
      }
    }, [workspaceCode]);

    function selectTask(task) {
      // NOTE: a right-panel tab is not a `page` surface, so it must never
      // publish a PACK_PAGE origin through ctx.context.setPageContext.
      // The selection is local state; use "带入对话" (attachContext) for
      // transient context instead.
      if (!task || (task.workspaceCode && task.workspaceCode !== workspaceCode)) return;
      focusOnTask(task, workspaceCode, locale);
    }

    function attachTaskToChat() {
      if (!focusedTask) return;
      try {
        if (ctx.chat && typeof ctx.chat.attachContext === "function") {
          ctx.chat.attachContext(buildAttachContext(locale, { focusedTask }));
        }
        if (ctx.chat && typeof ctx.chat.insertDraft === "function") {
          const draft = tx(locale)(
            "我接下来要专注的任务是《" + focusedTask.title + "》。",
            "The task I am focusing on next is \"" + focusedTask.title + "\".",
          );
          ctx.chat.insertDraft(draft, "append");
        }
        toast(tx(locale)("已把任务上下文带入对话（未自动发送）", "Task context added to the composer (not sent)"), "success");
      } catch (error) {
        toast(errorMessage(error), "error");
      }
    }

    const items = workspaceTasks.items.slice(0, 12);

    return h(
      "div",
      { className: "pfz-tasks", "data-pfz-slot": "task-focus", "data-pfz-scope": scope },
      h(
        "div",
        { className: "pfz-tasks-head" },
        h(
          "div",
          null,
          h("h2", { className: "pfz-card-title" }, h(Icon, { name: "list-todo", size: 15 }), tx(locale)("专注任务", "Focus Tasks")),
          h(
            "p",
            { className: "pfz-muted pfz-tasks-sub" },
            tx(locale)(
              "从 /api/v1/tasks 读取当前工作区任务，选一个作为本次专注的目标。首次读取会弹出宿主原生授权框（host.tasks.read）。",
              "Reads /api/v1/tasks for this workspace and pins one task as the focus goal. The first read triggers the host consent dialog (host.tasks.read).",
            ),
          ),
        ),
        h(
          "div",
          { className: "pfz-tasks-buttons" },
          focusedTask
            ? h(
                "button",
                { type: "button", className: "pfz-btn pfz-btn-ghost pfz-btn-sm", onClick: attachTaskToChat },
                h(Icon, { name: "sparkles", size: 13 }),
                tx(locale)("带入对话", "Attach to chat"),
              )
            : null,
          h(
            "button",
            {
              type: "button",
              className: "pfz-btn pfz-btn-ghost pfz-btn-sm",
              onClick: () => loadTasks(true, workspaceCode),
              disabled: workspaceTasks.status === "loading",
              title: tx(locale)("重新读取任务", "Reload tasks"),
            },
            h(Icon, { name: "refresh-cw", size: 13 }),
            tx(locale)("刷新", "Refresh"),
          ),
        ),
      ),
      focusedTask
        ? h(
            "div",
            { className: "pfz-tasks-focus" },
            h(Icon, { name: "target", size: 15 }),
            h("span", { className: "pfz-tasks-focus-label" }, tx(locale)("当前专注：", "Focusing: ")),
            h("span", { className: "pfz-tasks-focus-title" }, focusedTask.title),
            h(
              "span",
              { className: "pfz-tasks-focus-time" },
              timer.idle ? formatClock(timer.settings.focusMinutes * 60) : formatClock(timer.remaining),
            ),
          )
        : null,
      workspaceTasks.status === "loading" || (workspaceTasks.status === "idle" && !workspaceTasks.error)
        ? h(
            "div",
            { className: "pfz-tasks-state" },
            h("span", { className: "pfz-spinner", "aria-hidden": "true" }),
            tx(locale)("正在读取任务…（如弹出授权框，请允许 host.tasks.read）", "Loading tasks… (allow host.tasks.read if the host asks)"),
          )
        : null,
      workspaceTasks.status === "error"
        ? h(
            "div",
            { className: "pfz-tasks-error", role: "alert" },
            h(Icon, { name: "bell", size: 15 }),
            h(
              "div",
              { className: "pfz-tasks-error-body" },
              h("strong", null, tx(locale)("无法读取任务", "Could not load tasks")),
              h("span", null, workspaceTasks.error),
              h(
                "span",
                { className: "pfz-muted" },
                tx(locale)(
                  "若刚刚拒绝了 host.tasks.read 授权，可点击重试重新触发宿主授权框，或在能力包详情页重新授予。",
                  "If you denied the host.tasks.read consent, retry to trigger it again or re-grant it on the capability pack detail page.",
                ),
              ),
            ),
            h(
              "button",
              { type: "button", className: "pfz-btn pfz-btn-primary pfz-btn-sm", onClick: () => loadTasks(true, workspaceCode) },
              tx(locale)("重新请求授权", "Request again"),
            ),
          )
        : null,
      workspaceTasks.status === "loaded"
        ? items.length === 0
          ? h(
              "div",
              { className: "pfz-tasks-state" },
              h(Icon, { name: "flag", size: 15 }),
              tx(locale)("当前工作区还没有任务。可以先在任务管理里创建一项。", "No tasks in this workspace yet. Create one in task management first."),
            )
          : h(
              "ul",
              { className: "pfz-task-list" },
              ...items.map((task) => {
                const code = task.taskCode || task.code || "";
                const selected = focusedTask && focusedTask.taskCode === code;
                const progressValue = Number.isFinite(Number(task.progress)) ? Math.min(1, Math.max(0, Number(task.progress) / 100)) : 0;
                return h(
                  "li",
                  { key: code || taskTitle(task), className: "pfz-task-item" + (selected ? " is-selected" : "") },
                  h(
                    "button",
                    {
                      type: "button",
                      className: "pfz-task-main",
                      onClick: () => selectTask(task),
                      "aria-pressed": selected ? "true" : "false",
                    },
                    h(
                      "span",
                      { className: "pfz-task-title-row" },
                      h("span", { className: "pfz-task-title" }, taskTitle(task)),
                      selected ? h(Icon, { name: "check", size: 14 }) : null,
                    ),
                    h(
                      "span",
                      { className: "pfz-task-meta" },
                      [code, task.status, task.priority == null ? "" : "P" + task.priority].filter(Boolean).join(" · "),
                    ),
                    progressValue > 0 ? h(ProgressBar, { value: progressValue, tone: selected ? "primary" : "" }) : null,
                  ),
                  h(
                    "button",
                    {
                      type: "button",
                      className: "pfz-iconbtn pfz-iconbtn-border",
                      onClick: () => {
                        selectTask(task);
                        startFocus();
                      },
                      title: tx(locale)("设为专注任务并开始计时", "Focus this task and start the timer"),
                    },
                    h(Icon, { name: "play", size: 13 }),
                  ),
                );
              }),
            )
        : null,
    );
  }

  // --- 6. bottom-panel.tab ------------------------------------------------

  function EventLog(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const state = useStore(store);
    const events = state.events;

    function topicLabel(topic) {
      const pair = EVENT_TOPIC_LABELS[topic];
      return pair ? tx(locale)(pair[0], pair[1]) : topic;
    }

    function detailText(event) {
      if (event.data == null) return "";
      if (typeof event.data === "string") return event.data;
      try {
        const json = JSON.stringify(event.data);
        return json.length > 120 ? json.slice(0, 117) + "…" : json;
      } catch (error) {
        return "";
      }
    }

    return h(
      "div",
      { className: "pfz-log", "data-pfz-slot": "event-log" },
      h(
        "div",
        { className: "pfz-log-head" },
        h(
          "div",
          { className: "pfz-log-titlewrap" },
          h("span", { className: "pfz-card-title" }, h(Icon, { name: "terminal", size: 15 }), tx(locale)("专注事件日志", "Focus Event Log")),
          h("span", { className: "pfz-log-count" }, events.length + tx(locale)(" 条事件", " events")),
        ),
        h(
          "div",
          { className: "pfz-log-actions" },
          h(
            "button",
            { type: "button", className: "pfz-btn pfz-btn-ghost pfz-btn-sm", onClick: () => syncStatus() },
            h(Icon, { name: "refresh-cw", size: 13 }),
            tx(locale)("同步状态", "Sync state"),
          ),
          h(
            "button",
            {
              type: "button",
              className: "pfz-btn pfz-btn-ghost pfz-btn-sm",
              onClick: () => store.set({ events: [] }),
              disabled: events.length === 0,
            },
            tx(locale)("清空", "Clear"),
          ),
        ),
      ),
      events.length === 0
        ? h(
            "div",
            { className: "pfz-log-empty" },
            tx(locale)(
              "还没有事件。调用番茄钟工具（在对话里或上方按钮）后，SSE 的 tool.completed 事件会实时出现在这里。",
              "No events yet. After a pomodoro tool runs (from chat or a button), SSE tool.completed events appear here in real time.",
            ),
          )
        : h(
            "ul",
            { className: "pfz-log-list" },
            ...events.map((event) => {
              const base = toolBaseName(event.callName || event.toolName || "");
              const detail = detailText(event);
              return h(
                "li",
                { key: event.key, className: "pfz-log-item" + (event.ok ? "" : " is-error"), title: JSON.stringify({ topic: event.topic, toolName: event.toolName, callName: event.callName, data: event.data }) },
                h("span", { className: "pfz-log-time" }, formatEventTime(event.timestamp, locale)),
                h("span", { className: "pfz-log-topic pfz-log-topic-" + event.topic.replace(/[^a-z0-9]+/gi, "-").toLowerCase() }, topicLabel(event.topic)),
                base ? h("code", { className: "pfz-log-tool" }, base) : null,
                h(
                  "span",
                  { className: "pfz-log-ok" + (event.ok ? "" : " is-bad") },
                  event.ok ? "OK" : tx(locale)("失败", "FAIL"),
                ),
                detail ? h("span", { className: "pfz-log-detail" }, detail) : null,
              );
            }),
          ),
    );
  }

  // --- 7. workspace.home --------------------------------------------------

  function HomeCard(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const timer = useTimerView();
    const goal = Math.max(1, timer.settings.dailyGoal);
    const progress = Math.min(1, timer.completedSessions / goal);

    function openAssistant() {
      try {
        if (ctx.chat && typeof ctx.chat.openAssistant === "function") {
          ctx.chat.openAssistant({
            prefill: tx(locale)("启动一个 " + timer.settings.focusMinutes + " 分钟番茄钟，并告诉我结束时间。", "Start a " + timer.settings.focusMinutes + " minute pomodoro and tell me when it ends."),
            autoSend: false,
          });
          return;
        }
      } catch (error) {
        /* ignore */
      }
      toast(tx(locale)("请从主界面打开番茄钟助手", "Open the Pomodoro Coach from the main chat window"), "info");
    }

    return h(
      "section",
      { className: "pfz-home", "data-pfz-slot": "home-card" },
      h(
        "div",
        { className: "pfz-home-main" },
        h("div", { className: "pfz-home-icon" }, h(Icon, { name: "timer", size: 24 })),
        h(
          "div",
          null,
          h("div", { className: "pfz-eyebrow" }, tx(locale)("番茄专注工作台", "POMODORO FOCUS WORKSPACE")),
          h("h2", { className: "pfz-home-title" }, tx(locale)("用第一个番茄，开始今天最重要的那件事", "Start today's most important thing with one pomodoro")),
          h(
            "p",
            { className: "pfz-muted" },
            timer.idle
              ? tx(locale)("当前空闲。选一个时长，立刻开始一个专注时段。", "The timer is idle. Pick a length and start a focus session right now.")
              : tx(locale)("当前状态：", "Current: ") + (timer.phase === "break" ? tx(locale)("休息", "break") : tx(locale)("专注", "focus")) + " · " + formatClock(timer.remaining),
          ),
          h(
            "div",
            { className: "pfz-home-actions" },
            ...[15, 25, 45].map((minutes) =>
              h(
                "button",
                {
                  key: minutes,
                  type: "button",
                  className: minutes === timer.settings.focusMinutes ? "pfz-btn pfz-btn-primary pfz-btn-sm" : "pfz-btn pfz-btn-ghost pfz-btn-sm",
                  onClick: () => startFocus(minutes),
                  disabled: Boolean(timer.busy),
                },
                h(Icon, { name: "play", size: 13 }),
                minutes + tx(locale)(" 分钟", " min"),
              ),
            ),
            h(
              "button",
              { type: "button", className: "pfz-btn pfz-btn-ghost pfz-btn-sm", onClick: openAssistant },
              h(Icon, { name: "sparkles", size: 13 }),
              tx(locale)("问番茄钟助手", "Ask Pomodoro Coach"),
            ),
            h(
              "button",
              {
                type: "button",
                className: "pfz-link",
                onClick: () => navigate("/capability-pages/" + PACK_ID + "/dashboard"),
              },
              tx(locale)("打开工作台 →", "Open workspace →"),
            ),
          ),
        ),
      ),
      h(
        "div",
        { className: "pfz-home-side" },
        h("div", { className: "pfz-home-goal" }, String(timer.completedSessions), h("span", null, "/ " + goal)),
        h("span", { className: "pfz-muted" }, tx(locale)("今日番茄", "Today's pomodoros")),
        h(ProgressBar, { value: progress, tone: "primary" }),
      ),
    );
  }

  // --- 8. settings.page ---------------------------------------------------

  function SettingsPage(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const settings = useStore(settingsStore);
    const state = useStore(store);
    const timer = useTimerView();
    const notes = state.notes;
    const workspaceCode = typeof props.workspaceCode === "string" ? props.workspaceCode : (ctx.workspaceCode || "");
    // Only report the task count of the workspace currently selected.
    const workspaceTasks = state.tasks.workspaceCode === workspaceCode ? state.tasks : null;

    function changeSetting(key, value) {
      updateSettings({ [key]: value });
      toast(tx(locale)("设置已保存", "Settings saved"), "success");
    }

    async function clearStatistics() {
      const ok = await confirmAction(
        tx(locale)("确定要清空已完成的番茄统计吗？此操作不可撤销。", "Clear all completed pomodoro statistics? This cannot be undone."),
        tx(locale)("清空统计", "Clear statistics"),
        tx(locale)("清空", "Clear"),
      );
      if (!ok) return;
      await resetFocus(true);
    }

    async function clearAllNotes() {
      const ok = await confirmAction(
        tx(locale)("确定要删除全部 " + notes.length + " 条专注笔记吗？", "Delete all " + notes.length + " saved focus notes?"),
        tx(locale)("清空笔记", "Clear notes"),
        tx(locale)("清空", "Clear"),
      );
      if (!ok) return;
      setNotes([]);
      toast(tx(locale)("已清空专注笔记", "Focus notes cleared"), "info");
    }

    return h(
      "div",
      { className: "pfz-settings", "data-pfz-slot": "settings" },
      h(
        "header",
        { className: "pfz-hero pfz-settings-hero" },
        h(
          "div",
          null,
          h("div", { className: "pfz-eyebrow" }, h(Icon, { name: "settings", size: 14 }), "POMODORO FOCUS SETTINGS"),
          h("h1", { className: "pfz-title" }, tx(locale)("专注设置", "Focus Settings")),
          h(
            "p",
            { className: "pfz-subtitle" },
            tx(locale)(
              "调整默认专注时长、休息时长与每日目标。设置保存在本机（localStorage），开始计时时会传给 WASM 后端的 pomodoro_start。",
              "Tune the default focus length, break length and daily goal. Stored locally (localStorage) and passed to the WASM pomodoro_start tool when a session starts.",
            ),
          ),
        ),
      ),
      state.error ? h(ErrorNote, { locale, error: state.error }) : null,
      h(
        "div",
        { className: "pfz-settings-grid" },
        h(
          "section",
          { className: "pfz-card" },
          h("h2", { className: "pfz-card-title" }, h(Icon, { name: "timer", size: 15 }), tx(locale)("默认时长", "Default durations")),
          h(
            "label",
            { className: "pfz-field" },
            h("span", { className: "pfz-field-label" }, tx(locale)("专注时长", "Focus length")),
            h(
              "select",
              {
                className: "pfz-select",
                value: String(settings.focusMinutes),
                onChange: (event) => changeSetting("focusMinutes", clampInt(event.target.value, 1, 180)),
              },
              ...[15, 20, 25, 30, 45, 50, 60, 90].map((value) => h("option", { key: value, value: String(value) }, value + tx(locale)(" 分钟", " min"))),
              [15, 20, 25, 30, 45, 50, 60, 90].includes(settings.focusMinutes)
                ? null
                : h("option", { value: String(settings.focusMinutes) }, settings.focusMinutes + tx(locale)(" 分钟", " min")),
            ),
          ),
          h(
            "label",
            { className: "pfz-field" },
            h("span", { className: "pfz-field-label" }, tx(locale)("休息时长", "Break length")),
            h(
              "select",
              {
                className: "pfz-select",
                value: String(settings.breakMinutes),
                onChange: (event) => changeSetting("breakMinutes", clampInt(event.target.value, 1, 60)),
              },
              ...[3, 5, 10, 15, 20].map((value) => h("option", { key: value, value: String(value) }, value + tx(locale)(" 分钟", " min"))),
              [3, 5, 10, 15, 20].includes(settings.breakMinutes)
                ? null
                : h("option", { value: String(settings.breakMinutes) }, settings.breakMinutes + tx(locale)(" 分钟", " min")),
            ),
          ),
          h(
            "label",
            { className: "pfz-field" },
            h("span", { className: "pfz-field-label" }, tx(locale)("每日目标", "Daily goal")),
            h(
              "select",
              {
                className: "pfz-select",
                value: String(settings.dailyGoal),
                onChange: (event) => changeSetting("dailyGoal", clampInt(event.target.value, 1, 24)),
              },
              ...[4, 6, 8, 10, 12, 16].map((value) => h("option", { key: value, value: String(value) }, String(value) + tx(locale)(" 个番茄", " pomodoros"))),
            ),
          ),
          h(
            "p",
            { className: "pfz-muted" },
            tx(locale)(
              "修改会立即生效并保存；下一次开始专注时使用新的专注/休息时长。正在进行的计时不受影响。",
              "Changes apply immediately and persist; the next focus session uses the new lengths. A running timer is not affected.",
            ),
          ),
        ),
        h(
          "section",
          { className: "pfz-card" },
          h("h2", { className: "pfz-card-title" }, h(Icon, { name: "settings", size: 15 }), tx(locale)("当前状态与操作", "Current state & actions")),
          h(
            "div",
            { className: "pfz-settings-status" },
            h(PhaseBadge, { locale, phase: timer.phase, running: timer.running }),
            h("span", { className: "pfz-settings-clock" }, timer.ready ? formatClock(timer.remaining) : "--:--"),
            h(
              "span",
              { className: "pfz-muted" },
              tx(locale)("已完成 ", "Completed ") + timer.completedSessions + tx(locale)(" 个番茄 · 目标 ", " pomodoros · goal ") + settings.dailyGoal,
            ),
          ),
          h(
            "div",
            { className: "pfz-settings-actions" },
            h(TimerActionButton, { locale, timer }),
            h(
              "button",
              { type: "button", className: "pfz-btn pfz-btn-ghost", onClick: () => resetFocus(false), disabled: Boolean(timer.busy) },
              h(Icon, { name: "rotate-ccw", size: 14 }),
              tx(locale)("重置当前计时", "Reset timer"),
            ),
            h(
              "button",
              { type: "button", className: "pfz-btn pfz-btn-danger", onClick: clearStatistics, disabled: Boolean(timer.busy) },
              tx(locale)("清空番茄统计", "Clear statistics"),
            ),
          ),
          h("hr", { className: "pfz-hr" }),
          h(
            "div",
            { className: "pfz-settings-rows" },
            h(
              "div",
              { className: "pfz-settings-row" },
              h(
                "div",
                null,
                h("strong", null, tx(locale)("专注浮窗", "Focus overlay")),
                h("span", { className: "pfz-muted" }, tx(locale)("跨页面存活的拖拽式计时浮窗（shell.overlay）。", "Draggable, cross-page timer overlay (shell.overlay).")),
              ),
              h(
                "button",
                {
                  type: "button",
                  className: "pfz-btn pfz-btn-ghost pfz-btn-sm",
                  onClick: () => updateSettings({ overlayHidden: !settings.overlayHidden }),
                },
                settings.overlayHidden ? tx(locale)("显示浮窗", "Show overlay") : tx(locale)("隐藏浮窗", "Hide overlay"),
              ),
            ),
            h(
              "div",
              { className: "pfz-settings-row" },
              h(
                "div",
                null,
                h("strong", null, tx(locale)("任务读取权限", "Task read permission")),
                h(
                  "span",
                  { className: "pfz-muted" },
                  tx(locale)(
                    "右侧「专注任务」通过 GET /api/v1/tasks 读取任务，需要 host.tasks.read；首次调用会弹出宿主原生授权框，也可在能力包详情页随时撤销。",
                    "The Focus Tasks tab reads GET /api/v1/tasks and needs host.tasks.read. The host prompts on first use; revoke it any time on the capability pack detail page.",
                  ),
                ),
              ),
              h(
                "button",
                {
                  type: "button",
                  className: "pfz-btn pfz-btn-ghost pfz-btn-sm",
                  onClick: () => loadTasks(true, workspaceCode),
                  disabled: state.tasks.status === "loading",
                },
                workspaceTasks && workspaceTasks.status === "loaded"
                  ? tx(locale)("已读取 " + workspaceTasks.items.length + " 个任务", "Loaded " + workspaceTasks.items.length + " tasks")
                  : tx(locale)("读取任务", "Load tasks"),
              ),
            ),
            h(
              "div",
              { className: "pfz-settings-row" },
              h(
                "div",
                null,
                h("strong", null, tx(locale)("番茄钟助手", "Pomodoro Coach")),
                h(
                  "span",
                  { className: "pfz-muted" },
                  tx(locale)(
                    "本包自带内部 Agent（隔离模式）：默认只绑定本包工具与技能，不会污染 main-agent 的授权。",
                    "This pack ships its own internal agent (isolated): it only binds this pack's tools and skill, leaving main-agent untouched.",
                  ),
                ),
              ),
              h(
                "button",
                {
                  type: "button",
                  className: "pfz-btn pfz-btn-ghost pfz-btn-sm",
                  onClick: () => {
                    try {
                      if (ctx.chat && typeof ctx.chat.openAssistant === "function") {
                        ctx.chat.openAssistant({ prefill: tx(locale)("你好，请帮我开始一个番茄钟。", "Hi, please start a pomodoro for me."), autoSend: false });
                      }
                    } catch (error) {
                      /* ignore */
                    }
                  },
                },
                tx(locale)("和助手聊聊", "Talk to the coach"),
              ),
            ),
          ),
        ),
        h(
          "section",
          { className: "pfz-card pfz-settings-notes" },
          h(
            "div",
            { className: "pfz-card-head" },
            h("h2", { className: "pfz-card-title" }, h(Icon, { name: "notebook-pen", size: 15 }), tx(locale)("专注笔记", "Focus notes")),
            h(
              "button",
              { type: "button", className: "pfz-btn pfz-btn-ghost pfz-btn-sm", onClick: clearAllNotes, disabled: notes.length === 0 },
              tx(locale)("清空笔记", "Clear notes"),
            ),
          ),
          notes.length === 0
            ? h("p", { className: "pfz-muted" }, tx(locale)("还没有笔记。在任意对话消息的操作栏点击「记笔记」即可保存。", "No notes yet. Click \"Save Note\" on any chat message to save one."))
            : h(
                "ul",
                { className: "pfz-note-list" },
                ...notes.map((note) =>
                  h(
                    "li",
                    { key: note.id, className: "pfz-note-item" },
                    h("span", { className: "pfz-note-text" }, note.text),
                    h("span", { className: "pfz-note-time" }, formatEventTime(note.at, locale)),
                    h(
                      "button",
                      {
                        type: "button",
                        className: "pfz-iconbtn",
                        title: tx(locale)("删除这条笔记", "Delete this note"),
                        onClick: () => setNotes(notes.filter((item) => item.id !== note.id)),
                      },
                      h(Icon, { name: "x", size: 12 }),
                    ),
                  ),
                ),
              ),
        ),
      ),
    );
  }

  // --- 9. chat.composer.action -------------------------------------------

  function ComposerChip(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const timer = useTimerView();
    const ready = timer.ready;

    function injectContext() {
      try {
        if (ctx.chat && typeof ctx.chat.attachContext === "function") {
          ctx.chat.attachContext(buildAttachContext(locale));
        }
        if (ctx.chat && typeof ctx.chat.insertDraft === "function") {
          ctx.chat.insertDraft(buildDraftText(locale), "append");
        }
        toast(tx(locale)("已插入专注上下文草稿（不会自动发送）", "Focus context added to the composer (not sent automatically)"), "success");
      } catch (error) {
        toast(errorMessage(error), "error");
      }
    }

    function askCoach() {
      try {
        if (ctx.chat && typeof ctx.chat.openAssistant === "function") {
          ctx.chat.openAssistant({ prefill: buildDraftText(locale), autoSend: false });
          return;
        }
      } catch (error) {
        /* ignore */
      }
      toast(tx(locale)("请从主界面打开番茄钟助手", "Open the Pomodoro Coach from the main chat window"), "info");
    }

    return h(
      "div",
      { className: "pfz-composer", "data-pfz-slot": "composer-chip" },
      h(
        "button",
        {
          type: "button",
          className: "pfz-chip pfz-chip-context" + (timer.running ? " is-live" : ""),
          onClick: injectContext,
          title: tx(locale)("把当前番茄钟状态作为草稿与上下文注入输入区（不自动发送）", "Insert the current pomodoro state as a composer draft and context (does not send)"),
          "data-pfz-action": "inject-context",
        },
        h(Icon, { name: "timer", size: 14 }),
        h("span", null, tx(locale)("专注上下文", "Focus context")),
        h("span", { className: "pfz-chip-time" }, ready ? formatClock(timer.remaining) : "--:--"),
      ),
      h(
        "button",
        {
          type: "button",
          className: "pfz-chip pfz-chip-ghost",
          onClick: askCoach,
          title: tx(locale)("让番茄钟助手接着当前专注状态帮你", "Ask Pomodoro Coach with this focus state prefilled"),
        },
        h(Icon, { name: "sparkles", size: 13 }),
        tx(locale)("问助手", "Ask coach"),
      ),
    );
  }

  // --- 10. chat.tool-card -------------------------------------------------

  function ToolCard(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const toolResult = props.toolResult || {};
    const raw = toolResult.result;
    const parsed = useMemo(() => parseState(raw), [raw]);
    const base = toolBaseName(toolResult.callName || toolResult.toolName || "");
    const toolLabel = base.replace(/^pomodoro_/, "") || "pomodoro";
    const args = toolResult.args && typeof toolResult.args === "object" ? toolResult.args : {};

    if (!parsed) {
      const text = typeof raw === "string" ? raw : JSON.stringify(raw);
      return h(
        "div",
        { className: "pfz-toolcard pfz-toolcard-raw", "data-pfz-slot": "tool-card" },
        h("div", { className: "pfz-toolcard-head" }, h(Icon, { name: "timer", size: 15 }), h("span", { className: "pfz-toolcard-title" }, tx(locale)("番茄钟结果", "Pomodoro Result")), h("code", { className: "pfz-toolcard-tool" }, toolLabel)),
        h("pre", { className: "pfz-toolcard-pre" }, text || tx(locale)("（空结果）", "(empty result)")),
      );
    }

    const phase = parsed.phase === "break" ? "break" : "focus";
    const remaining = Math.max(0, Math.round(Number(parsed.remainingSeconds) || 0));
    const duration = Math.max(1, Math.round(Number(parsed.durationSeconds) || 0));
    const progress = Math.min(1, Math.max(0, (duration - remaining) / duration));
    const completed = Math.max(0, Math.round(Number(parsed.completedSessions) || 0));

    return h(
      "div",
      { className: "pfz-toolcard", "data-pfz-slot": "tool-card", "data-pfz-tool": toolLabel },
      h(
        "div",
        { className: "pfz-toolcard-head" },
        h("span", { className: "pfz-toolcard-icon" }, h(Icon, { name: phase === "break" ? "coffee" : "timer", size: 18 })),
        h(
          "div",
          { className: "pfz-toolcard-headtext" },
          h("div", { className: "pfz-toolcard-title" }, tx(locale)("番茄钟结果", "Pomodoro Result")),
          h("div", { className: "pfz-toolcard-tool" }, "pomodoro_" + toolLabel + (Object.keys(args).length ? " · " + JSON.stringify(args) : "")),
        ),
        h(PhaseBadge, { locale, phase, running: Boolean(parsed.running) }),
      ),
      h(
        "div",
        { className: "pfz-toolcard-body" },
        h(
          "div",
          { className: "pfz-toolcard-clockwrap" },
          h("div", { className: "pfz-toolcard-clock" }, formatClock(remaining)),
          h(
            "div",
            { className: "pfz-toolcard-clock-sub" },
            (phase === "break" ? tx(locale)("休息", "Break") : tx(locale)("专注", "Focus")) + " · " + formatMinutes(duration) + tx(locale)(" 分钟", " min") + (parsed.running ? "" : tx(locale)(" · 已暂停/空闲", " · paused/idle")),
          ),
        ),
        h(ProgressBar, { value: progress, tone: phase === "break" ? "accent" : "primary" }),
        h(
          "div",
          { className: "pfz-toolcard-stats" },
          h("span", null, h(Icon, { name: "check-circle", size: 13 }), tx(locale)(" 已完成 ", " completed ") + completed + tx(locale)(" 个番茄", " pomodoros")),
          h("span", null, h(Icon, { name: "flag", size: 13 }), tx(locale)(" 开始于 ", " started at ") + formatStartedAt(parsed.startedAt, locale)),
        ),
        h(
          "div",
          { className: "pfz-toolcard-actions" },
          h(
            "button",
            {
              type: "button",
              className: "pfz-btn pfz-btn-primary pfz-btn-sm",
              onClick: () => navigate("/capability-pages/" + PACK_ID + "/dashboard"),
            },
            h(Icon, { name: "timer", size: 13 }),
            tx(locale)("打开番茄专注", "Open Pomodoro Focus"),
          ),
          h(
            "button",
            {
              type: "button",
              className: "pfz-btn pfz-btn-ghost pfz-btn-sm",
              onClick: () => navigate("/capability-pages/" + PACK_ID + "/details"),
            },
            h(Icon, { name: "file-text", size: 13 }),
            tx(locale)("查看详情", "Details"),
          ),
        ),
      ),
    );
  }

  // --- 11. chat.message.action -------------------------------------------

  /** Prefer the canonical `messageId`; older host payloads used messageCode/id. */
  function noteMessageId(message) {
    const value = message && typeof message === "object" ? message : {};
    return String(value.messageId || value.messageCode || value.id || "");
  }

  function noteMessageText(message) {
    return message && typeof message === "object" && typeof message.content === "string"
      ? message.content.trim()
      : "";
  }

  function saveMessageNote(message, locale) {
    const state = store.get();
    const messageId = noteMessageId(message);
    const text = noteMessageText(message);
    if (!text) {
      toast(tx(locale)("这条消息没有可保存的文本", "This message has no text to save"), "warning");
      return false;
    }
    if (messageId && state.notes.some((note) => note.messageId === messageId)) {
      toast(tx(locale)("这条消息已经记过笔记了", "This message is already in your focus notes"), "info");
      return false;
    }
    const now = new Date();
    let noteId = String(now.getTime());
    while (state.notes.some((note) => note.id === noteId)) noteId = noteId + "-" + Math.random().toString(36).slice(2, 6);
    const clipped = text.length > 600 ? text.slice(0, 600) + "…" : text;
    const next = [
      { id: noteId, at: now.toISOString(), text: clipped, messageId, role: typeof message.role === "string" ? message.role : "" },
      ...state.notes,
    ];
    setNotes(next);
    pushEvent({ topic: "note.saved", ok: true, data: { messageId, preview: clipped.slice(0, 40) } });
    toast(tx(locale)("已记入专注笔记（在专注设置页查看）", "Saved to focus notes (see Focus Settings)"), "success");
    return true;
  }

  function NoteAction(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const message = props.message && typeof props.message === "object" ? props.message : {};
    const state = useStore(store);
    const messageId = noteMessageId(message);
    const text = noteMessageText(message);
    const saved = Boolean(messageId) && state.notes.some((note) => note.messageId === messageId);
    const disabled = !text;

    return h(
      "button",
      {
        type: "button",
        className: "pfz-note-action" + (saved ? " is-saved" : ""),
        onClick: () => saveMessageNote(message, locale),
        disabled,
        title: saved
          ? tx(locale)("已记入专注笔记", "Already saved to focus notes")
          : tx(locale)("把这条消息记入专注笔记（保存在本机）", "Save this message to focus notes (stored locally)"),
        "data-pfz-slot": "note-action",
        "data-pfz-saved": saved ? "true" : "false",
      },
      h(Icon, { name: saved ? "check" : "notebook-pen", size: 14 }),
      h("span", null, saved ? tx(locale)("已记笔记", "Note saved") : tx(locale)("记笔记", "Save note")),
    );
  }

  /**
   * `chat.message.action` with `placement: "addon"`: a collapsed inline drawer
   * rendered below assistant replies. Reuses the same local note store as the
   * actions-row button.
   */
  function NoteAddon(props) {
    const locale = props.locale || ctx.locale || "zh-CN";
    const message = props.message && typeof props.message === "object" ? props.message : {};
    const state = useStore(store);
    const messageId = noteMessageId(message);
    const text = noteMessageText(message);
    const saved = Boolean(messageId) && state.notes.some((note) => note.messageId === messageId);
    if (!text) return null;
    const clipped = text.length > 240 ? text.slice(0, 240) + "…" : text;
    return h(
      "details",
      { className: "pfz-note-addon" + (saved ? " is-saved" : ""), "data-pfz-slot": "note-addon" },
      h(
        "summary",
        { className: "pfz-note-addon-summary" },
        h(Icon, { name: saved ? "check" : "notebook-pen", size: 13 }),
        h(
          "span",
          null,
          saved
            ? tx(locale)("已记入专注笔记", "Saved to focus notes")
            : tx(locale)("收进专注笔记…", "Keep in focus notes…"),
        ),
      ),
      h(
        "div",
        { className: "pfz-note-addon-body" },
        h("p", { className: "pfz-note-addon-text" }, clipped),
        h(
          "button",
          {
            type: "button",
            className: "pfz-btn pfz-btn-ghost pfz-btn-sm",
            onClick: () => saveMessageNote(message, locale),
            disabled: saved,
          },
          saved ? tx(locale)("已保存", "Saved") : tx(locale)("保存这条回复", "Save this reply"),
        ),
      ),
    );
  }

  // --- Register the native surfaces (13 surfaces / 11 slots) -------------

  const components = {
    dashboard: Dashboard,
    "topbar-pill": TopbarPill,
    "float-timer": OverlayTimer,
    "focus-widget": SidebarWidget,
    "task-focus": TaskFocusPanel,
    "event-log": EventLog,
    "home-card": HomeCard,
    settings: SettingsPage,
    "composer-chip": ComposerChip,
    "tool-card": ToolCard,
    "note-action": NoteAction,
    "note-addon": NoteAddon,
  };

  for (const surfaceId of Object.keys(components)) {
    ctx.slots.register(surfaceId, components[surfaceId]);
  }

  // --- Shared clock + teardown -------------------------------------------

  // Only tick while a pomodoro is actually running. Idle/paused timers do not
  // touch clockStore at all, so no component re-renders every 500ms.
  const clockTimer = window.setInterval(() => {
    const current = store.get();
    if (current.ready && current.running) clockStore.set({ clock: Date.now() });
  }, 500);

  let disposed = false;
  function dispose() {
    if (disposed) return;
    disposed = true;
    window.clearInterval(clockTimer);
    if (syncTimer) window.clearTimeout(syncTimer);
    try {
      if (typeof unsubscribeEvents === "function") unsubscribeEvents();
    } catch (error) {
      /* ignore */
    }
  }
  try {
    if (ctx && typeof ctx.onDispose === "function") ctx.onDispose(dispose);
  } catch (error) {
    /* the loader still disposes registered slots */
  }

  // Pull the initial snapshot from the WASM backend. Every mounted widget
  // also asks when it is not ready yet; `statusPromise` deduplicates them.
  syncStatus();

  // `apply` may return a cleanup function; `ctx.onDispose(dispose)` is also
  // registered above (dispose is idempotent).
  return dispose;
}

export default apply;
