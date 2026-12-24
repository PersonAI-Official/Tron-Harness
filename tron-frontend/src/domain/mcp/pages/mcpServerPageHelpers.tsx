import { useEffect, useMemo, useState } from "react";
import { Trash2 } from "lucide-react";
import { useTranslation } from "react-i18next";

import { listProviders } from "@/domain/settings/api/externalAccountApi";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import type {
  McpAuthPayload,
  McpAuthKind,
  McpElicitationMode,
  McpServerTransportKind,
  PlatformMcpServerDefinitionPayload,
  PlatformMcpServerPayload,
  PlatformMcpServerRecord,
} from "@/domain/mcp/model";
import { Field, SelectInput, TextArea, TextInput } from "@/components/forms";
import { InfoTooltip } from "@/components/info-tooltip";
import { Button } from "@/components/ui/button";
import { SegmentedTabs } from "@/components/inspector";
import { SelectItem } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { McpOAuthPanel } from "../components/McpOAuthPanel";

export interface KeyValueRow {
  key: string;
  value: string;
}

export interface StringRow {
  value: string;
}

export interface PlatformMcpServerFormState {
  transportKind: McpServerTransportKind;
  serverCode: string;
  name: string;
  description: string;
  url: string;
  authKind: McpAuthKind;
  authTokenRef: string;
  authAccountKind: string;
  authScopes: string;
  /** Caller-owned auth payload fields not edited by the form (e.g. OAuth client preconfiguration). */
  authPayloadExtra: Record<string, unknown>;
  headers: KeyValueRow[];
  headersVariableRefs: KeyValueRow[];
  command: string;
  args: StringRow[];
  envVariableRefs: KeyValueRow[];
  envPassthroughRefs: StringRow[];
  workingDirectory: string;
  fallbackUrl: string;
  elicitationMode: McpElicitationMode;
  skillsEnabled: boolean;
}

const TRANSPORT_TABS = [
  { label: "Streamable HTTP", value: "streamable_http" },
  { label: "STDIO", value: "stdio" },
] as const;

export function emptyPlatformMcpServerForm(transportKind: McpServerTransportKind = "streamable_http"): PlatformMcpServerFormState {
  return {
    transportKind,
    serverCode: "",
    name: "",
    description: "",
    url: "",
    authKind: "none",
    authTokenRef: "",
    authAccountKind: "",
    authScopes: "",
    authPayloadExtra: {},
    headers: [{ key: "", value: "" }],
    headersVariableRefs: [{ key: "", value: "" }],
    command: "",
    args: [{ value: "" }],
    envVariableRefs: [{ key: "", value: "" }],
    envPassthroughRefs: [{ value: "" }],
    workingDirectory: "",
    fallbackUrl: "",
    elicitationMode: "auto",
    skillsEnabled: true,
  };
}

export function platformMcpServerFormFromRecord(record: PlatformMcpServerRecord): PlatformMcpServerFormState {
  return {
    transportKind: record.transportKind,
    serverCode: record.serverCode,
    name: record.name,
    description: record.description,
    url: record.url,
    authKind: record.authKind,
    authTokenRef: record.authPayload?.tokenRef ?? "",
    authAccountKind: record.authPayload?.accountKind ?? "",
    authScopes: (record.authPayload?.scopes ?? []).join("\n"),
    authPayloadExtra: readAuthPayloadExtra(record.authPayload),
    headers: mapObjectToKeyValueRows(record.headers),
    headersVariableRefs: mapObjectToKeyValueRows(record.headersVariableRefs),
    command: record.command,
    args: mapListToRows(record.args),
    envVariableRefs: mapObjectToKeyValueRows(record.envVariableRefs),
    envPassthroughRefs: mapListToRows(record.envPassthroughRefs),
    workingDirectory: record.workingDirectory ?? "",
    fallbackUrl: record.fallbackUrl ?? "",
    elicitationMode: record.elicitationMode,
    skillsEnabled: record.skillsEnabled,
  };
}

export function cloneFormForTransport(
  form: PlatformMcpServerFormState,
  transportKind: McpServerTransportKind,
): PlatformMcpServerFormState {
  if (transportKind === form.transportKind) {
    return form;
  }

  return transportKind === "streamable_http"
    ? {
      ...form,
      transportKind,
      url: form.url,
      authKind: "none",
      authTokenRef: "",
      authAccountKind: "",
      authScopes: "",
      authPayloadExtra: {},
      headers: ensureNonEmptyKeyValueRows(form.headers),
      headersVariableRefs: ensureNonEmptyKeyValueRows(form.headersVariableRefs),
      command: "",
      args: [{ value: "" }],
      envVariableRefs: [{ key: "", value: "" }],
      envPassthroughRefs: [{ value: "" }],
      workingDirectory: "",
    }
    : {
      ...form,
      transportKind,
      url: "",
      authKind: "none",
      authTokenRef: "",
      authAccountKind: "",
      authScopes: "",
      authPayloadExtra: {},
      headers: [{ key: "", value: "" }],
      headersVariableRefs: [{ key: "", value: "" }],
      command: form.command,
      args: ensureNonEmptyStringRows(form.args),
      envVariableRefs: ensureNonEmptyKeyValueRows(form.envVariableRefs),
      envPassthroughRefs: ensureNonEmptyStringRows(form.envPassthroughRefs),
      workingDirectory: form.workingDirectory,
      fallbackUrl: "",
    };
}

export function platformMcpServerCreatePayload(form: PlatformMcpServerFormState): PlatformMcpServerPayload {
  return {
    serverCode: form.serverCode.trim(),
    ...platformMcpServerDefinitionPayload(form),
  };
}

export function platformMcpServerDefinitionPayload(form: PlatformMcpServerFormState): PlatformMcpServerDefinitionPayload {
  return {
    name: form.name.trim(),
    description: normalizeDescription(form.description),
    transportKind: form.transportKind,
    url: form.transportKind === "streamable_http" ? form.url.trim() : "",
    authKind: form.transportKind === "streamable_http" ? form.authKind : "none",
    authPayload: resolveAuthPayload(form),
    headers: form.transportKind === "streamable_http" ? keyValueRowsToMap(form.headers) : {},
    headersVariableRefs: form.transportKind === "streamable_http" ? keyValueRowsToMap(form.headersVariableRefs) : {},
    command: form.transportKind === "stdio" ? form.command.trim() : "",
    args: form.transportKind === "stdio" ? stringRowsToList(form.args) : [],
    envVariableRefs: form.transportKind === "stdio" ? keyValueRowsToMap(form.envVariableRefs) : {},
    envPassthroughRefs: form.transportKind === "stdio" ? stringRowsToList(form.envPassthroughRefs) : [],
    workingDirectory: form.transportKind === "stdio" ? form.workingDirectory.trim() : "",
    fallbackUrl: form.transportKind === "streamable_http" ? form.fallbackUrl.trim() || null : null,
    elicitationMode: form.elicitationMode,
    skillsEnabled: form.skillsEnabled,
  };
}

export function validatePlatformMcpServerForm(
  form: PlatformMcpServerFormState,
  options: { keyEditable: boolean },
) {
  if (options.keyEditable && !form.serverCode.trim()) {
    return "Server code is required";
  }

  if (!form.name.trim()) {
    return "Name is required";
  }

  if (form.transportKind === "streamable_http") {
    if (!form.url.trim()) {
      return "URL is required";
    }
    if (form.authKind === "bearer_static" && !form.authTokenRef.trim()) {
      return "Bearer token variable ref is required";
    }
    if (form.authKind === "external_account" && !form.authAccountKind.trim()) {
      return "External account kind is required";
    }
    if (form.fallbackUrl.trim() && !isAbsoluteHttpUrl(form.fallbackUrl.trim())) {
      return "Fallback URL must be an absolute http(s) URL";
    }
  } else if (!form.command.trim()) {
    return "Command is required";
  }

  return null;
}

export function formatPlatformMcpTransportLabel(transportKind: McpServerTransportKind) {
  return transportKind === "stdio" ? "STDIO" : "Streamable HTTP";
}

export function formatPlatformMcpEndpoint(record: PlatformMcpServerRecord) {
  if (record.transportKind === "stdio") {
    const args = record.args.length ? ` ${record.args.join(" ")}` : "";
    return `${record.command}${args}`.trim() || "STDIO";
  }
  return record.url;
}

export function platformMcpServerStateTone(status: PlatformMcpServerRecord["lastHealthStatus"]) {
  switch (status) {
    case "HEALTHY":
      return "success" as const;
    case "UNHEALTHY":
      return "warning" as const;
    default:
      return "info" as const;
  }
}

export function platformMcpServerEnabledTone(enabled: boolean) {
  return enabled ? "success" as const : "info" as const;
}

export function platformMcpServerTransportTabsValue(transportKind: McpServerTransportKind) {
  return transportKind;
}

export function PlatformMcpServerFormFields({
  form,
  keyEditable,
  onChange,
  record,
  oauthBusy = false,
  oauthWaiting = false,
  onAuthorizeOAuth,
  onDisconnectOAuth,
}: {
  form: PlatformMcpServerFormState;
  keyEditable: boolean;
  onChange: (next: PlatformMcpServerFormState) => void;
  record?: PlatformMcpServerRecord | null;
  oauthBusy?: boolean;
  oauthWaiting?: boolean;
  onAuthorizeOAuth?: () => void;
  onDisconnectOAuth?: () => void;
}) {
  const { t } = useTranslation(["pages"]);
  const [accountKinds, setAccountKinds] = useState<string[]>([]);
  useEffect(() => {
    if (getServiceDataSource("mcp") !== "api") return;
    let active = true;
    void listProviders()
      .then((providers) => {
        if (!active) return;
        setAccountKinds(
          Array.from(
            new Set(
              providers
                .map((provider) => provider.accountKind?.trim())
                .filter((kind): kind is string => Boolean(kind))
            )
          ).sort()
        );
      })
      .catch(() => {
        // Fall back to the free-text account kind field when providers are unavailable.
      });
    return () => {
      active = false;
    };
  }, []);
  const accountKindOptions = useMemo(() => {
    const kinds = new Set(accountKinds);
    const current = form.authAccountKind.trim();
    if (current) kinds.add(current);
    return Array.from(kinds);
  }, [accountKinds, form.authAccountKind]);
  function updateForm(next: Partial<PlatformMcpServerFormState>) {
    onChange({ ...form, ...next });
  }

  function updateTransportKind(transportKind: McpServerTransportKind) {
    onChange(cloneFormForTransport(form, transportKind));
  }

  return (
    <div className="space-y-6">
      <Field label={t("pages:mcp.form.transport", "Transport")}>
        <SegmentedTabs
          value={platformMcpServerTransportTabsValue(form.transportKind)}
          onValueChange={(value) => updateTransportKind(value as McpServerTransportKind)}
          items={TRANSPORT_TABS}
        />
      </Field>

      <div className="grid gap-5 md:grid-cols-2">
        <Field
          label={t("pages:mcp.form.serverCode", "Server Code")}
          hint={keyEditable
            ? t("pages:mcp.form.serverCodeHint", "Lowercase letters, digits, underscore, and hyphen only.")
            : t("pages:mcp.form.serverCodeImmutable", "Server code is immutable after creation.")}
        >
          <TextInput
            aria-label="Platform MCP server code"
            disabled={!keyEditable}
            value={form.serverCode}
            onChange={(event) => updateForm({ serverCode: event.target.value })}
          />
        </Field>
        <Field label={t("pages:mcp.form.name", "Name")} hint={t("pages:mcp.form.nameHint", "Human-readable name shown in registry lists.")}>
          <TextInput
            aria-label="Platform MCP server name"
            value={form.name}
            onChange={(event) => updateForm({ name: event.target.value })}
          />
        </Field>
      </div>

      <Field label={t("pages:mcp.form.description", "Description")} hint={t("pages:mcp.form.descriptionHint", "Optional operator-facing description.")}>
        <TextArea
          aria-label="Platform MCP server description"
          value={form.description}
          onChange={(event) => updateForm({ description: event.target.value })}
        />
      </Field>

      {form.transportKind === "streamable_http" ? (
        <div className="space-y-5">
          <div className="grid gap-5 md:grid-cols-2">
            <Field label={t("pages:mcp.form.url", "URL")} hint={t("pages:mcp.form.urlHint", "Streamable HTTP endpoint, for example https://example.com/mcp.")}>
              <TextInput
                aria-label="Platform MCP server URL"
                value={form.url}
                onChange={(event) => updateForm({ url: event.target.value })}
              />
            </Field>
            <Field label={t("pages:mcp.form.authKind", "Auth Kind")} hint={t("pages:mcp.form.authKindHint", "Choose none, a static bearer token from Variable Management, an external account binding, or MCP OAuth 2.1 discovery.")}>
              <SelectInput
                aria-label="Platform MCP auth kind"
                value={form.authKind}
                onValueChange={(event) => {
                  const authKind = event as McpAuthKind;
                  onChange({
                    ...form,
                    authKind,
                    authTokenRef: authKind === "bearer_static" ? form.authTokenRef : "",
                    authPayloadExtra: {},
                  });
                }}
              >
                <SelectItem value="none">{t("pages:mcp.form.none", "None")}</SelectItem>
                <SelectItem value="bearer_static">{t("pages:mcp.form.authKinds.bearer_static", "Static Bearer")}</SelectItem>
                <SelectItem value="external_account">{t("pages:mcp.form.authKinds.external_account", "Bind external account")}</SelectItem>
                <SelectItem value="mcp_oauth">{t("pages:mcp.form.authKinds.mcp_oauth", "MCP OAuth 2.1 discovery")}</SelectItem>
              </SelectInput>
            </Field>
          </div>

          {form.authKind === "bearer_static" ? (
            <Field
              label={t("pages:mcp.form.tokenRef", "Bearer token variable ref")}
              hint={t("pages:mcp.form.tokenRefHint", "Enter a Variable Management reference in {{var-name}} form, such as {{MCP_TOKEN}}.")}
            >
              <TextInput
                aria-label="Bearer token variable ref"
                value={form.authTokenRef}
                onChange={(event) => updateForm({ authTokenRef: event.target.value })}
              />
            </Field>
          ) : null}

          {form.authKind === "external_account" ? (
            <>
              <Field
                label={t("pages:mcp.form.accountKind", "External account kind")}
                hint={t("pages:mcp.form.accountKindHint", "The account kind declared by the provider pack, for example google.workspace.")}
              >
                {accountKindOptions.length > 0 ? (
                  <SelectInput
                    aria-label="External account kind"
                    placeholder={t("pages:mcp.form.accountKindPlaceholder", "Select an account kind")}
                    value={form.authAccountKind}
                    onValueChange={(value) => updateForm({ authAccountKind: String(value ?? "") })}
                  >
                    {accountKindOptions.map((kind) => (
                      <SelectItem key={kind} value={kind}>{kind}</SelectItem>
                    ))}
                  </SelectInput>
                ) : (
                  <TextInput
                    aria-label="External account kind"
                    placeholder="google.workspace"
                    value={form.authAccountKind}
                    onChange={(event) => updateForm({ authAccountKind: event.target.value })}
                  />
                )}
              </Field>
              <Field
                label={t("pages:mcp.form.authScopes", "Requested scopes")}
                hint={t("pages:mcp.form.authScopesHint", "Optional. One scope per line or separated by commas.")}
              >
                <TextArea
                  aria-label="External account scopes"
                  rows={3}
                  value={form.authScopes}
                  onChange={(event) => updateForm({ authScopes: event.target.value })}
                />
              </Field>
            </>
          ) : null}

          {form.authKind === "mcp_oauth" ? (
            <div className="space-y-4">
              <McpOAuthPanel
                serverCode={record?.serverCode ?? null}
                authorized={record?.oauthAuthorized === true}
                status={record?.oauthStatus ?? null}
                busy={oauthBusy}
                waiting={oauthWaiting}
                onAuthorize={onAuthorizeOAuth}
                onDisconnect={onDisconnectOAuth}
              />
              <Field
                label={t("pages:mcp.form.authScopes", "Requested scopes")}
                hint={t("pages:mcp.form.mcpOAuthScopesHint", "Optional. Left empty, the server's advertised scopes are requested during discovery.")}
              >
                <TextArea
                  aria-label="MCP OAuth scopes"
                  rows={2}
                  value={form.authScopes}
                  onChange={(event) => updateForm({ authScopes: event.target.value })}
                />
              </Field>
            </div>
          ) : null}

          <div className="grid gap-5 md:grid-cols-2">
            <Field
              label={t("pages:mcp.form.fallbackUrl", "Fallback URL")}
              hint={t("pages:mcp.form.fallbackUrlHint", "Optional URL used by non-interactive runs when elicitation is disabled or falls back on headless.")}
            >
              <TextInput
                aria-label="Platform MCP fallback URL"
                placeholder="https://example.com/mcp/v1self"
                value={form.fallbackUrl}
                onChange={(event) => updateForm({ fallbackUrl: event.target.value })}
              />
            </Field>
            <Field
              label={t("pages:mcp.form.elicitationMode", "Elicitation mode")}
              hint={t("pages:mcp.form.elicitationModeHint", "Auto keeps interactive confirmation on interactive runs; fallback on headless switches to the fallback URL for unattended runs.")}
            >
              <SelectInput
                aria-label="Platform MCP elicitation mode"
                value={form.elicitationMode}
                onValueChange={(event) => updateForm({ elicitationMode: event as McpElicitationMode })}
              >
                <SelectItem value="auto">{t("pages:mcp.form.elicitationModes.auto", "Auto")}</SelectItem>
                <SelectItem value="disabled">{t("pages:mcp.form.elicitationModes.disabled", "Disabled")}</SelectItem>
                <SelectItem value="fallback_on_headless">{t("pages:mcp.form.elicitationModes.fallback_on_headless", "Fallback on headless")}</SelectItem>
              </SelectInput>
            </Field>
          </div>

          <div className="flex items-start justify-between gap-4 rounded-lg border border-[var(--color-outline-variant)] px-3 py-3">
            <div className="min-w-0">
              <label htmlFor="mcp-skills-enabled" className="text-sm font-medium text-[var(--color-on-surface)]">
                {t("pages:mcp.form.skillsEnabled", "Load Skills offered by this MCP server")}
              </label>
              <p className="mt-1 text-xs leading-5 text-[var(--color-on-surface-variant)]">
                {t("pages:mcp.form.skillsEnabledHint", "Default on. Skills are namespaced under mcp.<serverCode>.<skill> and loaded on demand for the run.")}
              </p>
            </div>
            <Switch
              id="mcp-skills-enabled"
              aria-label={t("pages:mcp.form.skillsEnabled", "Load Skills offered by this MCP server")}
              checked={form.skillsEnabled}
              onCheckedChange={(checked) => updateForm({ skillsEnabled: checked })}
            />
          </div>

          <KeyValueListSection
            label={t("pages:mcp.form.headers", "Headers")}
            addLabel="header"
            hint="Value can be a static string. If it should come from Variable Management, use {{var-name}}."
            rows={form.headers}
            onChange={(rows) => updateForm({ headers: rows })}
          />

          <KeyValueListSection
            label={t("pages:mcp.form.headerRefs", "Header variable refs")}
            addLabel="header ref"
            hint="Use {{var-name}} in the Value field so the header value resolves from Variable Management at runtime."
            rows={form.headersVariableRefs}
            onChange={(rows) => updateForm({ headersVariableRefs: rows })}
          />
        </div>
      ) : (
        <div className="space-y-5">
          <Field label={t("pages:mcp.form.command", "Command")} hint={t("pages:mcp.form.commandHint", "Command used to launch the stdio MCP server.")}>
            <TextInput
              aria-label="Platform MCP stdio command"
              value={form.command}
              onChange={(event) => updateForm({ command: event.target.value })}
            />
          </Field>

          <StringListSection
            label={t("pages:mcp.form.arguments", "Arguments")}
            addLabel="argument"
            hint="Enter one argument per row. Do not paste the full command line into a single row."
            placeholder="Argument"
            rows={form.args}
            onChange={(rows) => updateForm({ args: rows })}
          />

          <KeyValueListSection
            label={t("pages:mcp.form.environment", "Environment variables")}
            addLabel="environment variable"
            hint="Use {{var-name}} in the Value field so the env value resolves from Variable Management at runtime."
            rows={form.envVariableRefs}
            onChange={(rows) => updateForm({ envVariableRefs: rows })}
          />

          <StringListSection
            label={t("pages:mcp.form.passthrough", "Environment variable passthrough")}
            addLabel="passthrough variable"
            hint="These environment variables are forwarded from the current process."
            rows={form.envPassthroughRefs}
            onChange={(rows) => updateForm({ envPassthroughRefs: rows })}
          />

          <Field label={t("pages:mcp.form.workingDirectory", "Working directory")} hint={t("pages:mcp.form.workingDirectoryHint", "Optional working directory for the spawned stdio process.")}>
            <TextInput
              aria-label="Platform MCP working directory"
              value={form.workingDirectory}
              onChange={(event) => updateForm({ workingDirectory: event.target.value })}
            />
          </Field>
        </div>
      )}
    </div>
  );
}

function KeyValueListSection({
  addLabel,
  hint,
  label,
  rows,
  onChange,
}: {
  addLabel: string;
  hint: string;
  label: string;
  rows: KeyValueRow[];
  onChange: (rows: KeyValueRow[]) => void;
}) {
  const { t } = useTranslation(["pages"]);
  return (
    <div className="grid gap-[12px]">
      <div className="flex items-center gap-1.5">
        <p className="text-[11px] font-semibold uppercase tracking-[0.05em] text-[var(--color-on-surface-variant)]">{label}</p>
        <InfoTooltip ariaLabel={`${label} help`}>
          <p>{hint}</p>
        </InfoTooltip>
      </div>
      <div className="space-y-2">
        {rows.map((row, index) => (
          <div key={`${label}-${index}`} className="grid gap-[12px] md:grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto]">
            <TextInput
              aria-label={`${label} key ${index + 1}`}
              placeholder={t("pages:mcp.form.key", "Key")}
              value={row.key}
              onChange={(event) => onChange(rows.map((item, rowIndex) => (
                rowIndex === index ? { ...item, key: event.target.value } : item
              )))}
            />
            <TextInput
              aria-label={`${label} value ${index + 1}`}
              placeholder={t("pages:mcp.form.value", "Value")}
              value={row.value}
              onChange={(event) => onChange(rows.map((item, rowIndex) => (
                rowIndex === index ? { ...item, value: event.target.value } : item
              )))}
            />
            <Button
              size="icon"
              variant="ghost"
              aria-label={`Remove ${label.toLowerCase()} row ${index + 1}`}
              onClick={() => onChange(rows.length > 1 ? rows.filter((_, rowIndex) => rowIndex !== index) : [{ key: "", value: "" }])}
            >
              <Trash2 size={16} aria-hidden="true" />
            </Button>
          </div>
        ))}
      </div>
      <Button
        variant="secondary"
        onClick={() => onChange([...rows, { key: "", value: "" }])}
      >

        {t("pages:mcp.form.add", "Add {{label}}", { label: addLabel })}
      </Button>
    </div>
  );
}

function StringListSection({
  addLabel,
  hint,
  label,
  placeholder = "Value",
  rows,
  onChange,
}: {
  addLabel: string;
  hint: string;
  label: string;
  placeholder?: string;
  rows: StringRow[];
  onChange: (rows: StringRow[]) => void;
}) {
  const { t } = useTranslation(["pages"]);
  return (
    <div className="grid gap-[12px]">
      <div className="flex items-center gap-1.5">
        <p className="text-[11px] font-semibold uppercase tracking-[0.05em] text-[var(--color-on-surface-variant)]">{label}</p>
        <InfoTooltip ariaLabel={`${label} help`}>
          <p>{hint}</p>
        </InfoTooltip>
      </div>
      <div className="space-y-2">
        {rows.map((row, index) => (
          <div key={`${label}-${index}`} className="grid gap-[12px] md:grid-cols-[minmax(0,1fr)_auto]">
            <TextInput
              aria-label={`${label} item ${index + 1}`}
              placeholder={placeholder === "Value" ? t("pages:mcp.form.value", "Value") : placeholder}
              value={row.value}
              onChange={(event) => onChange(rows.map((item, rowIndex) => (
                rowIndex === index ? { ...item, value: event.target.value } : item
              )))}
            />
            <Button
              size="icon"
              variant="ghost"
              aria-label={`Remove ${label.toLowerCase()} item ${index + 1}`}
              onClick={() => onChange(rows.length > 1 ? rows.filter((_, rowIndex) => rowIndex !== index) : [{ value: "" }])}
            >
              <Trash2 size={16} aria-hidden="true" />
            </Button>
          </div>
        ))}
      </div>
      <Button variant="secondary" onClick={() => onChange([...rows, { value: "" }])}>

        {t("pages:mcp.form.add", "Add {{label}}", { label: addLabel })}
      </Button>
    </div>
  );
}

function ensureNonEmptyKeyValueRows(rows: KeyValueRow[]) {
  return rows.length > 0 ? rows : [{ key: "", value: "" }];
}

function ensureNonEmptyStringRows(rows: StringRow[]) {
  return rows.length > 0 ? rows : [{ value: "" }];
}

function mapObjectToKeyValueRows(values: Record<string, string>): KeyValueRow[] {
  const rows = Object.entries(values).map(([key, value]) => ({
    key,
    value,
  }));
  return rows.length > 0 ? rows : [{ key: "", value: "" }];
}

function mapListToRows(values: string[]): StringRow[] {
  const rows = values.map((value) => ({ value }));
  return rows.length > 0 ? rows : [{ value: "" }];
}

function keyValueRowsToMap(rows: KeyValueRow[]) {
  return Object.fromEntries(
    rows
      .map((row) => [row.key.trim(), row.value.trim()] as const)
      .filter(([key, value]) => key.length > 0 && value.length > 0),
  );
}

function stringRowsToList(rows: StringRow[]) {
  return rows
    .map((row) => row.value.trim())
    .filter((value, index, values) => value.length > 0 && values.indexOf(value) === index);
}

function resolveAuthPayload(form: PlatformMcpServerFormState) {
  if (form.transportKind !== "streamable_http") {
    return null;
  }

  const extra = form.authPayloadExtra;
  switch (form.authKind) {
    case "bearer_static": {
      const tokenRef = form.authTokenRef.trim();
      return tokenRef ? { ...extra, tokenRef } : null;
    }
    case "external_account": {
      const accountKind = form.authAccountKind.trim();
      const scopes = parseScopeList(form.authScopes);
      return accountKind
        ? { ...extra, accountKind, ...(scopes.length > 0 ? { scopes } : {}) }
        : null;
    }
    case "mcp_oauth": {
      const scopes = parseScopeList(form.authScopes);
      return { ...extra, ...(scopes.length > 0 ? { scopes } : {}) };
    }
    default:
      return null;
  }
}

function readAuthPayloadExtra(value: McpAuthPayload | null | undefined): Record<string, unknown> {
  if (!value) return {};
  const { tokenRef, accountKind, scopes, oauth, ...rest } = value;
  void tokenRef;
  void accountKind;
  void scopes;
  void oauth;
  return rest;
}

function normalizeDescription(value: string) {
  return value.trim();
}

export function parseScopeList(value: string) {
  return Array.from(
    new Set(
      value
        .split(/[\s,]+/)
        .map((scope) => scope.trim())
        .filter((scope) => scope.length > 0),
    ),
  );
}

function isAbsoluteHttpUrl(value: string) {
  try {
    const url = new URL(value);
    return url.protocol === "https:" || url.protocol === "http:";
  } catch {
    return false;
  }
}
