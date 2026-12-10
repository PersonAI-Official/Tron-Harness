import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { ArrowDown, ArrowUp, LoaderCircle, Pencil, PlugZap, Trash2 } from "lucide-react";

import { SelectInput } from "@/components/forms";
import { InfoTooltip } from "@/components/info-tooltip";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Dialog, DialogContent, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog";
import { Field, FieldLabel } from "@/components/ui/field";
import { Input } from "@/components/ui/input";
import { SelectItem } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { useToast } from "@/components/ui/toast";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { SurfaceCard } from "@/shared";
import { getApiAccessToken } from "@/shared/api/httpClient";
import {
  DesktopBridge,
  type TestUpdateSourceResult,
  type UpdateSourceConfig,
  type UpdateSourcesSettings,
  type UpdateSourceType,
} from "@/shared/desktop/DesktopBridge";

interface SourceFormState {
  id?: string;
  builtIn: boolean;
  type: UpdateSourceType;
  name: string;
  enabled: boolean;
  serverUrl: string;
  githubRepo: string;
}

const DEFAULT_PERSONAI_URL = "https://personai.chat/person-ai-index";
const DEFAULT_GITHUB_REPO = "PersonAI-Official/Tron-Harness";

function emptyFormState(): SourceFormState {
  return {
    builtIn: false,
    type: "github",
    name: "",
    enabled: true,
    serverUrl: DEFAULT_PERSONAI_URL,
    githubRepo: DEFAULT_GITHUB_REPO,
  };
}

function formStateFromSource(source: UpdateSourceConfig): SourceFormState {
  return {
    id: source.id,
    builtIn: source.builtIn,
    type: source.type,
    name: source.name,
    enabled: source.enabled,
    serverUrl: source.serverUrl || DEFAULT_PERSONAI_URL,
    githubRepo: source.githubRepo || DEFAULT_GITHUB_REPO,
  };
}

function errorMessage(error: unknown): string {
  return error instanceof Error && error.message ? error.message : String(error || "Operation failed");
}

function sourceAddressSummary(source: UpdateSourceConfig): string {
  if (source.type === "personai") {
    return source.serverUrl || DEFAULT_PERSONAI_URL;
  }
  return source.githubRepo || DEFAULT_GITHUB_REPO;
}

export function UpdateSourcesPage() {
  const { t } = useTranslation(["pages", "common", "shell"]);
  const pageT = useCallback(
    (key: string, options?: Record<string, unknown>) => t(`pages:updateSources.${key}`, options),
    [t],
  );
  const toast = useToast();
  const bridge = useMemo(() => new DesktopBridge(), []);
  const isElectron = bridge.isElectron();

  const [settings, setSettings] = useState<UpdateSourcesSettings | null>(null);
  const [loading, setLoading] = useState(isElectron);
  const [pending, setPending] = useState(false);
  const [testingId, setTestingId] = useState<string | null>(null);
  const [testResults, setTestResults] = useState<Record<string, TestUpdateSourceResult>>({});
  const [deletingId, setDeletingId] = useState<string | null>(null);
  const [formOpen, setFormOpen] = useState(false);
  const [form, setForm] = useState<SourceFormState>(emptyFormState);

  const loadSettings = useCallback(async () => {
    if (!isElectron) return;
    setLoading(true);
    try {
      const result = await bridge.getUpdateSources();
      setSettings(result);
    } catch (error) {
      toast.error(errorMessage(error), { title: pageT("errors.load") });
    } finally {
      setLoading(false);
    }
  }, [bridge, isElectron, pageT, toast]);

  useEffect(() => {
    void loadSettings();
  }, [loadSettings]);

  const sources = settings?.sources ?? [];
  const enabledSources = sources.filter((item) => item.enabled);
  const activeSourceId = settings?.activeSourceId ?? "auto";

  function openCreateDialog() {
    setForm(emptyFormState());
    setFormOpen(true);
  }

  function openEditDialog(source: UpdateSourceConfig) {
    setForm(formStateFromSource(source));
    setFormOpen(true);
  }

  function closeForm() {
    setFormOpen(false);
  }

  async function handleSaveForm() {
    if (pending) return;
    const trimmedName = form.name.trim();
    if (!trimmedName) return;
    if (form.type === "personai" && !form.serverUrl.trim()) return;
    if (form.type === "github" && !form.githubRepo.trim()) return;

    setPending(true);
    try {
      const payload: Partial<UpdateSourceConfig> = form.type === "personai"
        ? {
            id: form.id,
            type: "personai",
            name: trimmedName,
            enabled: form.enabled,
            serverUrl: form.serverUrl.trim(),
          }
        : {
            id: form.id,
            type: "github",
            name: trimmedName,
            enabled: form.enabled,
            githubRepo: form.githubRepo.trim(),
          };
      const updated = await bridge.saveUpdateSource(payload);
      setSettings(updated);
      closeForm();
      toast.success(pageT("messages.saved"));
    } catch (error) {
      toast.error(errorMessage(error), { title: pageT("errors.save") });
    } finally {
      setPending(false);
    }
  }

  async function handleToggleEnabled(source: UpdateSourceConfig, enabled: boolean) {
    if (pending) return;
    setPending(true);
    try {
      const updated = await bridge.saveUpdateSource({ ...source, enabled });
      setSettings(updated);
    } catch (error) {
      toast.error(errorMessage(error), { title: pageT("errors.save") });
    } finally {
      setPending(false);
    }
  }

  async function handleActiveSourceChange(value: string) {
    if (pending) return;
    setPending(true);
    try {
      const updated = await bridge.setActiveUpdateSource(value);
      setSettings(updated);
    } catch (error) {
      toast.error(errorMessage(error), { title: pageT("errors.save") });
    } finally {
      setPending(false);
    }
  }

  async function handleMove(index: number, direction: -1 | 1) {
    if (pending) return;
    const targetIndex = index + direction;
    if (targetIndex < 0 || targetIndex >= sources.length) return;
    const ids = sources.map((item) => item.id);
    const [moved] = ids.splice(index, 1);
    ids.splice(targetIndex, 0, moved);
    setPending(true);
    try {
      const updated = await bridge.reorderUpdateSources(ids);
      setSettings(updated);
    } catch (error) {
      toast.error(errorMessage(error), { title: pageT("errors.save") });
    } finally {
      setPending(false);
    }
  }

  async function handleDelete(sourceId: string) {
    if (pending) return;
    setPending(true);
    try {
      const updated = await bridge.deleteUpdateSource(sourceId);
      setSettings(updated);
      setDeletingId(null);
      toast.success(pageT("messages.deleted"));
    } catch (error) {
      toast.error(errorMessage(error), { title: pageT("errors.delete") });
    } finally {
      setPending(false);
    }
  }

  async function handleResetDefaults() {
    if (pending) return;
    setPending(true);
    try {
      const updated = await bridge.resetUpdateSources();
      setSettings(updated);
      setTestResults({});
      toast.success(pageT("messages.reset"));
    } catch (error) {
      toast.error(errorMessage(error), { title: pageT("errors.save") });
    } finally {
      setPending(false);
    }
  }

  async function handleTest(source: UpdateSourceConfig) {
    if (testingId) return;
    setTestingId(source.id);
    try {
      const result = await bridge.testUpdateSource(source, getApiAccessToken() ?? "");
      setTestResults((current) => ({ ...current, [source.id]: result }));
      if (result.ok) {
        const versionText = result.latestVersion ? `v${result.latestVersion}` : pageT("test.noRelease");
        toast.success(pageT("messages.testOk", { name: source.name, version: versionText }));
      } else {
        toast.error(result.message || pageT("errors.test"), { title: pageT("errors.test") });
      }
    } catch (error) {
      const message = errorMessage(error);
      setTestResults((current) => ({ ...current, [source.id]: { ok: false, message } }));
      toast.error(message, { title: pageT("errors.test") });
    } finally {
      setTestingId(null);
    }
  }

  if (!isElectron) {
    return (
      <div className="mx-auto w-full max-w-6xl space-y-4 px-1 py-2 sm:px-3 lg:px-5">
        <SurfaceCard>
          <h1 className="text-base font-semibold text-[var(--color-on-surface)]">{pageT("title")}</h1>
          <p className="mt-2 text-sm text-[var(--color-on-surface-variant)]">{pageT("desktopOnly")}</p>
        </SurfaceCard>
      </div>
    );
  }

  return (
    <div className="mx-auto w-full max-w-6xl space-y-4 px-1 py-2 sm:px-3 lg:px-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex items-center gap-1.5">
          <h1 className="text-xl font-semibold text-[var(--color-on-surface)]">{pageT("title")}</h1>
          <InfoTooltip ariaLabel={pageT("help")}>{pageT("description")}</InfoTooltip>
        </div>
        <div className="flex flex-wrap items-center gap-2">
          <Button size="sm" variant="outline" disabled={pending || loading} onClick={() => void handleResetDefaults()}>
            {pageT("actions.reset")}
          </Button>
          <Button size="sm" disabled={pending || loading} onClick={openCreateDialog}>
            {pageT("actions.add")}
          </Button>
        </div>
      </div>

      <SurfaceCard className="space-y-3">
        <div className="flex items-center gap-1.5">
          <h2 className="text-sm font-semibold text-[var(--color-on-surface)]">{pageT("strategy.title")}</h2>
          <InfoTooltip ariaLabel={pageT("strategy.title")}>{pageT("strategy.hint")}</InfoTooltip>
        </div>
        <div className="w-full sm:w-64">
          <SelectInput
            aria-label={pageT("strategy.title")}
            disabled={pending || loading || enabledSources.length === 0}
            value={activeSourceId}
            onValueChange={(value) => { if (value) void handleActiveSourceChange(value); }}
          >
            <SelectItem value="auto">{pageT("strategy.autoOption")}</SelectItem>
            {enabledSources.map((source) => (
              <SelectItem key={source.id} value={source.id}>
                {source.name}
              </SelectItem>
            ))}
          </SelectInput>
        </div>
        {!loading && enabledSources.length === 0 ? (
          <p role="alert" className="text-xs text-destructive">{pageT("errors.noEnabledSources")}</p>
        ) : null}
      </SurfaceCard>

      <SurfaceCard className="overflow-hidden p-0">
        {loading ? (
          <div className="flex items-center gap-2 p-6 text-sm text-[var(--color-on-surface-variant)]">
            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
            {pageT("loading")}
          </div>
        ) : sources.length === 0 ? (
          <p className="p-6 text-sm text-[var(--color-on-surface-variant)]">{pageT("empty")}</p>
        ) : (
          <div className="divide-y divide-[var(--color-outline-variant)]">
            {sources.map((source, index) => {
              const testResult = testResults[source.id];
              const isTesting = testingId === source.id;
              const isPinned = activeSourceId === source.id;
              return (
                <div key={source.id} className="space-y-3 p-4 sm:px-5">
                  <div className="flex flex-wrap items-start justify-between gap-4">
                    <div className="min-w-0 flex-1 space-y-1">
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-medium text-[var(--color-on-surface)]">{source.name}</span>
                        {source.builtIn ? (
                          <Badge size="sm" variant="outline">{pageT("badges.builtIn")}</Badge>
                        ) : null}
                        {isPinned ? (
                          <Badge size="sm" variant="info">{pageT("badges.pinned")}</Badge>
                        ) : null}
                        {!source.enabled ? (
                          <Badge size="sm" variant="outline">{pageT("badges.disabled")}</Badge>
                        ) : null}
                      </div>
                      <p className="break-all text-xs text-[var(--color-on-surface-variant)]">
                        {sourceAddressSummary(source)}
                      </p>
                      {testResult ? (
                        <p className={`text-xs ${testResult.ok ? "text-[var(--color-on-surface-variant)]" : "text-destructive"}`}>
                          {testResult.ok
                            ? pageT("test.okDetail", {
                                version: testResult.latestVersion ? `v${testResult.latestVersion}` : pageT("test.noRelease"),
                                status: testResult.hasUpdate ? pageT("test.hasUpdate") : pageT("test.upToDate"),
                              })
                            : pageT("test.failedDetail", { message: testResult.message || pageT("errors.test") })}
                        </p>
                      ) : null}
                    </div>

                    <div className="flex shrink-0 items-center gap-1.5">
                      <Switch
                        aria-label={pageT("actions.toggle", { name: source.name })}
                        checked={source.enabled}
                        disabled={pending}
                        onCheckedChange={(checked) => void handleToggleEnabled(source, checked)}
                      />

                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <Button
                              size="icon"
                              variant="ghost"
                              disabled={pending || index === 0}
                              aria-label={pageT("actions.moveUp", { name: source.name })}
                              onClick={() => void handleMove(index, -1)}
                            />
                          }
                        >
                          <ArrowUp className="size-4" aria-hidden="true" />
                        </TooltipTrigger>
                        <TooltipContent>{pageT("actions.moveUpTooltip")}</TooltipContent>
                      </Tooltip>

                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <Button
                              size="icon"
                              variant="ghost"
                              disabled={pending || index === sources.length - 1}
                              aria-label={pageT("actions.moveDown", { name: source.name })}
                              onClick={() => void handleMove(index, 1)}
                            />
                          }
                        >
                          <ArrowDown className="size-4" aria-hidden="true" />
                        </TooltipTrigger>
                        <TooltipContent>{pageT("actions.moveDownTooltip")}</TooltipContent>
                      </Tooltip>

                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <Button
                              size="icon"
                              variant="ghost"
                              disabled={pending || Boolean(testingId)}
                              aria-label={pageT("actions.test", { name: source.name })}
                              onClick={() => void handleTest(source)}
                            />
                          }
                        >
                          {isTesting ? (
                            <LoaderCircle className="size-4 animate-spin motion-reduce:animate-none" aria-hidden="true" />
                          ) : (
                            <PlugZap className="size-4" aria-hidden="true" />
                          )}
                        </TooltipTrigger>
                        <TooltipContent>{pageT("actions.testTooltip")}</TooltipContent>
                      </Tooltip>

                      <Tooltip>
                        <TooltipTrigger
                          render={
                            <Button
                              size="icon"
                              variant="ghost"
                              disabled={pending}
                              aria-label={pageT("actions.edit", { name: source.name })}
                              onClick={() => openEditDialog(source)}
                            />
                          }
                        >
                          <Pencil className="size-4" aria-hidden="true" />
                        </TooltipTrigger>
                        <TooltipContent>{pageT("actions.editTooltip")}</TooltipContent>
                      </Tooltip>

                      {!source.builtIn ? (
                        <Tooltip>
                          <TooltipTrigger
                            render={
                              <Button
                                size="icon"
                                variant="ghost"
                                className="text-destructive hover:text-destructive"
                                disabled={pending}
                                aria-label={pageT("actions.delete", { name: source.name })}
                                onClick={() => setDeletingId(source.id)}
                              />
                            }
                          >
                            <Trash2 className="size-4" aria-hidden="true" />
                          </TooltipTrigger>
                          <TooltipContent>{pageT("actions.deleteTooltip")}</TooltipContent>
                        </Tooltip>
                      ) : null}
                    </div>
                  </div>

                  {deletingId === source.id ? (
                    <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg bg-[var(--color-surface-container)] px-3 py-2">
                      <p className="text-xs text-[var(--color-on-surface)]">{pageT("deleteConfirm", { name: source.name })}</p>
                      <div className="flex gap-2">
                        <Button size="sm" variant="outline" disabled={pending} onClick={() => setDeletingId(null)}>
                          {t("common:dialogSelect.cancel")}
                        </Button>
                        <Button size="sm" variant="destructive" disabled={pending} onClick={() => void handleDelete(source.id)}>
                          {pageT("actions.confirmDelete")}
                        </Button>
                      </div>
                    </div>
                  ) : null}
                </div>
              );
            })}
          </div>
        )}
      </SurfaceCard>

      <Dialog open={formOpen} onOpenChange={(open) => { if (!open && !pending) closeForm(); }}>
        <DialogContent className="sm:max-w-lg" showCloseButton={!pending}>
          <DialogHeader>
            <DialogTitle>{pageT(form.id ? "dialog.editTitle" : "dialog.addTitle")}</DialogTitle>
          </DialogHeader>
          <form onSubmit={(event) => { event.preventDefault(); void handleSaveForm(); }}>
            <fieldset disabled={pending} className="min-w-0 space-y-4">
              <Field>
                <FieldLabel htmlFor="update-source-type">{pageT("fields.type")}</FieldLabel>
                <SelectInput
                  id="update-source-type"
                  value={form.type}
                  disabled={form.builtIn || Boolean(form.id) || pending}
                  onValueChange={(value) => {
                    if (value !== "personai" && value !== "github") return;
                    setForm((current) => ({ ...current, type: value }));
                  }}
                >
                  <SelectItem value="personai">{t("pages:update.sources.personai")}</SelectItem>
                  <SelectItem value="github">{t("pages:update.sources.github")}</SelectItem>
                </SelectInput>
              </Field>

              <Field>
                <FieldLabel htmlFor="update-source-name">{pageT("fields.name")}</FieldLabel>
                <Input
                  id="update-source-name"
                  required
                  value={form.name}
                  placeholder={pageT("fields.namePlaceholder")}
                  onChange={(event) => setForm((current) => ({ ...current, name: event.target.value }))}
                />
              </Field>

              {form.type === "personai" ? (
                <Field>
                  <FieldLabel htmlFor="update-source-server-url">{pageT("fields.serverUrl")}</FieldLabel>
                  <Input
                    id="update-source-server-url"
                    required
                    value={form.serverUrl}
                    placeholder={DEFAULT_PERSONAI_URL}
                    onChange={(event) => setForm((current) => ({ ...current, serverUrl: event.target.value }))}
                  />
                </Field>
              ) : (
                <Field>
                  <FieldLabel htmlFor="update-source-github-repo">{pageT("fields.githubRepo")}</FieldLabel>
                  <Input
                    id="update-source-github-repo"
                    required
                    value={form.githubRepo}
                    placeholder={DEFAULT_GITHUB_REPO}
                    onChange={(event) => setForm((current) => ({ ...current, githubRepo: event.target.value }))}
                  />
                </Field>
              )}

              <div className="flex items-center justify-between gap-4 pt-1">
                <span className="text-sm font-medium text-[var(--color-on-surface)]">{pageT("fields.enabled")}</span>
                <Switch
                  aria-label={pageT("fields.enabled")}
                  checked={form.enabled}
                  onCheckedChange={(checked) => setForm((current) => ({ ...current, enabled: checked }))}
                />
              </div>
            </fieldset>

            <DialogFooter className="mt-6">
              <Button type="button" variant="outline" disabled={pending} onClick={closeForm}>
                {t("common:dialogSelect.cancel")}
              </Button>
              <Button
                type="submit"
                disabled={
                  pending
                  || !form.name.trim()
                  || (form.type === "personai" ? !form.serverUrl.trim() : !form.githubRepo.trim())
                }
              >
                {pageT("actions.save")}
              </Button>
            </DialogFooter>
          </form>
        </DialogContent>
      </Dialog>
    </div>
  );
}
