import { observability } from "./observability";
import { capability } from "./capability";
import { common } from "./common";
import { consoleMessages } from "./console";
import { pages } from "./pages";
import { shell } from "./shell";

export const zhCN = {
  observability,
  capability,
  common,
  console: consoleMessages,
  pages,
  shell,
} as const;
