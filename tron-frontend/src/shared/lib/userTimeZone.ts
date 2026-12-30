import { create } from "zustand";
export const DEFAULT_TIME_ZONE = "Asia/Shanghai";

const FALLBACK_TIME_ZONES = [
  "Asia/Shanghai",
  "UTC",
  "Asia/Tokyo",
  "Asia/Singapore",
  "Europe/London",
  "Europe/Paris",
  "America/New_York",
  "America/Los_Angeles",
];

export function isValidTimeZone(value: string) {
  try {
    new Intl.DateTimeFormat("en", { timeZone: value });
    return Boolean(value);
  } catch {
    return false;
  }
}

export function getSupportedTimeZones(extraZones: string[] = []): string[] {
  const supported = Intl as typeof Intl & {
    supportedValuesOf?: (key: "timeZone") => string[];
  };
  const validExtras = extraZones
    .map((zone) => zone.trim())
    .filter((zone) => zone.length > 0);
  return [
    ...new Set([
      "Asia/Shanghai",
      "UTC",
      ...validExtras,
      ...(supported.supportedValuesOf?.("timeZone") ?? FALLBACK_TIME_ZONES),
    ]),
  ];
}

function zonedDateTimeParts(timestampMs: number, timeZone: string) {
  const safeZone = isValidTimeZone(timeZone) ? timeZone : DEFAULT_TIME_ZONE;
  const parts = new Intl.DateTimeFormat("en-US", {
    timeZone: safeZone,
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
    second: "2-digit",
    hourCycle: "h23",
  }).formatToParts(new Date(timestampMs));
  const part = (type: string) => parts.find((p) => p.type === type)?.value ?? "00";
  return {
    year: part("year"),
    month: part("month"),
    day: part("day"),
    hour: part("hour") === "24" ? "00" : part("hour"),
    minute: part("minute"),
    second: part("second"),
  };
}

export function dateInTimeZone(timeZone: string, now = new Date()): string {
  const { year, month, day } = zonedDateTimeParts(now.getTime(), timeZone);
  return `${year}-${month}-${day}`;
}

export function formatDateTimeLocalInTimeZone(
  timestampMs: number | null,
  timeZone: string,
): string {
  if (timestampMs === null || !Number.isFinite(timestampMs)) return "";
  const { year, month, day, hour, minute } = zonedDateTimeParts(timestampMs, timeZone);
  return `${year}-${month}-${day}T${hour}:${minute}`;
}

export function parseDateTimeLocalInTimeZone(
  localValue: string,
  timeZone: string,
): number | null {
  const trimmed = localValue.trim();
  if (!trimmed) return null;
  const match = trimmed.match(/^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2}))?$/);
  if (!match) return null;
  const [, yearStr, monthStr, dayStr, hourStr, minuteStr, secondStr = "0"] = match;
  const year = Number(yearStr);
  const month = Number(monthStr);
  const day = Number(dayStr);
  const hour = Number(hourStr);
  const minute = Number(minuteStr);
  const second = Number(secondStr);
  if (
    month < 1 || month > 12
    || day < 1 || day > 31
    || hour > 23 || minute > 59 || second > 59
  ) {
    return null;
  }
  const targetUtc = Date.UTC(year, month - 1, day, hour, minute, second);
  if (!Number.isFinite(targetUtc)) return null;
  const probe = new Date(targetUtc);
  if (
    probe.getUTCFullYear() !== year
    || probe.getUTCMonth() !== month - 1
    || probe.getUTCDate() !== day
    || probe.getUTCHours() !== hour
    || probe.getUTCMinutes() !== minute
    || probe.getUTCSeconds() !== second
  ) {
    return null;
  }
  const safeZone = isValidTimeZone(timeZone) ? timeZone : DEFAULT_TIME_ZONE;
  let guess = targetUtc;
  for (let i = 0; i < 3; i += 1) {
    const p = zonedDateTimeParts(guess, safeZone);
    const actualUtc = Date.UTC(
      Number(p.year),
      Number(p.month) - 1,
      Number(p.day),
      Number(p.hour),
      Number(p.minute),
      Number(p.second),
    );
    const diff = targetUtc - actualUtc;
    if (diff === 0) break;
    guess += diff;
  }
  return guess;
}

export const useTimeZoneStore = create<{
  timeZone: string;
  setTimeZone: (zone: string) => void;
}>((set) => ({
  timeZone: DEFAULT_TIME_ZONE,
  setTimeZone: (zone) =>
    set({ timeZone: isValidTimeZone(zone) ? zone : DEFAULT_TIME_ZONE }),
}));
export function getUserTimeZone() {
  return useTimeZoneStore.getState().timeZone;
}
