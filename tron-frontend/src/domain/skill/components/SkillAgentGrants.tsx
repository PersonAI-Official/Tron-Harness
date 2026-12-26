import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogHeader, DialogTitle, DialogDescription, DialogFooter } from "@/components/ui/dialog";
import { SearchField } from "@/components/search-field";
import { useToast } from "@/components/ui/toast";
import {
  fetchSkillAgents,
  notifyCapabilityResourcesChanged,
  setSkillAgents,
} from "@/domain/skill/api";
import type { RegistrySkillRecord } from "@/domain/skill/model";
import { listAssistants } from "@/domain/assistant/api/assistantApi";
import { fetchWorkspaceInternalAgents } from "@/domain/agent/api/agentManagementApi";
import { PLATFORM_INTERNAL_AGENT_SCOPE } from "@/domain/agent/model";

/** Built-in persona codes; selection is matched against live data, never by name. */
const MAIN_ASSISTANT_CODE = "main-assistant";
const MAIN_AGENT_CODE = "main-agent";

type GrantAgent = { agentCode: string; name: string };

export interface SkillAgentGrantsProps {
  /** Single-skill caller (existing contract). */
  skill?: RegistrySkillRecord;
  /** Batch caller: assign the same Agent selection to several skills. */
  skills?: RegistrySkillRecord[];
  onClose: () => void;
  onSaved: () => void;
}

function AgentGrantRow({
  agent,
  checked,
  disabled,
  onToggle,
}: {
  agent: GrantAgent;
  checked: boolean;
  disabled: boolean;
  onToggle: (checked: boolean) => void;
}) {
  return (
    <label className="flex items-center gap-3 rounded-xl border border-[var(--color-outline-variant)] p-3">
      <input
        type="checkbox"
        disabled={disabled}
        checked={checked}
        onChange={(event) => onToggle(event.currentTarget.checked)}
      />
      <span className="min-w-0 break-words">
        {agent.name}
        <span className="block break-all text-xs text-[var(--color-on-surface-variant)]">
          {agent.agentCode}
        </span>
      </span>
    </label>
  );
}

export function SkillAgentGrants({
  skill,
  skills,
  onClose,
  onSaved,
}: SkillAgentGrantsProps) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const client = useQueryClient();
  const [agents, setAgents] = useState<GrantAgent[]>([]);
  const [assistants, setAssistants] = useState<GrantAgent[]>([]);
  const [selected, setSelected] = useState<string[]>([]);
  const [search, setSearch] = useState("");
  const [busy, setBusy] = useState(false);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState("");
  const text = (k: string, options?: Record<string, unknown>) =>
    t(`agentSkills.${k}`, options);
  const generation = useRef(0);
  // A partial batch may have persisted some skills before a later one failed.
  // The dialog stays open so the error remains visible, then refreshes parent
  // views when the user closes it.
  const refreshAfterClose = useRef(false);
  const personaiHeadingId = useId();
  const agentsHeadingId = useId();

  const targets = useMemo(() => {
    const list = skills && skills.length > 0 ? skills : skill ? [skill] : [];
    const seen = new Set<string>();
    return list.filter((item) => {
      if (seen.has(item.skillName)) return false;
      seen.add(item.skillName);
      return true;
    });
  }, [skill, skills]);

  const load = useCallback(async () => {
    const current = ++generation.current;
    setLoading(true);
    try {
      const [internalAgents, assistantList, ...grantLists] = await Promise.all([
        fetchWorkspaceInternalAgents(PLATFORM_INTERNAL_AGENT_SCOPE),
        listAssistants(),
        ...targets.map((item) => fetchSkillAgents(item.skillName)),
      ]);
      if (current !== generation.current) return;
      const assistantRows = assistantList.map((assistant) => ({
        agentCode: assistant.assistantCode,
        name: assistant.name,
      }));
      const assistantCodes = new Set(assistantRows.map((item) => item.agentCode));
      setAssistants(assistantRows);
      setAgents(
        internalAgents
          .map((agent) => ({ agentCode: agent.agentCode, name: agent.name }))
          .filter((item) => !assistantCodes.has(item.agentCode))
      );
      const grantSets = grantLists.map((grants) => new Set(grants.agentCodes));
      // Single skill keeps its exact grants. For a batch, only Agents already
      // assigned to every selected skill are pre-checked (the shared baseline).
      setSelected(
        grantSets.length > 0
          ? [...grantSets[0]].filter((code) => grantSets.every((set) => set.has(code)))
          : []
      );
      setError("");
    } catch (e) {
      if (current === generation.current) {
        setError(e instanceof Error ? e.message : String(e));
      }
    } finally {
      if (current === generation.current) setLoading(false);
    }
  }, [targets]);

  useEffect(() => {
    void load();
    return () => {
      generation.current += 1;
    };
  }, [load]);

  async function save() {
    if (busy || targets.length === 0) return;
    setBusy(true);
    let anySaved = false;
    let failed = false;
    try {
      for (const target of targets) {
        await setSkillAgents(target.skillName, selected);
        anySaved = true;
      }
      await client.invalidateQueries({ queryKey: ["agent-skills"] });
      refreshAfterClose.current = false;
      onSaved();
    } catch (e) {
      failed = true;
      if (anySaved) refreshAfterClose.current = true;
      toast.error(e instanceof Error ? e.message : String(e));
    } finally {
      // Partial batch writes are real grants already persisted on the server;
      // always drop cached Agent skill grants and refresh the parent on close.
      if (failed && anySaved) {
        try {
          await client.invalidateQueries({ queryKey: ["agent-skills"] });
        } catch {
          // Keep the original write error visible; invalidation is best effort.
        }
      }
      setBusy(false);
    }
  }

  function close() {
    if (refreshAfterClose.current) {
      refreshAfterClose.current = false;
      notifyCapabilityResourcesChanged();
    }
    onClose();
  }

  const toggle = (agentCode: string, checked: boolean) => {
    setSelected((current) =>
      checked
        ? current.includes(agentCode)
          ? current
          : [...current, agentCode]
        : current.filter((code) => code !== agentCode)
    );
  };

  const quickCodes = useMemo(() => {
    const codes = new Set([
      ...assistants.map((item) => item.agentCode),
      ...agents.map((item) => item.agentCode),
    ]);
    return [MAIN_ASSISTANT_CODE, MAIN_AGENT_CODE].filter((code) => codes.has(code));
  }, [assistants, agents]);

  const normalizedSearch = search.trim().toLowerCase();
  const matchesSearch = (agent: GrantAgent) =>
    `${agent.name} ${agent.agentCode}`.toLowerCase().includes(normalizedSearch);
  const visibleAssistants = assistants.filter(matchesSearch);
  const visibleAgents = agents.filter(matchesSearch);
  const hasVisibleAgents = visibleAssistants.length > 0 || visibleAgents.length > 0;
  const multiple = targets.length > 1;

  if (targets.length === 0) return null;

  return (
    <Dialog
      open
      disablePointerDismissal
      onOpenChange={(o) => {
        if (!o && !busy) close();
      }}
    >
      <DialogContent className="flex max-h-[85dvh] flex-col sm:max-w-2xl">
        <DialogHeader>
          <DialogTitle>{text("assignAgents")}</DialogTitle>
          <DialogDescription>
            {multiple
              ? text("batchDescription", { count: targets.length })
              : targets[0].skillName}
          </DialogDescription>
        </DialogHeader>
        {multiple ? (
          <>
            <ul
              className="flex max-h-24 flex-wrap gap-1.5 overflow-y-auto"
              aria-label={text("batchSkillsLabel")}
            >
              {targets.map((target) => (
                <li
                  key={target.skillName}
                  className="max-w-full break-all rounded-sm border border-[var(--color-outline-variant)] px-1.5 py-0.5 font-mono text-xs"
                >
                  {target.skillName}
                </li>
              ))}
            </ul>
            <p className="text-xs leading-5 text-[var(--color-on-surface-variant)]">
              {text("batchHint", { count: targets.length })}
            </p>
          </>
        ) : null}
        <SearchField
          ariaLabel={text("searchAgents")}
          placeholder={text("searchAgents")}
          value={search}
          onChange={setSearch}
        />
        <div className="flex flex-wrap items-center gap-2">
          <Button
            size="sm"
            variant="outline"
            disabled={busy || loading || quickCodes.length === 0}
            onClick={() =>
              setSelected((current) => [...new Set([...current, ...quickCodes])])
            }
          >
            {text("selectMainAgents")}
          </Button>
          <Button
            size="sm"
            variant="outline"
            disabled={busy || loading || selected.length === 0}
            onClick={() => setSelected([])}
          >
            {text("clear")}
          </Button>
          <span
            className="ml-auto text-xs text-[var(--color-on-surface-variant)]"
            role="status"
          >
            {text("selectedCount", { count: selected.length })}
          </span>
        </div>
        {error ? (
          <div
            role="alert"
            className="flex flex-wrap items-center justify-between gap-2 rounded-md border border-[var(--color-error)]/30 bg-[var(--color-error-container)] px-3 py-2 text-sm text-[var(--color-on-error-container)]"
          >
            <span className="min-w-0 break-words">{error}</span>
            <Button size="sm" variant="outline" onClick={() => void load()}>
              {text("retry")}
            </Button>
          </div>
        ) : null}
        <div className="min-h-0 max-h-[50dvh] space-y-4 overflow-y-auto">
          {loading ? (
            <p role="status" className="text-sm text-[var(--color-on-surface-variant)]">
              {text("loading")}
            </p>
          ) : error ? null : !hasVisibleAgents ? (
            <p role="status" className="text-sm text-[var(--color-on-surface-variant)]">
              {search.trim() ? text("noMatchingAgents") : text("noAgents")}
            </p>
          ) : (
            <>
              {visibleAssistants.length > 0 ? (
                <section aria-labelledby={personaiHeadingId}>
                  <h3
                    id={personaiHeadingId}
                    className="mb-2 text-xs font-semibold text-[var(--color-on-surface-variant)]"
                  >
                    {text("personaiGroup")}
                    <span className="ml-1 font-normal">
                      ({visibleAssistants.length})
                    </span>
                  </h3>
                  <div className="space-y-2">
                    {visibleAssistants.map((agent) => (
                      <AgentGrantRow
                        key={agent.agentCode}
                        agent={agent}
                        checked={selected.includes(agent.agentCode)}
                        disabled={busy}
                        onToggle={(checked) => toggle(agent.agentCode, checked)}
                      />
                    ))}
                  </div>
                </section>
              ) : null}
              {visibleAgents.length > 0 ? (
                <section aria-labelledby={agentsHeadingId}>
                  <h3
                    id={agentsHeadingId}
                    className="mb-2 text-xs font-semibold text-[var(--color-on-surface-variant)]"
                  >
                    {text("internalAgentsGroup")}
                    <span className="ml-1 font-normal">
                      ({visibleAgents.length})
                    </span>
                  </h3>
                  <div className="space-y-2">
                    {visibleAgents.map((agent) => (
                      <AgentGrantRow
                        key={agent.agentCode}
                        agent={agent}
                        checked={selected.includes(agent.agentCode)}
                        disabled={busy}
                        onToggle={(checked) => toggle(agent.agentCode, checked)}
                      />
                    ))}
                  </div>
                </section>
              ) : null}
            </>
          )}
        </div>
        <DialogFooter>
          <Button variant="outline" disabled={busy} onClick={close}>
            {text("cancel")}
          </Button>
          <Button
            disabled={busy || loading || !!error || targets.length === 0}
            onClick={() => void save()}
          >
            {text("save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
