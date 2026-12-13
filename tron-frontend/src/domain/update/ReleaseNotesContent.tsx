import { useTranslation } from "react-i18next";
import { MarkdownContent } from "@/components/markdown-content/MarkdownContent";

export default function ReleaseNotesContent({ showHistory }: { showHistory: boolean }) {
  const { t, i18n } = useTranslation("pages");
  const locale = (i18n.resolvedLanguage ?? i18n.language).startsWith("zh") ? "zh-CN" : "en-US";
  const entries = __TRON_RELEASE_NOTES__[locale].filter((entry) => showHistory || entry.version === __TRON_APP_VERSION__);
  return (
    <div className="divide-y divide-[var(--color-outline-variant)]">
      {entries.map((entry) => (
        <section key={entry.version} className="py-4 first:pt-0 last:pb-0">
          {showHistory ? (
            <h3 className="mb-3 text-base font-semibold">
              {t("update.releaseNotes.title", { version: entry.version })}
            </h3>
          ) : null}
          <MarkdownContent content={entry.content} />
        </section>
      ))}
    </div>
  );
}
