import { useEffect, useState } from "react";
import { ArrowLeft, RefreshCw } from "lucide-react";
import { Link, useParams } from "react-router";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button, buttonVariants } from "@/components/ui/button";
import { MarkdownContent } from "@/components/markdown-content";
import { PageHeader, SurfaceCard } from "@/shared";
import { DisabledResourceReason } from "@/domain/agent/components/InternalAgentSkillField";
import { CAPABILITY_RESOURCES_CHANGED, fetchRegistrySkill } from "../api";
import { SkillFilesPopover } from "../components/SkillFilesPopover";
import type { RegistrySkillDetail } from "../model";

function splitSkillFrontmatter(markdown: string): { frontmatter: string | null; body: string } {
  const match = markdown.match(/^\s*---\r?\n([\s\S]*?)\r?\n---(?:\r?\n|$)/);
  if (!match) {
    return { frontmatter: null, body: markdown };
  }
  return {
    frontmatter: match[1].trim(),
    body: markdown.slice(match[0].length),
  };
}

export function SkillDetailPage() {
  const { skillName } = useParams<{ skillName: string }>();
  const { t } = useTranslation("pages");
  const [detail, setDetail] = useState<RegistrySkillDetail | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const [revision, setRevision] = useState(0);
  const reload = () => setRevision((value) => value + 1);

  useEffect(() => {
    let active = true;
    setLoading(true);
    setError("");
    setDetail(null);
    if (!skillName) {
      setLoading(false);
      return;
    }
    void fetchRegistrySkill(skillName).then((record) => {
      if (active) setDetail(record);
    }).catch((reason: unknown) => {
      if (active) setError(reason instanceof Error ? reason.message : String(reason));
    }).finally(() => {
      if (active) setLoading(false);
    });
    return () => { active = false; };
  }, [skillName, revision]);

  useEffect(() => {
    window.addEventListener(CAPABILITY_RESOURCES_CHANGED, reload);
    return () => window.removeEventListener(CAPABILITY_RESOURCES_CHANGED, reload);
  }, []);

  const { frontmatter, body } = detail ? splitSkillFrontmatter(detail.skillMarkdown) : { frontmatter: null, body: "" };

  return <div className="min-w-0 space-y-5">
    <PageHeader title={t("installedSkills.detail.title")} breadcrumbs={[
      { label: t("installedSkills.title"), href: "/settings/skills" },
      { label: skillName ?? t("installedSkills.detail.title") },
    ]} actions={<div className="flex gap-2">
      <Link className={buttonVariants({ variant: "outline", size: "sm" })} to="/settings/skills"><ArrowLeft size={15} />{t("installedSkills.detail.backToSkills")}</Link>
      <Button variant="outline" size="sm" disabled={loading} onClick={reload}><RefreshCw size={15} className={loading ? "animate-spin" : ""} />{t("installedSkills.actions.refresh")}</Button>
    </div>} />
    {loading ? <p role="status">{t("agentSkills.loading")}</p> : error ? <SurfaceCard role="alert">
      <p className="text-sm text-[var(--color-error)]">{error}</p>
      <Button className="mt-3" variant="outline" onClick={reload}>{t("agentSkills.retry")}</Button>
    </SurfaceCard> : detail ? <>
      <SurfaceCard className="space-y-4">
        <div className="flex flex-wrap items-start justify-between gap-3">
          <div className="min-w-0"><h1 className="break-words text-xl font-semibold">{detail.skillName}</h1><p className="mt-2 break-all text-sm text-[var(--color-on-surface-variant)]">{detail.providerPackId && detail.sourceRef === detail.providerPackId ? detail.providerPackName?.trim() || detail.providerPackId : detail.sourceRef}</p></div>
          <div className="flex items-center gap-2"><Badge variant={detail.available ? "success" : "warning"}>{t(`agentSkills.${detail.available ? "available" : "unavailable"}`)}</Badge><DisabledResourceReason reason={detail.disabledReason} /></div>
        </div>
        <div className="flex flex-wrap items-center gap-3 text-sm">
          <span>{t("agentSkills.assignedAgents")}: {detail.assignedAgentCount}</span>
          {detail.files.length > 0 ? <SkillFilesPopover files={detail.files} /> : null}
        </div>
      </SurfaceCard>
      <SurfaceCard className="min-w-0">
        {frontmatter ? (
          <div className="mb-4 overflow-hidden rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)]">
            <div className="border-b border-[var(--color-outline-variant)] px-3 py-1.5 text-xs font-medium text-[var(--color-on-surface-variant)]">
              YAML
            </div>
            <pre className="overflow-x-auto whitespace-pre-wrap break-words p-3 font-mono text-xs leading-5 text-[var(--color-on-surface)]">
              <code>{frontmatter}</code>
            </pre>
          </div>
        ) : null}
        <MarkdownContent content={body} ariaLabel={`${detail.skillName} · SKILL.md`} />
      </SurfaceCard>
    </> : <p>{t("agentSkills.empty")}</p>}
  </div>;
}
