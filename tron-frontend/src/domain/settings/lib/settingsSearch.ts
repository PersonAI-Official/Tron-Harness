import type { i18n as I18nInstance, TFunction } from "i18next";
import type { LucideIcon } from "lucide-react";

import {
  settingsNavKeywords,
  settingsSearchEntries,
  type SettingSearchEntry,
} from "@/domain/settings/constants/settingsSearchIndex";

export interface SettingsSearchNavItem {
  href: string;
  icon?: LucideIcon;
  label: string;
  translationKey: string;
  /** Extra search terms contributed by dynamic settings pages (pack name/id). */
  keywords?: readonly string[];
}

export interface SettingsSearchNavGroup {
  groupKey: string;
  items: readonly SettingsSearchNavItem[];
  label: string;
  translationKey: string;
}

export interface SettingsSearchResult {
  key: string;
  kind: "page" | "setting";
  href: string;
  settingId?: string;
  title: string;
  subtitle: string;
  description?: string;
  icon?: LucideIcon;
  score: number;
}

function normalize(value: string): string {
  return value.trim().toLowerCase();
}

function tokenize(query: string): string[] {
  return normalize(query).split(/\s+/).filter(Boolean);
}

/**
 * Capability-provided settings pages (`settings.page` surfaces) are dynamic:
 * they are not part of the static keyword index, so give them generic
 * extension/capability synonyms in addition to their localized surface title.
 */
function capabilitySettingsPageKeywords(href: string): readonly string[] {
  if (!href.startsWith("/settings/capability-pages/")) return [];
  return ["extensions", "extension", "capability", "capability pack", "capability settings", "扩展", "能力包", "能力包设置"];
}

function scoreMatch(
  tokens: readonly string[],
  primaryTexts: readonly string[],
  secondaryTexts: readonly string[],
  keywordTexts: readonly string[],
): number {
  const primaries = primaryTexts.map(normalize).filter(Boolean);
  const secondaries = secondaryTexts.map(normalize).filter(Boolean);
  const keywords = keywordTexts.map(normalize).filter(Boolean);
  const allTexts = [...primaries, ...keywords, ...secondaries];

  let totalScore = 0;
  for (const token of tokens) {
    let tokenScore = 0;

    for (const text of primaries) {
      if (text === token) {
        tokenScore = Math.max(tokenScore, 120);
      } else if (text.startsWith(token)) {
        tokenScore = Math.max(tokenScore, 95);
      } else if (text.includes(token)) {
        tokenScore = Math.max(tokenScore, 75);
      }
    }

    if (tokenScore < 75) {
      for (const text of keywords) {
        if (text === token) {
          tokenScore = Math.max(tokenScore, 70);
        } else if (text.startsWith(token)) {
          tokenScore = Math.max(tokenScore, 60);
        } else if (text.includes(token)) {
          tokenScore = Math.max(tokenScore, 48);
        }
      }
    }

    if (tokenScore < 48) {
      for (const text of secondaries) {
        if (text.includes(token)) {
          tokenScore = Math.max(tokenScore, 30);
        }
      }
    }

    if (tokenScore === 0) {
      // Fallback: check concatenated text in case a token spans across fields
      const combined = allTexts.join(" ");
      if (!combined.includes(token)) {
        return 0;
      }
      tokenScore = 15;
    }

    totalScore += tokenScore;
  }

  return totalScore;
}

function safeTranslate(translate: TFunction, key: string | undefined): string {
  if (!key) return "";
  const resolved = translate(key, { defaultValue: "" });
  return typeof resolved === "string" ? resolved : "";
}

export function searchSettings(
  query: string,
  groups: readonly SettingsSearchNavGroup[],
  t: TFunction,
  i18n: I18nInstance,
  entries: readonly SettingSearchEntry[] = settingsSearchEntries,
): {
  pages: SettingsSearchResult[];
  settings: SettingsSearchResult[];
} {
  const tokens = tokenize(query);
  if (tokens.length === 0) {
    return { pages: [], settings: [] };
  }

  const enT = i18n.getFixedT("en-US");
  const visibleHrefMap = new Map<string, { item: SettingsSearchNavItem; group: SettingsSearchNavGroup }>();

  const pages: SettingsSearchResult[] = [];
  for (const group of groups) {
    const groupTitle = safeTranslate(t, group.translationKey) || group.label;
    const groupTitleEn = safeTranslate(enT, group.translationKey) || group.label;

    for (const item of group.items) {
      visibleHrefMap.set(item.href, { item, group });

      const title = safeTranslate(t, item.translationKey) || item.label;
      const titleEn = safeTranslate(enT, item.translationKey) || item.label;
      const keywords = [
        ...(settingsNavKeywords[item.href] ?? capabilitySettingsPageKeywords(item.href)),
        ...(item.keywords ?? []),
      ];

      const score = scoreMatch(
        tokens,
        [title, titleEn, item.label],
        [groupTitle, groupTitleEn, group.label, item.href],
        keywords,
      );

      if (score > 0) {
        pages.push({
          key: `page:${item.href}`,
          kind: "page",
          href: item.href,
          title,
          subtitle: groupTitle,
          icon: item.icon,
          score,
        });
      }
    }
  }

  const settings: SettingsSearchResult[] = [];
  for (const entry of entries) {
    const navMatch = visibleHrefMap.get(entry.href);
    if (!navMatch) continue;

    const title = safeTranslate(t, entry.titleKey);
    if (!title) continue;

    const titleEn = safeTranslate(enT, entry.titleKey);
    const description = safeTranslate(t, entry.descriptionKey);
    const descriptionEn = safeTranslate(enT, entry.descriptionKey);
    const pageTitle = safeTranslate(t, entry.pageTitleKey) || navMatch.item.label;
    const pageTitleEn = safeTranslate(enT, entry.pageTitleKey) || navMatch.item.label;

    const score = scoreMatch(
      tokens,
      [title, titleEn],
      [description, descriptionEn, pageTitle, pageTitleEn],
      entry.keywords ?? [],
    );

    if (score > 0) {
      settings.push({
        key: `setting:${entry.id}`,
        kind: "setting",
        href: entry.href,
        settingId: entry.id,
        title,
        subtitle: pageTitle,
        description: description || undefined,
        icon: navMatch.item.icon,
        score,
      });
    }
  }

  pages.sort((a, b) => b.score - a.score || a.title.localeCompare(b.title));
  settings.sort((a, b) => b.score - a.score || a.title.localeCompare(b.title));

  return { pages, settings };
}
