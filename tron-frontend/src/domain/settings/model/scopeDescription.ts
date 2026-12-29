import type { TFunction } from "i18next";

// Scope identifiers are stable and locale-independent. Provider packs may
// declare scope names and descriptions in a single language, so the host keeps
// its own translations for known catalogs and falls back to provider text for
// anything it does not recognize.
const SCOPE_CATALOG_KEYS: Record<string, string> = {
  "openid": "openid",
  "https://www.googleapis.com/auth/userinfo.email": "userinfoEmail",
  "https://www.googleapis.com/auth/userinfo.profile": "userinfoProfile",
  "https://www.googleapis.com/auth/gmail.readonly": "gmailReadonly",
  "https://www.googleapis.com/auth/gmail.compose": "gmailCompose",
  "https://www.googleapis.com/auth/gmail.send": "gmailSend",
  "https://www.googleapis.com/auth/gmail.modify": "gmailModify",
  "https://www.googleapis.com/auth/gmail.labels": "gmailLabels",
  "https://www.googleapis.com/auth/calendar.readonly": "calendarReadonly",
  "https://www.googleapis.com/auth/calendar.calendarlist.readonly": "calendarListReadonly",
  "https://www.googleapis.com/auth/calendar.events.readonly": "calendarEventsReadonly",
  "https://www.googleapis.com/auth/calendar.events.freebusy": "calendarFreeBusy",
  "https://www.googleapis.com/auth/calendar.events": "calendarEvents",
  "https://www.googleapis.com/auth/drive.readonly": "driveReadonly",
  "https://www.googleapis.com/auth/drive.file": "driveFile",
  "https://www.googleapis.com/auth/drive": "drive",
  "https://www.googleapis.com/auth/documents": "docs",
  "https://www.googleapis.com/auth/documents.readonly": "docsReadonly",
  "https://www.googleapis.com/auth/spreadsheets": "sheets",
  "https://www.googleapis.com/auth/spreadsheets.readonly": "sheetsReadonly",
  "https://www.googleapis.com/auth/presentations": "slides",
  "https://www.googleapis.com/auth/presentations.readonly": "slidesReadonly",
  "https://www.googleapis.com/auth/chat.spaces.readonly": "chatSpacesReadonly",
  "https://www.googleapis.com/auth/chat.memberships.readonly": "chatMembershipsReadonly",
  "https://www.googleapis.com/auth/chat.messages.readonly": "chatMessagesReadonly",
  "https://www.googleapis.com/auth/chat.messages.create": "chatMessagesCreate",
  "https://www.googleapis.com/auth/chat.users.readstate": "chatReadState",
  "https://www.googleapis.com/auth/chat.memberships": "chatMemberships",
  "https://www.googleapis.com/auth/chat.messages.reactions.create": "chatReactionsCreate",
  "https://www.googleapis.com/auth/chat.spaces.create": "chatSpacesCreate",
  "https://www.googleapis.com/auth/chat.users.spacesettings": "chatSpaceSettings",
  "https://www.googleapis.com/auth/tasks.readonly": "tasksReadonly",
  "https://www.googleapis.com/auth/tasks": "tasks",
};

export interface ScopeText {
  id: string;
  name?: string;
  description?: string;
}

export function scopeDisplayName(t: TFunction<"pages">, scope: ScopeText): string {
  const fallback = scope.name || scope.id;
  const catalogKey = SCOPE_CATALOG_KEYS[scope.id];
  if (!catalogKey) return fallback;
  return t(`externalAccounts.scopeCatalog.${catalogKey}.name`, { defaultValue: fallback });
}

export function scopeDisplayDescription(t: TFunction<"pages">, scope: ScopeText): string {
  const fallback = scope.description ?? "";
  const catalogKey = SCOPE_CATALOG_KEYS[scope.id];
  if (!catalogKey) return fallback;
  return t(`externalAccounts.scopeCatalog.${catalogKey}.description`, { defaultValue: fallback });
}
