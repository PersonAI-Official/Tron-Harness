import { Dialog, DialogContent } from "@/components/ui/dialog";
import { Maximize2, X } from "lucide-react";
import {
  useEffect,
  useMemo,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { useNavigate, useSearchParams } from "react-router";

import { Button } from "@/components/ui/button";
import { Field, SelectInput, TextArea, TextInput, TimeZoneSelect } from "@/components/forms";
import { OptionSelect } from "@/components/option-select";
import {
  PageHeader,
  useWorkspaceSpaces,
} from "@/shared";
import { useUserTimeZone } from "@/shared/hooks/useUserTimeZone";
import { useToast } from "@/components/ui/toast";

import { createTask } from "@/domain/task/api";
import { createMockTask } from "@/domain/task/mock/data";
import {
  useTaskOptions,
} from "@/domain/task/hooks";
import { TaskExecutionModelSelect } from "@/domain/task/components";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { fetchWorkspaceInternalAgents, fetchWorkspaceSystemAgents } from "@/domain/agent/api";
import { listWorkspaceInternalAgentsMock, listWorkspaceSystemAgentsMock } from "@/domain/agent/mock";
import { fetchModelSelectOptions } from "@/domain/model/api/modelApi";
import { MODEL_PROVIDERS_UPDATED_EVENT } from "@/shared/lib/shellEvents";
import {
  automationModelCodeFromOption,
  automationModelOptionsForAgent,
  availableAutomationAgents,
  ensureSystemExecutionAgentModels,
  mainAutomationAgentOption,
  optionCodeForAutomationModel,
} from "@/domain/automation/pages/automationExecutionOptions";
import type { AutomationAgentOption } from "@/domain/automation/pages/automationExecutionOptions";
import type {
  TaskPriority,
  TaskSourceType,
  TaskType,
} from "@/domain/task/model";
import { SelectItem } from "@/components/ui/select";

function toggleCode(codes: string[], code: string) {
  return codes.includes(code) ? codes.filter((item) => item !== code) : [...codes, code];
}

function resolveInitialPriority(value: string | null): TaskPriority {
  if (value === "Low" || value === "Medium" || value === "High" || value === "Extra High") {
    return value;
  }
  return "Medium";
}

export function CreateTaskPage() {
  const { t } = useTranslation(["pages"]);
  const [searchParams] = useSearchParams();
  const pageT = (key: string, defaultValue: string, options?: Record<string, unknown>) => (
    t(`tasks.${key}`, { defaultValue, ...options })
  );
  const { timeZone: userTimeZone } = useUserTimeZone();
  const automaticModelLabel = pageT("values.automaticModel", "Conversation Automatic Routing");
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [taskType, setTaskType] = useState<TaskType>("Feature");
  const [sourceType, setSourceType] = useState<TaskSourceType>("Internal");
  const [sourceUrl, setSourceUrl] = useState("");
  const [priority, setPriority] = useState<TaskPriority>(() => resolveInitialPriority(searchParams.get("priority")));
  const [timezone, setTimezone] = useState(userTimeZone);
  const [timezoneTouched, setTimezoneTouched] = useState(false);
  const [agentOptions, setAgentOptions] = useState<AutomationAgentOption[]>(() => [mainAutomationAgentOption]);
  const [selectedAgentCode, setSelectedAgentCode] = useState(mainAutomationAgentOption.agentCode);
  const [selectedModelOptionCode, setSelectedModelOptionCode] = useState(() =>
    optionCodeForAutomationModel(mainAutomationAgentOption.agentCode, null, "workspace"),
  );
  const [workspaceModelOptions, setWorkspaceModelOptions] = useState<Awaited<ReturnType<typeof fetchModelSelectOptions>>>(() => []);
  const [executionOptionsLoading, setExecutionOptionsLoading] = useState(false);
  const [systemModelsLoading, setSystemModelsLoading] = useState(false);
  const [descriptionFullscreenOpen, setDescriptionFullscreenOpen] = useState(false);
  const [submitting, setSubmitting] = useState(false);
  const navigate = useNavigate();
  const toast = useToast();
  const dataSource = getServiceDataSource("task");
  const { selectedPrimarySpace, selectedSecondarySpace } = useWorkspaceSpaces();
  const activeWorkspace = selectedSecondarySpace ?? selectedPrimarySpace;
  const activeWorkspaceCode = activeWorkspace?.workspaceCode ?? "";
  const options = useTaskOptions(activeWorkspaceCode);
  const executionAgentSelectOptions = useMemo(
    () => agentOptions.map((agent) => ({
      label: `${agent.name} (${agent.agentCode})`,
      value: agent.agentCode,
    })),
    [agentOptions],
  );
  const selectedAgent = useMemo(
    () => agentOptions.find((agent) => agent.agentCode === selectedAgentCode) ?? mainAutomationAgentOption,
    [agentOptions, selectedAgentCode],
  );
  const modelOptions = useMemo(
    () => automationModelOptionsForAgent(workspaceModelOptions, selectedAgent, automaticModelLabel),
    [automaticModelLabel, selectedAgent, workspaceModelOptions],
  );
  const selectedModelCode = useMemo(
    () => automationModelCodeFromOption(modelOptions, selectedModelOptionCode),
    [modelOptions, selectedModelOptionCode],
  );

  useEffect(() => {
    if (!timezoneTouched && userTimeZone) {
      setTimezone(userTimeZone);
    }
  }, [timezoneTouched, userTimeZone]);

  useEffect(() => {
    if (agentOptions.some((agent) => agent.agentCode === selectedAgentCode)) return;
    setSelectedAgentCode(mainAutomationAgentOption.agentCode);
  }, [agentOptions, selectedAgentCode]);

  useEffect(() => {
    if (!modelOptions.length) {
      setSelectedModelOptionCode("");
      return;
    }
    if (modelOptions.some((option) => option.optionCode === selectedModelOptionCode)) return;
    setSelectedModelOptionCode(modelOptions[0].optionCode);
  }, [modelOptions, selectedModelOptionCode]);

  useEffect(() => {
    if (!activeWorkspaceCode) {
      setAgentOptions([]);
      setWorkspaceModelOptions([]);
      return;
    }

    let active = true;
    setExecutionOptionsLoading(true);
    const agentsPromise = getServiceDataSource("agent") === "api"
      ? fetchWorkspaceSystemAgents(activeWorkspaceCode)
      : Promise.resolve(listWorkspaceSystemAgentsMock(activeWorkspaceCode));
    const internalAgentsPromise = getServiceDataSource("agent") === "api"
      ? fetchWorkspaceInternalAgents(activeWorkspaceCode)
      : Promise.resolve(listWorkspaceInternalAgentsMock(activeWorkspaceCode));
    const modelsPromise = fetchModelSelectOptions(activeWorkspaceCode);

    Promise.all([agentsPromise, internalAgentsPromise, modelsPromise])
      .then(([agents, internalAgents, models]) => {
        if (!active) return;
        setAgentOptions(availableAutomationAgents(agents, internalAgents));
        setWorkspaceModelOptions(models);
      })
      .catch((error) => {
        if (!active) return;
        setAgentOptions([]);
        setWorkspaceModelOptions([]);
        toast.error(error instanceof Error ? error.message : pageT("errors.executionOptions", "Execution options could not be loaded"));
      })
      .finally(() => {
        if (active) setExecutionOptionsLoading(false);
      });

    return () => {
      active = false;
    };
  }, [activeWorkspaceCode, toast]);

  useEffect(() => {
    if (!activeWorkspaceCode) return;
    let controller: AbortController | null = null;
    const refreshModels = () => {
      controller?.abort();
      const nextController = new AbortController();
      controller = nextController;
      void fetchModelSelectOptions(activeWorkspaceCode, nextController.signal)
        .then((models) => {
          if (!nextController.signal.aborted) setWorkspaceModelOptions(models);
        })
        .catch(() => {
          // Keep existing options on background refresh failures.
        });
    };
    window.addEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refreshModels);
    return () => {
      controller?.abort();
      window.removeEventListener(MODEL_PROVIDERS_UPDATED_EVENT, refreshModels);
    };
  }, [activeWorkspaceCode]);

  async function submitTask() {
    if (submitting) return;

    if (!activeWorkspaceCode) {
      toast.error(pageT("errors.workspaceRequired", "Select a workspace in the shell header before creating a task"));
      return;
    }

    setSubmitting(true);
    const payload = {
      agentCode: selectedAgentCode,
      assigneeUserCodes: [],
      description,
      modelCode: selectedModelCode,
      priority,
      sourceType,
      sourceUrl,
      taskType,
      timezone,
      title,
      workspaceCode: activeWorkspaceCode,
    };

    try {
      const created = dataSource === "api" ? await createTask(payload) : createMockTask(payload);
      toast.success(pageT("messages.created", "Task {{code}} created", { code: created.taskCode }));
      navigate("/tasks");
    } catch (error) {
      const message = error instanceof Error ? error.message : pageT("errors.create", "Task could not be created");
      toast.error(message);
    } finally {
      setSubmitting(false);
    }
  }

  return (
    <div className="flex min-h-full flex-col">
      <PageHeader
        breadcrumbs={[{ label: pageT("title", "Tasks"), href: "/tasks" }, { label: pageT("actions.new", "New") }]}
        title={pageT("detail.create", "Create Task")}
        actions={(
          <>
            <Button size="lg" variant="outline" onClick={() => navigate("/tasks")}>{pageT("actions.cancel", "Cancel")}</Button>
            <Button size="lg" disabled={submitting || !title.trim() || !activeWorkspaceCode} aria-busy={submitting} onClick={submitTask}>
              {submitting ? pageT("actions.saving", "Saving...") : pageT("actions.save", "Save")}
            </Button>
          </>
        )}
      />
      <div className="flex flex-1 flex-col gap-6">
        <div className="grid grid-cols-1 gap-x-4 gap-y-6 lg:grid-cols-2">
        <div className="lg:col-span-2"><Field label={pageT("fields.title", "Task Title")} required>
          <TextInput aria-label={pageT("fields.title", "Task title")} aria-required="true" className="w-full" required value={title} onChange={(event) => setTitle(event.target.value)} />
        </Field></div>
          <Field label={pageT("fields.priority", "Priority")} required>
            <SelectInput aria-label={pageT("fields.priority", "Priority")} aria-required="true" required value={priority} onValueChange={(event) => setPriority(event as TaskPriority)}>
              {options.priorities.map((item) => <SelectItem key={item} value={item}>{pageT(`priorities.${item}`, item)}</SelectItem>)}
            </SelectInput>
          </Field>
          <Field label={pageT("fields.taskType", "Task Type")} required>
            <SelectInput aria-label={pageT("fields.taskType", "Task Type")} aria-required="true" required value={taskType} onValueChange={(event) => setTaskType(event as TaskType)}>
              {options.taskTypes.map((item) => <SelectItem key={item} value={item}>{pageT(`types.${item}`, item)}</SelectItem>)}
            </SelectInput>
          </Field>
          <Field label={pageT("fields.sourceType", "Source Type")} required>
            <SelectInput aria-label={pageT("fields.sourceType", "Source Type")} aria-required="true" required value={sourceType} onValueChange={(event) => setSourceType(event as TaskSourceType)}>
              {options.sourceTypes.map((item) => <SelectItem key={item} value={item}>{pageT(`sourceTypes.${item}`, item)}</SelectItem>)}
            </SelectInput>
          </Field>
          <Field label={pageT("fields.sourceUrl", "Source URL")}>
            <TextInput aria-label={pageT("fields.sourceUrl", "Source URL")} placeholder={pageT("placeholders.sourceUrl", "Optional GitHub/GitLab URL")} value={sourceUrl} onChange={(event) => setSourceUrl(event.target.value)} />
          </Field>
          <Field label={pageT("fields.executionAgent", "Execution Agent")}>
            <OptionSelect
              ariaLabel={pageT("aria.executionAgent", "Task execution agent")}
              disabled={executionOptionsLoading || !activeWorkspaceCode}
              loading={executionOptionsLoading}
              loadingLabel={pageT("values.loadingAgents", "Loading agents...")}
              options={executionAgentSelectOptions}
              value={selectedAgentCode}
              onChange={(value) => {
                setSelectedAgentCode(value);
                const target = agentOptions.find((agent) => agent.agentCode === value);
                if (target?.modelOptionSource === "agent" && (target.modelCacheState !== "READY" || target.models.length === 0)) {
                  setSystemModelsLoading(true);
                  void ensureSystemExecutionAgentModels({
                    workspaceCode: activeWorkspaceCode,
                    agent: target,
                    dataSource: getServiceDataSource("agent"),
                    onUpdated: setAgentOptions,
                    onError: (message) => toast.error(message),
                  }).finally(() => setSystemModelsLoading(false));
                }
              }}
            />
          </Field>
          <Field label={pageT("fields.executionModel", "Execution Model")}>
            <TaskExecutionModelSelect
              ariaLabel={pageT("aria.executionModel", "Task execution model")}
              emptyLabel={pageT("values.noModels", "No executable models")}
              disabled={executionOptionsLoading || systemModelsLoading || !activeWorkspaceCode || !modelOptions.length}
              loading={executionOptionsLoading || systemModelsLoading}
              loadingLabel={pageT("values.loadingModels", "Loading models...")}
              options={modelOptions}
              value={selectedModelOptionCode}
              onChange={setSelectedModelOptionCode}
            />
          </Field>
          <Field label={pageT("fields.timezone", "Time zone")}>
            <TimeZoneSelect
              ariaLabel={pageT("aria.timezone", "Task time zone")}
              emptyLabel={pageT("values.noTimeZones", "No matching time zone")}
              placeholder={pageT("placeholders.timezone", "Search time zone...")}
              value={timezone}
              onChange={(next) => {
                setTimezoneTouched(true);
                setTimezone(next);
              }}
            />
          </Field>
        </div>
        <Field className="flex flex-1 flex-col" label={pageT("fields.description", "Description")} hint={pageT("descriptionHelp", "The description is included in the task context sent to the execution agent. Refer to configured variables by name, for example $VAR1; the description is not automatically substituted.")} hintAriaLabel={pageT("aria.descriptionHelp", "Task description help")} actions={
              <Button
                size="lg"
                type="button"
                variant="ghost"
                aria-label={pageT("aria.openDescription", "Open description fullscreen")}
                onClick={() => setDescriptionFullscreenOpen(true)}
              >
                <Maximize2 size={14} aria-hidden="true" />
              </Button>
        }>
            <TextArea
              aria-label={pageT("aria.description", "Task description")}
              className="min-h-36 w-full flex-1"
              placeholder={pageT("placeholders.description", "Describe the outcome, expected deliverables, context, constraints, and variable references like $VAR1...")}
              value={description}
              onChange={(event) => setDescription(event.target.value)}
            />
        </Field>
      </div>
      {descriptionFullscreenOpen ? (
        <Dialog open={descriptionFullscreenOpen} onOpenChange={setDescriptionFullscreenOpen}>
          <DialogContent showCloseButton={false}
            className="gap-0 p-0 sm:max-w-none flex h-[min(88vh,64rem)] w-[min(96vw,72rem)] flex-col rounded-2xl border border-[var(--color-outline-variant)] bg-[var(--color-elevated-surface)] shadow-[0_20px_60px_rgba(0,0,0,0.28)]"
            aria-modal="true"
            aria-label={pageT("aria.descriptionFullscreen", "Description fullscreen editor")}
          >
            <div className="flex items-center justify-between gap-3 border-b border-[var(--color-outline-variant)] px-5 py-4">
              <div>
                <h2 className="text-base font-semibold text-[var(--color-on-surface)]">{pageT("fields.description", "Description")}</h2>
                <p className="mt-1 text-[13px] text-[var(--color-on-surface-variant)]">
                  {pageT("descriptionFullscreenHint", "Write the objective, deliverables, context, constraints, and variable references in a larger workspace.")}
                </p>
              </div>
              <Button
                size="icon"
                type="button"
                variant="ghost"
                aria-label={pageT("aria.closeDescription", "Close description fullscreen")}
                onClick={() => setDescriptionFullscreenOpen(false)}
              >
                <X size={16} aria-hidden="true" />
              </Button>
            </div>
            <div className="min-h-0 flex-1 px-5 py-4">
              <TextArea
                aria-label={pageT("aria.descriptionFullscreen", "Task description fullscreen")}
                className="h-full min-h-0 w-full resize-none"
                value={description}
                onChange={(event) => setDescription(event.target.value)}
              />
            </div>
          </DialogContent>
        </Dialog>
      ) : null}
    </div>
  );
}
