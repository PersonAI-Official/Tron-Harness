import type { TFunction } from "i18next";
import { useCallback, useEffect, useId, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";

import { ConfirmDialog } from "@/components/confirm-dialog";
import { Button } from "@/components/ui/button";
import { TextArea } from "@/components/forms";
import { SurfaceCard } from "@/shared";
import { cn } from "@/shared/lib/utils";
import {
  getCapabilityPackConfiguration,
  resetCapabilityPackConfiguration,
  updateCapabilityPackConfiguration,
  type PackConfigurationSnapshot,
} from "../api/capabilityApi";
import {
  JsonSchemaForm,
  createSchemaDraft,
  hasSchemaFields,
  jsonValuesEqual,
  prepareSchemaSubmission,
  validateJsonSchemaValue,
  type SchemaValidationIssue,
} from "./JsonSchemaForm";

type SettingsView = "form" | "json";
type SavedState = "saved" | "reset" | null;

function errorMessage(reason: unknown): string {
  return reason instanceof Error ? reason.message : String(reason);
}

function initialDraft(snapshot: PackConfigurationSnapshot): unknown {
  return createSchemaDraft(snapshot.schema, snapshot.value, snapshot.defaultValue, snapshot.configuredSecretPaths);
}

function formatJson(value: unknown): string {
  if (value === undefined) return "{}";
  return JSON.stringify(value, null, 2) ?? "";
}

function translateIssue(issue: SchemaValidationIssue, t: TFunction<"pages">): string {
  const prefix = "capabilityManagement.settings";
  switch (issue.code) {
    case "required":
      return t(`${prefix}.validation.required`);
    case "type":
      return t(`${prefix}.validation.type`, { type: issue.params?.type ?? "" });
    case "enum":
      return t(`${prefix}.validation.enum`);
    case "pattern":
      return t(`${prefix}.validation.pattern`);
    case "minLength":
      return t(`${prefix}.constraints.minLength`, { min: issue.params?.min ?? "" });
    case "maxLength":
      return t(`${prefix}.constraints.maxLength`, { max: issue.params?.max ?? "" });
    case "minimum":
      return t(`${prefix}.constraints.minimum`, { min: issue.params?.min ?? "" });
    case "maximum":
      return t(`${prefix}.constraints.maximum`, { max: issue.params?.max ?? "" });
  }
}

function ViewButton({
  active,
  disabled,
  describedBy,
  onClick,
  children,
}: {
  active: boolean;
  disabled?: boolean;
  describedBy?: string;
  onClick: () => void;
  children: string;
}) {
  return (
    <Button
      type="button"
      size="sm"
      variant="ghost"
      aria-pressed={active}
      aria-describedby={describedBy}
      disabled={disabled}
      onClick={onClick}
      className={cn(
        "rounded-md border border-transparent px-2.5",
        active
          ? "bg-[var(--color-primary-container)] font-semibold text-[var(--color-on-primary-container)] hover:bg-[var(--color-primary-container)] hover:text-[var(--color-on-primary-container)]"
          : "text-[var(--color-on-surface-variant)] hover:bg-[var(--color-surface-container)] hover:text-[var(--color-on-surface)]",
      )}
    >
      {children}
    </Button>
  );
}

export interface CapabilityPackSettingsPanelProps {
  packId: string;
  onSaved?: () => void;
}

export function CapabilityPackSettingsPanel({ packId, onSaved }: CapabilityPackSettingsPanelProps) {
  const { t, i18n } = useTranslation("pages");
  const settingsT = (key: string) => t(`capabilityManagement.settings.${key}`);
  const jsonId = useId();
  const jsonErrorId = `${jsonId}-error`;

  const [snapshot, setSnapshot] = useState<PackConfigurationSnapshot | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<string | null>(null);
  const [reloadToken, setReloadToken] = useState(0);
  const [draft, setDraft] = useState<unknown>({});
  const [mode, setMode] = useState<SettingsView>("form");
  const [jsonText, setJsonText] = useState("{}");
  const [jsonError, setJsonError] = useState(false);
  const [saving, setSaving] = useState(false);
  const [resetting, setResetting] = useState(false);
  const [actionError, setActionError] = useState<{ kind: "save" | "reset"; message: string } | null>(null);
  const [saved, setSaved] = useState<SavedState>(null);
  const [resetOpen, setResetOpen] = useState(false);

  const applySnapshot = useCallback((next: PackConfigurationSnapshot) => {
    const normalized = initialDraft(next);
    setSnapshot(next);
    setDraft(normalized);
    setJsonText(formatJson(normalized));
    setJsonError(false);
    setActionError(null);
  }, []);

  useEffect(() => {
    const controller = new AbortController();
    setLoading(true);
    setLoadError(null);
    setSnapshot(null);
    setDraft({});
    setJsonText("{}");
    setJsonError(false);
    setActionError(null);
    setSaved(null);
    setResetOpen(false);
    setMode("form");
    getCapabilityPackConfiguration(packId, controller.signal)
      .then((next) => {
        if (controller.signal.aborted) return;
        applySnapshot(next);
        setMode(hasSchemaFields(next.schema) ? "form" : "json");
      })
      .catch((reason: unknown) => {
        if (!controller.signal.aborted) setLoadError(errorMessage(reason));
      })
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [packId, i18n.resolvedLanguage, reloadToken, applySnapshot]);

  const baseline = useMemo(() => (snapshot ? initialDraft(snapshot) : {}), [snapshot]);
  const dirty = useMemo(
    () => (snapshot ? !jsonValuesEqual(draft, baseline) : false),
    [snapshot, draft, baseline],
  );
  const issues = useMemo(
    () => (snapshot ? validateJsonSchemaValue(snapshot.schema, draft, { configuredSecretPaths: snapshot.configuredSecretPaths }) : []),
    [snapshot, draft],
  );
  const fieldErrors = useMemo(() => {
    const map: Record<string, string> = {};
    for (const issue of issues) {
      if (!(issue.path in map)) map[issue.path] = translateIssue(issue, t);
    }
    return map;
  }, [issues, t]);

  const busy = saving || resetting;
  const hasBlockingErrors = jsonError || issues.length > 0;
  const canSave = Boolean(snapshot?.configurable) && dirty && !busy && !hasBlockingErrors;
  const canDiscard = (dirty || jsonError) && !busy;
  const statusMessage = saved === "saved"
    ? settingsT(snapshot?.effective ? "saveSucceededEffective" : "saveSucceededInactive")
    : saved === "reset"
      ? settingsT("resetSucceeded")
      : dirty
        ? settingsT("unsaved")
        : "";

  const handleDraftChange = (next: unknown) => {
    setDraft(next);
    setSaved(null);
    setActionError(null);
  };

  const handleJsonTextChange = (nextText: string) => {
    setJsonText(nextText);
    setSaved(null);
    setActionError(null);
    try {
      const parsed: unknown = JSON.parse(nextText);
      setDraft(parsed);
      setJsonError(false);
    } catch {
      setJsonError(true);
    }
  };

  const switchView = (next: SettingsView) => {
    if (next === mode) return;
    if (next === "form" && jsonError) return;
    if (next === "json") {
      setJsonText(formatJson(draft));
      setJsonError(false);
    }
    setMode(next);
  };

  const handleDiscard = () => {
    if (!snapshot || busy) return;
    setDraft(baseline);
    setJsonText(formatJson(baseline));
    setJsonError(false);
    setActionError(null);
    setSaved(null);
  };

  const handleSave = async () => {
    if (!snapshot || !canSave) return;
    setSaving(true);
    setActionError(null);
    setSaved(null);
    try {
      const submitted = prepareSchemaSubmission(snapshot.schema, draft, snapshot.configuredSecretPaths);
      const next = await updateCapabilityPackConfiguration(packId, submitted);
      applySnapshot(next);
      setSaved("saved");
      onSaved?.();
    } catch (reason: unknown) {
      setActionError({ kind: "save", message: errorMessage(reason) });
    } finally {
      setSaving(false);
    }
  };

  const handleReset = async () => {
    if (!snapshot || busy) return;
    setResetting(true);
    setActionError(null);
    setSaved(null);
    try {
      const next = await resetCapabilityPackConfiguration(packId);
      applySnapshot(next);
      setSaved("reset");
      onSaved?.();
    } catch (reason: unknown) {
      setActionError({ kind: "reset", message: errorMessage(reason) });
    } finally {
      setResetOpen(false);
      setResetting(false);
    }
  };

  return (
    <SurfaceCard className="space-y-4" aria-busy={loading || busy}>
      {loading ? (
        <p role="status" className="text-sm text-[var(--color-on-surface-variant)]">{settingsT("loading")}</p>
      ) : loadError ? (
        <div
          role="alert"
          className="flex flex-wrap items-start justify-between gap-3 rounded-md border border-[var(--color-error)]/30 bg-[var(--color-error-container)] px-3 py-2 text-sm text-[var(--color-on-error-container)]"
        >
          <div className="min-w-0">
            <p className="font-medium">{settingsT("loadFailed")}</p>
            <p className="mt-0.5 break-words">{loadError}</p>
          </div>
          <Button type="button" size="sm" variant="outline" onClick={() => setReloadToken((value) => value + 1)}>
            {settingsT("retry")}
          </Button>
        </div>
      ) : !snapshot ? null : snapshot.configurable === false ? (
        <p className="text-sm text-[var(--color-on-surface-variant)]">{settingsT("notConfigurable")}</p>
      ) : (
        <>
          {!snapshot.effective ? (
            <div
              role="status"
              className="rounded-md bg-[var(--color-warning-container,var(--color-surface-container))] px-3 py-2 text-sm text-[var(--color-on-warning-container,var(--color-on-surface))]"
            >
              {settingsT("inactiveNotice")}
            </div>
          ) : null}
          {snapshot.lastError ? (
            <div
              role="alert"
              className="rounded-md border border-[var(--color-error)]/30 bg-[var(--color-error-container)] px-3 py-2 text-sm text-[var(--color-on-error-container)]"
            >
              <p className="font-medium">{settingsT("lastError")}</p>
              <p className="mt-0.5 break-words">{snapshot.lastError}</p>
            </div>
          ) : null}
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p role="status" className="min-h-5 text-xs leading-5 text-[var(--color-on-surface-variant)]">
              {statusMessage}
            </p>
            <div
              role="group"
              aria-label={settingsT("viewSwitcherLabel")}
              className="inline-flex w-fit max-w-full flex-wrap items-center gap-0.5 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] p-1"
            >
              <ViewButton
                active={mode === "form"}
                disabled={mode === "json" && jsonError}
                describedBy={mode === "json" && jsonError ? jsonErrorId : undefined}
                onClick={() => switchView("form")}
              >
                {settingsT("formView")}
              </ViewButton>
              <ViewButton active={mode === "json"} onClick={() => switchView("json")}>
                {settingsT("jsonView")}
              </ViewButton>
            </div>
          </div>
          {actionError ? (
            <div
              role="alert"
              className="rounded-md border border-[var(--color-error)]/30 bg-[var(--color-error-container)] px-3 py-2 text-sm text-[var(--color-on-error-container)]"
            >
              <p className="font-medium">{settingsT(actionError.kind === "save" ? "saveFailed" : "resetFailed")}</p>
              <p className="mt-0.5 break-words">{actionError.message}</p>
            </div>
          ) : null}
          {mode === "form" ? (
            <JsonSchemaForm
              schema={snapshot.schema}
              value={draft}
              onChange={handleDraftChange}
              configuredSecretPaths={snapshot.configuredSecretPaths}
              errors={fieldErrors}
              disabled={busy}
            />
          ) : (
            <div className="space-y-2">
              <TextArea
                id={jsonId}
                aria-label={settingsT("jsonView")}
                aria-invalid={jsonError || undefined}
                aria-describedby={jsonError ? jsonErrorId : undefined}
                value={jsonText}
                onChange={(event) => handleJsonTextChange(event.target.value)}
                disabled={busy}
                rows={16}
                spellCheck={false}
                autoCorrect="off"
                autoCapitalize="off"
                className="min-h-56 max-h-[60vh] overflow-auto font-mono text-xs leading-5"
              />
              {jsonError ? (
                <p id={jsonErrorId} role="alert" className="text-xs leading-5 text-[var(--color-error)]">
                  {settingsT("validation.invalidJson")}
                </p>
              ) : null}
              {!jsonError && issues.length > 0 ? (
                <ul role="alert" className="space-y-1 text-xs leading-5 text-[var(--color-error)]">
                  {issues.map((issue, index) => (
                    <li key={`${issue.path}:${issue.code}:${index}`} className="break-words">
                      {issue.path ? <code className="mr-1 font-mono">{issue.path}</code> : null}
                      {translateIssue(issue, t)}
                    </li>
                  ))}
                </ul>
              ) : null}
            </div>
          )}
          <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--color-outline-variant)] pt-4">
            <Button
              type="button"
              variant="outline"
              size="sm"
              disabled={busy}
              onClick={() => setResetOpen(true)}
            >
              {resetting ? settingsT("resetting") : settingsT("resetDefault")}
            </Button>
            <div className="flex flex-wrap items-center gap-2">
              <Button
                type="button"
                variant="ghost"
                size="sm"
                disabled={!canDiscard}
                onClick={handleDiscard}
              >
                {settingsT("discard")}
              </Button>
              <Button
                type="button"
                size="sm"
                disabled={!canSave}
                aria-busy={saving}
                onClick={() => void handleSave()}
              >
                {saving ? settingsT("saving") : settingsT("saveAndApply")}
              </Button>
            </div>
          </div>
        </>
      )}
      <ConfirmDialog
        open={resetOpen}
        title={settingsT("resetTitle")}
        description={settingsT("resetDescription")}
        cancelText={settingsT("cancel")}
        confirmText={settingsT("resetConfirm")}
        pendingText={settingsT("resetting")}
        pending={resetting}
        onConfirm={() => void handleReset()}
        onCancel={() => {
          if (!resetting) setResetOpen(false);
        }}
      />
    </SurfaceCard>
  );
}
