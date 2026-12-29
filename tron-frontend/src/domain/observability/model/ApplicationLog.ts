export type LogLevel = "Trace" | "Debug" | "Info" | "Warn" | "Error";
export interface ApplicationLog {
  logId: string;
  timestamp: number;
  level: LogLevel;
  target: string;
  file?: string | null;
  line?: number | null;
  message: string;
  traceId: string | null;
  spanId: string | null;
  attributes: Record<string, string>;
}

/** Call site from tracing metadata; older log files fall back to the module target. */
export function applicationLogSource(
  log: Pick<ApplicationLog, "target" | "file" | "line">
): string {
  if (!log.file) return log.target;
  return log.line == null ? log.file : `${log.file}:${log.line}`;
}
export interface LogQuery {
  workspaceCode?: string;
  date: string;
  timeZone: string;
  keyword: string;
  level: LogLevel | "";
  traceId: string;
  spanId: string;
  current: number;
  size: number;
  beforeLogId?: string | null;
  afterLogId?: string | null;
}
export interface ApplicationLogPage {
  date: string;
  timeZone: string;
  current: number;
  size: number;
  total: number;
  records: ApplicationLog[];
}
