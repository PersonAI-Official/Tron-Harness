import { useId, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { CircleAlert } from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent } from "@/components/ui/card";
import { Label } from "@/components/ui/label";
import { SelectItem } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { SelectInput, TextInput } from "@/components/forms";
import { useToast } from "@/components/ui/toast";
import { respondMcpElicitation } from "@/domain/chat/api/mcpInteractionApi";
import {
  createMcpElicitationInitialValue,
  readMcpElicitationSchema,
  safeMcpUrl,
  validateMcpElicitationValue,
  type McpElicitationField,
  type McpElicitationFieldError,
  type McpElicitationInteraction,
} from "@/domain/chat/model/mcpInteraction";
import { openExternalUrlInSystemBrowser } from "@/shared/desktop/openExternalUrl";

export interface McpElicitationCardProps {
  request: McpElicitationInteraction;
  /** Called after the backend accepted the answer so the host can drop the card. */
  onResolved: () => void;
}

function buildFormContent(
  fields: McpElicitationField[],
  value: Record<string, unknown>
): Record<string, unknown> {
  const content: Record<string, unknown> = {};
  for (const field of fields) {
    const raw = value[field.name];
    if (field.type === "boolean") {
      if (raw !== undefined) content[field.name] = raw === true;
      continue;
    }
    if (raw === undefined || raw === null || raw === "") continue;
    if (field.type === "number" || field.type === "integer") {
      content[field.name] = Number(raw);
    } else {
      content[field.name] = raw;
    }
  }
  return content;
}

/**
 * In-chat MCP elicitation: renders the server-requested restricted JSON Schema
 * (Form mode) or a prominent HTTPS origin confirmation (URL mode). The card
 * answers the in-flight request exactly once with accept / decline / cancel.
 */
export function McpElicitationCard({ request, onResolved }: McpElicitationCardProps) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const baseId = useId();
  const spec = useMemo(
    () => readMcpElicitationSchema(request.requestedSchema),
    [request.requestedSchema]
  );
  const [value, setValue] = useState<Record<string, unknown>>(() =>
    createMcpElicitationInitialValue(spec)
  );
  const [errors, setErrors] = useState<Record<string, McpElicitationFieldError>>({});
  const [busyAction, setBusyAction] = useState<"accept" | "decline" | "cancel" | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [opening, setOpening] = useState(false);
  const secureUrl = safeMcpUrl(request.url);
  const safePayloadOrigin = request.origin ? safeMcpUrl(request.origin) : null;
  const displayOrigin = secureUrl?.origin ?? safePayloadOrigin?.origin ?? null;
  const sourceLabel = request.serverName ?? request.serverCode;
  const busy = busyAction !== null;

  function updateField(name: string, next: unknown) {
    setValue((current) => ({ ...current, [name]: next }));
    setErrors((current) => {
      if (!(name in current)) return current;
      const nextErrors = { ...current };
      delete nextErrors[name];
      return nextErrors;
    });
  }

  async function openUrl() {
    if (!secureUrl || opening) return;
    setOpening(true);
    try {
      const opened = await openExternalUrlInSystemBrowser(secureUrl.toString());
      if (!opened) {
        toast.warning(
          t(
            "chat.mcpElicitation.popupBlocked",
            "The authorization page could not be opened. Allow popups and try again."
          )
        );
      }
    } finally {
      setOpening(false);
    }
  }

  async function respond(action: "accept" | "decline" | "cancel") {
    if (busy) return;
    setError(null);
    let content: Record<string, unknown> | undefined;
    if (action === "accept") {
      if (request.mode === "form") {
        const nextErrors = validateMcpElicitationValue(spec, value);
        if (Object.keys(nextErrors).length > 0) {
          setErrors(nextErrors);
          return;
        }
        content = buildFormContent(spec.fields, value);
      } else if (!secureUrl) {
        setError(
          t(
            "chat.mcpElicitation.invalidUrl",
            "This URL is not a valid HTTPS address and cannot be confirmed."
          )
        );
        return;
      }
    }
    setBusyAction(action);
    try {
      const response = await respondMcpElicitation(request.sessionCode, request.id, {
        action,
        ...(content ? { content } : {}),
      });
      if (action === "accept" && !response.accepted) {
        throw new Error(
          t("chat.mcpElicitation.rejected", "The MCP server rejected this response.")
        );
      }
      toast.success(
        action === "accept"
          ? t("chat.mcpElicitation.submitted", "Response sent to the MCP server")
          : action === "decline"
          ? t("chat.mcpElicitation.declinedToast", "Operation declined")
          : t("chat.mcpElicitation.cancelledToast", "Operation cancelled")
      );
      onResolved();
    } catch (reason) {
      const message =
        reason instanceof Error && reason.message
          ? reason.message
          : t("chat.mcpElicitation.failed", "The MCP response could not be sent.");
      setError(message);
      toast.error(message);
    } finally {
      setBusyAction(null);
    }
  }

  function fieldErrorText(field: McpElicitationField, code: McpElicitationFieldError) {
    switch (code) {
      case "required":
        return t("chat.mcpElicitation.errors.required", "This field is required.");
      case "number":
        return t("chat.mcpElicitation.errors.number", "Enter a number.");
      case "integer":
        return t("chat.mcpElicitation.errors.integer", "Enter a whole number.");
      case "minLength":
        return t("chat.mcpElicitation.errors.minLength", "Must be at least {{min}} characters.", {
          min: field.minLength ?? 0,
        });
      case "maxLength":
        return t("chat.mcpElicitation.errors.maxLength", "Must be at most {{max}} characters.", {
          max: field.maxLength ?? 0,
        });
      case "minimum":
        return t("chat.mcpElicitation.errors.minimum", "Must be at least {{min}}.", {
          min: field.minimum ?? 0,
        });
      case "maximum":
        return t("chat.mcpElicitation.errors.maximum", "Must be at most {{max}}.", {
          max: field.maximum ?? 0,
        });
      case "pattern":
        return t("chat.mcpElicitation.errors.pattern", "The value does not match the required format.");
      default:
        return t("chat.mcpElicitation.errors.invalid", "Invalid value.");
    }
  }

  return (
    <Card
      size="sm"
      role="region"
      aria-label={t("chat.mcpElicitation.ariaLabel", "MCP confirmation request")}
      data-theme-part="mcp-elicitation-card"
      className="mx-1 mb-2 w-[calc(100%-0.5rem)] overflow-hidden py-0"
    >
      <CardContent className="max-h-[min(60dvh,32rem)] space-y-4 overflow-y-auto p-4">
        <div className="min-w-0 space-y-1.5">
          <div className="flex flex-wrap items-center gap-2">
            <h3 className="text-sm font-semibold leading-5 text-[var(--color-on-surface)]">
              {request.mode === "url"
                ? t("chat.mcpElicitation.urlTitle", "MCP requires you to continue in the browser")
                : t("chat.mcpElicitation.title", "MCP confirmation required")}
            </h3>
            <Badge variant="outline">
              {t("chat.mcpElicitation.sourceBadge", "MCP")}
            </Badge>
            <Badge variant={request.mode === "url" ? "warning" : "info"}>
              {request.mode === "url"
                ? t("chat.mcpElicitation.modeUrl", "URL mode")
                : t("chat.mcpElicitation.modeForm", "Form mode")}
            </Badge>
          </div>
          {sourceLabel || request.toolName ? (
            <p className="break-words text-xs leading-5 text-[var(--color-on-surface-variant)]">
              {sourceLabel
                ? t("chat.mcpElicitation.source", "From MCP server {{server}}", { server: sourceLabel })
                : null}
              {sourceLabel && request.toolName ? " · " : null}
              {request.toolName
                ? t("chat.mcpElicitation.tool", "Tool: {{tool}}", { tool: request.toolName })
                : null}
            </p>
          ) : null}
          {request.message ? (
            <p className="whitespace-pre-wrap break-words text-sm leading-6 text-[var(--color-on-surface)]">
              {request.message}
            </p>
          ) : null}
        </div>

        {request.mode === "url" ? (
          <div className="space-y-2 rounded-lg border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] p-3">
            <p className="text-xs font-medium uppercase tracking-[0.04em] text-[var(--color-on-surface-variant)]">
              {t("chat.mcpElicitation.targetOrigin", "Target origin")}
            </p>
            <p className="break-all font-mono text-sm font-semibold text-[var(--color-on-surface)]">
              {displayOrigin ?? t("chat.mcpElicitation.originUnavailable", "No valid HTTPS origin")}
            </p>
            {request.url ? (
              <p className="break-all font-mono text-xs leading-5 text-[var(--color-on-surface-variant)]">
                {request.url}
              </p>
            ) : null}
            <p className="text-xs leading-5 text-[var(--color-on-surface-variant)]">
              {t(
                "chat.mcpElicitation.originWarning",
                "Only continue if this origin is the service you expect. Never enter credentials on any other address."
              )}
            </p>
            {!secureUrl ? (
              <p role="alert" className="text-xs leading-5 text-[var(--color-error)]">
                {t(
                  "chat.mcpElicitation.invalidUrl",
                  "This URL is not a valid HTTPS address and cannot be confirmed."
                )}
              </p>
            ) : (
              <div className="flex flex-wrap items-center gap-2 pt-1">
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={opening || busy}
                  aria-busy={opening}
                  onClick={() => { void openUrl(); }}
                >
                  {t("chat.mcpElicitation.openUrl", "Open in browser")}
                </Button>
                <span className="text-xs text-[var(--color-on-surface-variant)]">
                  {t(
                    "chat.mcpElicitation.urlHint",
                    "Finish the flow in the browser, then return and confirm completion."
                  )}
                </span>
              </div>
            )}
          </div>
        ) : spec.fields.length > 0 ? (
          <div className="grid gap-4 sm:grid-cols-2">
            {spec.fields.map((field) => {
              const fieldId = `${baseId}-${field.name}`;
              const descriptionId = field.description ? `${fieldId}-description` : undefined;
              const errorId = errors[field.name] ? `${fieldId}-error` : undefined;
              const describedBy = [descriptionId, errorId].filter(Boolean).join(" ") || undefined;
              const errorCode = errors[field.name];
              return (
                <div key={field.name} className="min-w-0 space-y-1.5">
                  <div className="flex items-center gap-1">
                    <Label htmlFor={fieldId} className="break-words text-sm font-medium">
                      {field.title}
                    </Label>
                    {field.required ? (
                      <span aria-hidden="true" className="text-destructive-foreground">*</span>
                    ) : null}
                  </div>
                  {field.description ? (
                    <p id={descriptionId} className="text-xs leading-5 text-[var(--color-on-surface-variant)]">
                      {field.description}
                    </p>
                  ) : null}
                  {field.type === "enum" ? (
                    <SelectField
                      id={fieldId}
                      field={field}
                      value={value[field.name]}
                      describedBy={describedBy}
                      invalid={Boolean(errorCode)}
                      disabled={busy}
                      onChange={(next) => updateField(field.name, next)}
                    />
                  ) : field.type === "boolean" ? (
                    <div className="flex items-center gap-2 pt-0.5">
                      <Switch
                        id={fieldId}
                        aria-describedby={describedBy}
                        aria-invalid={Boolean(errorCode) || undefined}
                        checked={value[field.name] === true}
                        disabled={busy}
                        onCheckedChange={(checked) => updateField(field.name, checked)}
                      />
                      <span className="text-xs text-[var(--color-on-surface-variant)]">
                        {t("chat.mcpElicitation.booleanHint", "Toggle to confirm")}
                      </span>
                    </div>
                  ) : (
                    <TextInput
                      id={fieldId}
                      aria-label={field.title}
                      aria-describedby={describedBy}
                      aria-invalid={Boolean(errorCode)}
                      disabled={busy}
                      type={
                        field.type === "number" || field.type === "integer"
                          ? "number"
                          : field.format === "email"
                          ? "email"
                          : field.format === "uri"
                          ? "url"
                          : "text"
                      }
                      inputMode={
                        field.type === "number" || field.type === "integer"
                          ? "decimal"
                          : undefined
                      }
                      step={
                        field.type === "integer"
                          ? 1
                          : field.type === "number"
                          ? "any"
                          : undefined
                      }
                      min={field.minimum}
                      max={field.maximum}
                      minLength={field.minLength}
                      maxLength={field.maxLength}
                      value={value[field.name] === undefined ? "" : String(value[field.name])}
                      onChange={(event) =>
                        updateField(field.name, event.target.value === "" ? undefined : event.target.value)
                      }
                    />
                  )}
                  {errorCode ? (
                    <p id={errorId} role="alert" className="text-xs leading-5 text-[var(--color-error)]">
                      {fieldErrorText(field, errorCode)}
                    </p>
                  ) : null}
                </div>
              );
            })}
          </div>
        ) : spec.unsupported.length === 0 ? (
          <p className="text-sm leading-6 text-[var(--color-on-surface-variant)]">
            {t(
              "chat.mcpElicitation.noFields",
              "This confirmation has no additional fields. Confirm to continue or decline the operation."
            )}
          </p>
        ) : null}

        {spec.unsupported.length > 0 ? (
          <p role="status" className="break-words text-xs leading-5 text-[var(--color-warning)]">
            {t(
              "chat.mcpElicitation.unsupported",
              "Some fields are not supported by this form and are left to the MCP server: {{fields}}",
              { fields: spec.unsupported.join(", ") }
            )}
          </p>
        ) : null}

        {error ? (
          <p role="alert" className="flex items-start gap-1.5 break-words text-xs leading-5 text-[var(--color-error)]">
            <CircleAlert aria-hidden="true" className="mt-0.5 size-4 shrink-0" />
            {error}
          </p>
        ) : null}

        <div className="flex flex-wrap items-center justify-end gap-2">
          <Button
            type="button"
            variant="ghost"
            size="sm"
            disabled={busy}
            onClick={() => { void respond("cancel"); }}
          >
            {t("chat.mcpElicitation.cancel", "Cancel")}
          </Button>
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={busy}
            onClick={() => { void respond("decline"); }}
          >
            {t("chat.mcpElicitation.decline", "Decline")}
          </Button>
          <Button
            type="button"
            size="sm"
            disabled={busy || (request.mode === "url" && !secureUrl)}
            aria-busy={busyAction === "accept"}
            onClick={() => { void respond("accept"); }}
          >
            {busyAction === "accept"
              ? t("chat.mcpElicitation.submitting", "Submitting...")
              : request.mode === "url"
              ? t("chat.mcpElicitation.complete", "I have completed it")
              : t("chat.mcpElicitation.confirm", "Confirm and submit")}
          </Button>
        </div>
      </CardContent>
    </Card>
  );
}

function SelectField({
  id,
  field,
  value,
  describedBy,
  invalid,
  disabled,
  onChange,
}: {
  id: string;
  field: McpElicitationField;
  value: unknown;
  describedBy?: string;
  invalid: boolean;
  disabled: boolean;
  onChange: (value: unknown) => void;
}) {
  const { t } = useTranslation("pages");
  const options = field.enumValues ?? [];
  const selectedIndex = options.findIndex((option) => option === value);
  return (
    <div className="min-w-0">
      <SelectInputWithAria
        id={id}
        ariaLabel={field.title}
        describedBy={describedBy}
        invalid={invalid}
        disabled={disabled}
        value={selectedIndex >= 0 ? String(selectedIndex) : ""}
        onChange={(next) => onChange(options[Number(next)])}
        placeholder={t("chat.mcpElicitation.selectPlaceholder", "Select an option")}
      >
        {options.map((option, index) => (
          <SelectItem key={`${field.name}-${index}`} value={String(index)}>
            {typeof option === "string" ? option : JSON.stringify(option)}
          </SelectItem>
        ))}
      </SelectInputWithAria>
    </div>
  );
}

function SelectInputWithAria({
  id,
  ariaLabel,
  describedBy,
  invalid,
  disabled,
  value,
  onChange,
  placeholder,
  children,
}: {
  id: string;
  ariaLabel: string;
  describedBy?: string;
  invalid: boolean;
  disabled: boolean;
  value: string;
  onChange: (value: string) => void;
  placeholder: string;
  children: ReactNode;
}) {
  return (
    <SelectInput
      id={id}
      aria-label={ariaLabel}
      aria-describedby={describedBy}
      aria-invalid={invalid || undefined}
      disabled={disabled}
      value={value}
      placeholder={placeholder}
      onValueChange={(next) => onChange(String(next ?? ""))}
    >
      {children}
    </SelectInput>
  );
}
