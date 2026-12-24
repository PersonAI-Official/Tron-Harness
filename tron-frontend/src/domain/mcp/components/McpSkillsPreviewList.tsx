import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import type { McpDiscoveredSkillPreview } from "@/domain/mcp/model";

/**
 * Read-only preview of the Skills advertised by a connected MCP server. It is
 * informational only: the run-level switch is `skillsEnabled` on the server.
 */
export function McpSkillsPreviewList({
  skills,
}: {
  skills: McpDiscoveredSkillPreview[];
}) {
  const { t } = useTranslation(["pages"]);

  return (
    <div className="space-y-3" data-theme-part="mcp-skills-preview">
      <div className="flex flex-wrap items-start justify-between gap-2">
        <div>
          <h2 className="text-lg font-semibold">
            {t("pages:mcp.skillsPreview.title", "Skills preview")}
          </h2>
          <p className="mt-1 text-sm text-[var(--color-on-surface-variant)]">
            {t(
              "pages:mcp.skillsPreview.description",
              "Read-only catalog from the last health check. Skills are loaded into a run automatically when enabled above."
            )}
          </p>
        </div>
        <Badge variant="outline">
          {t("pages:mcp.skillsPreview.readOnly", "Read only")}
        </Badge>
      </div>

      {skills.length === 0 ? (
        <p role="status" className="text-sm text-[var(--color-on-surface-variant)]">
          {t(
            "pages:mcp.skillsPreview.empty",
            "No skills discovered yet. Run a health check to refresh the preview."
          )}
        </p>
      ) : (
        <ul className="divide-y divide-[var(--color-outline-variant)] rounded-lg border border-[var(--color-outline-variant)]">
          {skills.map((skill, index) => (
            <li key={`${skill.namespace ?? skill.name}-${index}`} className="min-w-0 px-3 py-3">
              <div className="flex flex-wrap items-center gap-2">
                <span className="break-words text-sm font-medium text-[var(--color-on-surface)]">
                  {skill.name}
                </span>
                {skill.namespace ? (
                  <code className="break-all font-mono text-xs text-[var(--color-on-surface-variant)]">
                    {skill.namespace}
                  </code>
                ) : null}
              </div>
              {skill.description ? (
                <p className="mt-1 break-words text-sm leading-6 text-[var(--color-on-surface-variant)]">
                  {skill.description}
                </p>
              ) : null}
              {skill.uri ? (
                <p className="mt-1 break-all font-mono text-xs text-[var(--color-on-surface-variant)]">
                  {skill.uri}
                </p>
              ) : null}
              {skill.sha256 ? (
                <p className="mt-1 break-all font-mono text-[11px] leading-5 text-[var(--color-on-surface-variant)]">
                  SHA-256: {skill.sha256}
                </p>
              ) : null}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
