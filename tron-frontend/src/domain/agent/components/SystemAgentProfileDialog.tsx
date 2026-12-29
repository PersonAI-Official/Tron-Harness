import { AgentAvatarPicker, SYSTEM_AGENT_AVATAR_IDS } from "./AgentAvatarPicker";
import { AgentDescriptionField } from "./AgentDescriptionField";
import type { ReasoningEffort } from "@/domain/model/model/ModelRegistryModel";
import { AgentActivationSwitch } from "./AgentActivationSwitch";
import { useToast } from "@/components/ui/toast";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { RefreshCw } from "lucide-react";
import { Field, SelectInput, TextInput } from "@/components/forms";
import { SelectItem } from "@/components/ui/select";
import { Combobox, ComboboxInput, ComboboxPopup, ComboboxList, ComboboxItem, ComboboxEmpty } from "@/components/ui/combobox";
import { Button } from "@/components/ui/button";
import { Switch } from "@/components/ui/switch";
import { InfoTooltip } from "@/components/info-tooltip";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import type { PlatformSystemAgentRecord, SystemAgentProfilePayload } from "../model";

export function SystemAgentProfileDialog({ agents, record, onRefreshModels, onSave, onClose }: {
  agents: PlatformSystemAgentRecord[];
  record?: PlatformSystemAgentRecord;
  onRefreshModels?: (agentCode: string, force: boolean) => Promise<PlatformSystemAgentRecord | null>;
  onSave: (payload: SystemAgentProfilePayload & { enabled: boolean }) => Promise<void>;
  onClose: () => void;
}) {
  const { t } = useTranslation(["pages", "common"]);
  const text = (key: string) => t(`pages:settingsAgents.profile.${key}`);
  const bases = agents.filter((agent) => !agent.baseAgentCode && (Boolean(record) || (agent.enabled && agent.available)));
  const [baseAgentCode, setBase] = useState(record?.baseAgentCode ?? record?.agentCode ?? bases[0]?.agentCode ?? "");
  const [agentCode, setCode] = useState(record?.agentCode ?? "");
  const [name, setName] = useState(record?.name ?? "");
  const [description, setDescription] = useState(record?.description ?? "");
  const [modelId, setModel] = useState(record?.modelId ?? "");
  const isBase = Boolean(record && !record.baseAgentCode);
  const [avatarId, setAvatar] = useState(record?.avatarId ?? SYSTEM_AGENT_AVATAR_IDS[baseAgentCode] ?? "robot");
  const [effort, setEffort] = useState<ReasoningEffort | "Default">(record?.reasoningEffort ?? "Default");
  const [fastMode, setFastMode] = useState(record?.fastMode ?? false);
  const [enabled, setEnabled] = useState(record?.enabled ?? true);
  const toast = useToast();
  const [busy, setBusy] = useState(false);
  const [refreshingModels, setRefreshingModels] = useState(false);
  const autoRefreshedBasesRef = useRef<Set<string>>(new Set());
  const base = bases.find((agent) => agent.agentCode === baseAgentCode);
  const isCodex = baseAgentCode === "codex";
  const codeValid = /^[a-z][a-z0-9_-]{0,63}$/.test(agentCode);
  const modelValid = isBase || (Boolean(modelId.trim()) && (!["opencode", "dsh"].includes(baseAgentCode) || /^[^/\s]+\/\S+$/.test(modelId.trim())));
  const selectedModel = base?.models.find((model) => model.modelId === modelId.trim());
  const effortOptions: ReasoningEffort[] = selectedModel?.supportedReasoningEfforts?.length
    ? selectedModel.supportedReasoningEfforts : ["dsh", "agy"].includes(baseAgentCode) ? [] : ["None", "Minimal", "Low", "Medium", "High", "XHigh", "Max", "Ultra"];

  async function refreshModels(targetBaseCode: string, force: boolean) {
    if (!onRefreshModels || !targetBaseCode) return;
    setRefreshingModels(true);
    try {
      await onRefreshModels(targetBaseCode, force);
    } finally {
      setRefreshingModels(false);
    }
  }

  useEffect(() => {
    if (isBase || !baseAgentCode || !onRefreshModels) return;
    const targetBase = bases.find((agent) => agent.agentCode === baseAgentCode);
    if (!targetBase) return;
    if (targetBase.modelCacheState === "READY" && targetBase.models.length > 0) return;
    if (autoRefreshedBasesRef.current.has(baseAgentCode)) return;
    autoRefreshedBasesRef.current.add(baseAgentCode);
    void refreshModels(baseAgentCode, false);
  }, [baseAgentCode, isBase]);
  async function save() {
    if (busy || !codeValid || !name.trim() || !modelValid || !baseAgentCode) return;
    setBusy(true);
    try { await onSave({ agentCode, name: name.trim(), description: description.trim(), baseAgentCode, modelId: modelId.trim(), reasoningEffort: effort === "Default" ? null : effort, fastMode: isCodex && fastMode, avatarId, enabled }); onClose(); }
    catch (cause) { toast.error(cause instanceof Error ? cause.message : text("saveFailed")); }
    finally { setBusy(false); }
  }
  return <Dialog disablePointerDismissal open onOpenChange={(open, details) => {
    if (busy || details.reason === "outside-press") { details.cancel(); return; }
    if (!open) onClose();
  }}>
    <DialogContent className="max-h-[90dvh] overflow-y-auto sm:max-w-2xl" showCloseButton={!busy}>
      <DialogHeader><div className="flex items-center justify-between gap-4 pr-8"><DialogTitle>{text(record ? "editTitle" : "createTitle")}</DialogTitle><AgentActivationSwitch checked={enabled} disabled={busy} onChange={setEnabled} /></div></DialogHeader>
      <form className="space-y-4" onSubmit={(event) => { event.preventDefault(); void save(); }}>
        <Field label={text("base")} required>
          <SelectInput value={baseAgentCode} disabled={busy || Boolean(record)} onValueChange={(value) => { setBase(String(value)); setModel(""); setEffort("Default"); setFastMode(false); }}>
            {bases.map((agent) => <SelectItem key={agent.agentCode} value={agent.agentCode}>{agent.name}</SelectItem>)}
            {record?.baseAgentCode && !base ? <SelectItem value={record.baseAgentCode}>{record.baseAgentCode}</SelectItem> : null}
          </SelectInput>
        </Field>
        {!bases.length && !record ? <p role="status">{text("scanFirst")}</p> : null}
        <AgentAvatarPicker value={avatarId} disabled={busy} onChange={setAvatar} />
        <Field label={text("name")} required><TextInput value={name} disabled={busy || isBase} maxLength={128} onChange={(event) => setName(event.target.value)} /></Field>
        <AgentDescriptionField value={description} disabled={busy} onChange={setDescription} />
        {!record ? <Field label={text("code")} required error={agentCode && !codeValid ? text("codeHelp") : undefined}>
          <TextInput value={agentCode} disabled={busy} maxLength={64} onChange={(event) => setCode(event.target.value)} />
        </Field> : null}
        {!isBase && <Field label={text("model")} required>
          <div className="flex items-start gap-2">
            <div className="min-w-0 flex-1">
              <Combobox
                items={base?.models.map((model) => model.modelId) ?? []}
                value={modelId || null}
                inputValue={modelId}
                disabled={busy}
                onValueChange={(value) => { if (value !== null) { setModel(value); setEffort("Default"); } }}
                onInputValueChange={(value, details) => {
                  if (["input-change", "input-clear", "clear-press"].includes(details.reason)) {
                    setModel(value); setEffort("Default");
                  }
                }}
              >
                <ComboboxInput
                  aria-label={text("model")}
                  maxLength={256}
                  placeholder={refreshingModels ? t("pages:settingsAgents.actions.refreshingModels") : text("modelPlaceholder")}
                  autoComplete="off"
                  spellCheck={false}
                />
                <ComboboxPopup className="w-(--anchor-width)">
                  <ComboboxEmpty>{refreshingModels ? t("pages:settingsAgents.actions.refreshingModels") : text("customModelHelp")}</ComboboxEmpty>
                  <ComboboxList>
                    {(id: string) => {
                      const model = base?.models.find((item) => item.modelId === id);
                      return <ComboboxItem key={id} value={id}>
                        <div className="min-w-0 py-1">
                          <div className="break-all text-sm">{id}</div>
                          {model?.displayName !== id && <div className="truncate text-xs text-[var(--color-on-surface-variant)]">{model?.displayName}</div>}
                        </div>
                      </ComboboxItem>;
                    }}
                  </ComboboxList>
                </ComboboxPopup>
              </Combobox>
            </div>
            {onRefreshModels && baseAgentCode ? (
              <Button
                type="button"
                variant="outline"
                size="icon"
                aria-label={t("pages:settingsAgents.actions.refreshModels")}
                title={t("pages:settingsAgents.actions.refreshModels")}
                disabled={busy || refreshingModels}
                onClick={() => void refreshModels(baseAgentCode, true)}
              >
                <RefreshCw aria-hidden="true" className={refreshingModels ? "size-4 animate-spin" : "size-4"} />
              </Button>
            ) : null}
          </div>
          {["opencode", "dsh"].includes(baseAgentCode) ? <p className="text-xs text-[var(--color-on-surface-variant)]">{text(baseAgentCode === "dsh" ? "dshModelHelp" : "openCodeModelHelp")}</p> : null}
        </Field>}
        {!isBase && <Field label={t("common:reasoningEffort.chatLabel")}>
          <SelectInput value={effort} disabled={busy} onValueChange={(value) => setEffort(value as ReasoningEffort | "Default")}>
            <SelectItem value="Default">{t("common:reasoningEffort.providerDefault")}</SelectItem>
            {effortOptions.map((value) => <SelectItem key={value} value={value}>{t(`common:reasoningEffort.values.${value}`)}</SelectItem>)}
          </SelectInput>
        </Field>}
        {isCodex && <div className="flex items-center justify-between gap-4">
          <div className="inline-flex items-center gap-1.5">
            <label htmlFor="system-agent-fast-mode" className="text-sm font-medium">{text("fastMode")}</label>
            <InfoTooltip ariaLabel={text("fastMode")}>{text("fastModeHelp")}</InfoTooltip>
          </div>
          <Switch id="system-agent-fast-mode" checked={fastMode} disabled={busy} onCheckedChange={setFastMode} />
        </div>}
        <DialogFooter>
          <Button type="button" variant="outline" disabled={busy} onClick={onClose}>{text("cancel")}</Button>
          <Button type="submit" disabled={busy || !codeValid || !name.trim() || !modelValid || !baseAgentCode}>{text(busy ? "saving" : "save")}</Button>
        </DialogFooter>
      </form>
    </DialogContent>
  </Dialog>;
}
