import * as React from "react";
import * as ReactDOM from "react-dom";
import { Fragment, jsx, jsxs } from "react/jsx-runtime";
import { DynamicIcon } from "lucide-react/dynamic";

import { FloatingPanelFrame } from "./FloatingPanelFrame";

/**
 * The single shared runtime handed to native capability plugins. Plugin
 * bundles externalise React and read it from `window.__TRON_UI_RUNTIME__`, so
 * the host application and plugins always use the exact same React instance.
 */
export interface TronUiRuntime {
  React: typeof React;
  ReactDOM: typeof ReactDOM;
  jsxRuntime: {
    jsx: typeof jsx;
    jsxs: typeof jsxs;
    Fragment: typeof Fragment;
  };
  DynamicIcon: typeof DynamicIcon;
  /** Kernel supplied draggable floating panel shell (for `shell.overlay`). */
  FloatingPanelFrame: typeof FloatingPanelFrame;
  version: 1;
}

declare global {
  interface Window {
    __TRON_UI_RUNTIME__?: TronUiRuntime;
  }
}

function createRuntime(): TronUiRuntime {
  return Object.freeze({
    React,
    ReactDOM,
    jsxRuntime: Object.freeze({ jsx, jsxs, Fragment }),
    DynamicIcon,
    FloatingPanelFrame,
    version: 1 as const,
  });
}

const tronUiRuntime = createRuntime();

/**
 * Install the read-only host runtime on `window`. Safe to call repeatedly and
 * safe during Vite HMR: the newest module evaluation owns the global.
 */
export function installTronUiRuntime(): TronUiRuntime {
  if (typeof window === "undefined") return tronUiRuntime;
  if (window.__TRON_UI_RUNTIME__ === tronUiRuntime) return tronUiRuntime;
  try {
    Object.defineProperty(window, "__TRON_UI_RUNTIME__", {
      value: tronUiRuntime,
      configurable: true,
      enumerable: true,
      writable: false,
    });
  } catch {
    // A non-configurable global from an older build: keep using it.
    if (window.__TRON_UI_RUNTIME__) return window.__TRON_UI_RUNTIME__;
    try {
      (window as Window & { __TRON_UI_RUNTIME__?: TronUiRuntime }).__TRON_UI_RUNTIME__ = tronUiRuntime;
    } catch {
      // Ignore: plugins still receive the runtime through module imports.
    }
  }
  return window.__TRON_UI_RUNTIME__ ?? tronUiRuntime;
}

/** Returns the host runtime, installing it if needed. */
export function getTronUiRuntime(): TronUiRuntime {
  return typeof window !== "undefined" && window.__TRON_UI_RUNTIME__
    ? window.__TRON_UI_RUNTIME__
    : installTronUiRuntime();
}

// Importing the kernel always publishes the runtime before `apply(ctx)` runs.
installTronUiRuntime();

export { tronUiRuntime };
