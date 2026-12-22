import type { TFunction } from "i18next";
import { useEffect, useId, useRef, useState } from "react";
import { useTranslation } from "react-i18next";

import { SelectInput, TextArea, TextInput } from "@/components/forms";
import { Button } from "@/components/ui/button";
import { SelectItem } from "@/components/ui/select";
import { Switch } from "@/components/ui/switch";
import { cn } from "@/shared/lib/utils";

type JsonObject = Record<string, unknown>;

export interface SchemaValidationIssue {
  path: string;
  code: "required" | "type" | "enum" | "minLength" | "maxLength" | "minimum" | "maximum" | "pattern";
  params?: Record<string, string | number>;
}

export interface SchemaValidationOptions {
  configuredSecretPaths?: readonly string[];
}

export function isJsonObject(value: unknown): value is JsonObject {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function cloneJsonValue<T>(value: T): T {
  if (value === undefined) return value;
  if (typeof structuredClone === "function") {
    try {
      return structuredClone(value);
    } catch {
      // Fall through to the JSON copy for values structuredClone cannot handle.
    }
  }
  try {
    return JSON.parse(JSON.stringify(value)) as T;
  } catch {
    return value;
  }
}

export function jsonValuesEqual(left: unknown, right: unknown): boolean {
  if (left === right) return true;
  if (typeof left === "number" && typeof right === "number" && Number.isNaN(left) && Number.isNaN(right)) return true;
  if (Array.isArray(left) || Array.isArray(right)) {
    if (!Array.isArray(left) || !Array.isArray(right) || left.length !== right.length) return false;
    return left.every((item, index) => jsonValuesEqual(item, right[index]));
  }
  if (isJsonObject(left) && isJsonObject(right)) {
    const leftKeys = Object.keys(left).filter((key) => left[key] !== undefined);
    const rightKeys = Object.keys(right).filter((key) => right[key] !== undefined);
    if (leftKeys.length !== rightKeys.length) return false;
    return leftKeys.every((key) => Object.hasOwn(right, key) && jsonValuesEqual(left[key], right[key]));
  }
  return false;
}

function schemaTypeList(schema: JsonObject): string[] {
  if (typeof schema.type === "string") return [schema.type];
  if (Array.isArray(schema.type)) return schema.type.filter((entry): entry is string => typeof entry === "string");
  if (isJsonObject(schema.properties)) return ["object"];
  if (schema.items !== undefined) return ["array"];
  if (Array.isArray(schema.enum)) return ["string"];
  return [];
}

function primarySchemaType(schema: JsonObject): string | undefined {
  return schemaTypeList(schema).find((type) => type !== "null");
}

function matchesSchemaType(value: unknown, type: string): boolean {
  switch (type) {
    case "string":
      return typeof value === "string";
    case "number":
      return typeof value === "number" && Number.isFinite(value);
    case "integer":
      return typeof value === "number" && Number.isInteger(value);
    case "boolean":
      return typeof value === "boolean";
    case "array":
      return Array.isArray(value);
    case "object":
      return isJsonObject(value);
    case "null":
      return value === null;
    default:
      return true;
  }
}

function joinPath(parent: string, key: string | number): string {
  return parent ? `${parent}.${key}` : String(key);
}

interface ValidationContext {
  configuredSecrets: ReadonlySet<string>;
  issues: SchemaValidationIssue[];
}

function validateNode(
  schema: JsonObject,
  value: unknown,
  path: string,
  context: ValidationContext,
  constraints: { required: boolean; arrayItem: boolean },
) {
  const types = schemaTypeList(schema);
  const writeOnly = schema.writeOnly === true;
  const configuredSecret = writeOnly && context.configuredSecrets.has(path);

  if (value === undefined) {
    if (constraints.required && !configuredSecret) {
      context.issues.push({ path, code: "required" });
    } else if (constraints.arrayItem) {
      context.issues.push({ path, code: "type", params: { type: types.join(" | ") || "value" } });
    }
    return;
  }

  if (types.length > 0 && !types.some((type) => matchesSchemaType(value, type))) {
    context.issues.push({ path, code: "type", params: { type: types.join(" | ") } });
    return;
  }

  if (typeof value === "string" && value === "") {
    if (writeOnly && configuredSecret) return;
    if (constraints.required) {
      context.issues.push({ path, code: "required" });
      return;
    }
    if (writeOnly) return;
  }

  if (Array.isArray(schema.enum) && schema.enum.length > 0 && !schema.enum.some((option) => option === value)) {
    context.issues.push({ path, code: "enum" });
  }

  const type = primarySchemaType(schema);
  if (type === "string" && typeof value === "string") {
    const length = Array.from(value).length;
    if (typeof schema.minLength === "number" && length < schema.minLength) {
      context.issues.push({ path, code: "minLength", params: { min: schema.minLength } });
    }
    if (typeof schema.maxLength === "number" && length > schema.maxLength) {
      context.issues.push({ path, code: "maxLength", params: { max: schema.maxLength } });
    }
    if (typeof schema.pattern === "string" && schema.pattern.length > 0) {
      try {
        if (!new RegExp(schema.pattern).test(value)) context.issues.push({ path, code: "pattern" });
      } catch {
        // An invalid pattern declaration cannot be used to validate user input.
      }
    }
    return;
  }

  if ((type === "number" || type === "integer") && typeof value === "number") {
    if (typeof schema.minimum === "number" && value < schema.minimum) {
      context.issues.push({ path, code: "minimum", params: { min: schema.minimum } });
    }
    if (typeof schema.maximum === "number" && value > schema.maximum) {
      context.issues.push({ path, code: "maximum", params: { max: schema.maximum } });
    }
    return;
  }

  if (type === "array" && Array.isArray(value)) {
    if (isJsonObject(schema.items)) {
      value.forEach((item, index) => {
        validateNode(schema.items as JsonObject, item, joinPath(path, index), context, {
          required: false,
          arrayItem: true,
        });
      });
    }
    return;
  }

  if (type === "object" && isJsonObject(value) && isJsonObject(schema.properties)) {
    const properties = schema.properties;
    const requiredKeys = Array.isArray(schema.required)
      ? schema.required.filter((key): key is string => typeof key === "string")
      : [];
    for (const [key, definition] of Object.entries(properties)) {
      if (!isJsonObject(definition)) continue;
      validateNode(definition, value[key], joinPath(path, key), context, {
        required: requiredKeys.includes(key),
        arrayItem: false,
      });
    }
    for (const key of requiredKeys) {
      if (!(key in properties) && value[key] === undefined) {
        context.issues.push({ path: joinPath(path, key), code: "required" });
      }
    }
  }
}

export function validateJsonSchemaValue(
  schema: JsonObject | null | undefined,
  value: unknown,
  options: SchemaValidationOptions = {},
): SchemaValidationIssue[] {
  if (!isJsonObject(schema)) return [];
  const issues: SchemaValidationIssue[] = [];
  validateNode(
    schema,
    value,
    "",
    { configuredSecrets: new Set(options.configuredSecretPaths ?? []), issues },
    { required: false, arrayItem: false },
  );
  return issues;
}

function fillSchemaDefaults(schema: JsonObject | null, value: unknown): unknown {
  if (!schema) return value;
  const type = primarySchemaType(schema);
  if (type === "object" && isJsonObject(schema.properties)) {
    const source = isJsonObject(value) ? value : {};
    const next: JsonObject = { ...source };
    for (const [key, definition] of Object.entries(schema.properties)) {
      if (!isJsonObject(definition)) continue;
      if (next[key] === undefined) {
        if (definition.default !== undefined) next[key] = cloneJsonValue(definition.default);
      } else {
        next[key] = fillSchemaDefaults(definition, next[key]);
      }
    }
    return next;
  }
  if (type === "array" && Array.isArray(value) && isJsonObject(schema.items)) {
    return value.map((item) => fillSchemaDefaults(schema.items as JsonObject, item));
  }
  return value;
}

function addWriteOnlyPlaceholders(schema: JsonObject | null, value: unknown): unknown {
  if (!schema || !isJsonObject(value) || !isJsonObject(schema.properties)) return value;
  const next: JsonObject = { ...value };
  for (const [key, definition] of Object.entries(schema.properties)) {
    if (!isJsonObject(definition)) continue;
    if (definition.writeOnly === true) {
      if (next[key] === undefined || next[key] === null) next[key] = "";
    } else if (isJsonObject(next[key])) {
      next[key] = addWriteOnlyPlaceholders(definition, next[key]);
    }
  }
  return next;
}

function readPathValue(root: unknown, path: readonly string[]): unknown {
  let current = root;
  for (const key of path) {
    if (!isJsonObject(current)) return undefined;
    current = current[key];
  }
  return current;
}

function setPathValue(root: JsonObject, path: readonly string[], value: unknown) {
  const [head, ...rest] = path;
  if (!head) return;
  if (rest.length === 0) {
    root[head] = value;
    return;
  }
  if (!isJsonObject(root[head])) root[head] = {};
  setPathValue(root[head] as JsonObject, rest, value);
}

function ensureConfiguredSecrets(
  schema: JsonObject | null,
  value: unknown,
  configuredSecretPaths: readonly string[],
): unknown {
  if (!isJsonObject(value) || configuredSecretPaths.length === 0) return value;
  const root = cloneJsonValue(value);
  for (const secretPath of configuredSecretPaths) {
    const segments = secretPath.split(".").filter(Boolean);
    if (segments.length === 0) continue;
    if (readPathValue(root, segments) === undefined) setPathValue(root, segments, "");
  }
  return root;
}

export function createSchemaDraft(
  schema: JsonObject | null | undefined,
  value: unknown,
  defaultValue: unknown,
  configuredSecretPaths: readonly string[] = [],
): unknown {
  const source = isJsonObject(value) ? value : isJsonObject(defaultValue) ? defaultValue : {};
  const resolvedSchema = isJsonObject(schema) ? schema : null;
  const withDefaults = fillSchemaDefaults(resolvedSchema, cloneJsonValue(source));
  const withSecrets = addWriteOnlyPlaceholders(resolvedSchema, withDefaults);
  return ensureConfiguredSecrets(resolvedSchema, withSecrets, configuredSecretPaths);
}

export function prepareSchemaSubmission(
  schema: JsonObject | null | undefined,
  value: unknown,
  configuredSecretPaths: readonly string[] = [],
): unknown {
  const resolvedSchema = isJsonObject(schema) ? schema : null;
  const withSecrets = addWriteOnlyPlaceholders(resolvedSchema, cloneJsonValue(value));
  return ensureConfiguredSecrets(resolvedSchema, withSecrets, configuredSecretPaths);
}

export function hasSchemaFields(schema: JsonObject | null | undefined): boolean {
  return Boolean(
    isJsonObject(schema)
    && isJsonObject(schema.properties)
    && Object.keys(schema.properties).length > 0
    && primarySchemaType(schema) !== "array",
  );
}

function toInputValue(value: unknown): string {
  if (typeof value === "string") return value;
  if (value === undefined || value === null) return "";
  if (typeof value === "object") {
    try {
      return JSON.stringify(value);
    } catch {
      return "";
    }
  }
  return String(value);
}

function buildConstraintHint(schema: JsonObject, t: TFunction<"pages">): string | undefined {
  const type = primarySchemaType(schema);
  if (!type || type === "boolean" || type === "object" || type === "array") return undefined;
  const parts: string[] = [];
  if (type === "string") {
    const minLength = typeof schema.minLength === "number" ? schema.minLength : undefined;
    const maxLength = typeof schema.maxLength === "number" ? schema.maxLength : undefined;
    if (minLength !== undefined && maxLength !== undefined) {
      parts.push(t("capabilityManagement.settings.constraints.lengthRange", { min: minLength, max: maxLength }));
    } else if (minLength !== undefined) {
      parts.push(t("capabilityManagement.settings.constraints.minLength", { min: minLength }));
    } else if (maxLength !== undefined) {
      parts.push(t("capabilityManagement.settings.constraints.maxLength", { max: maxLength }));
    }
    if (typeof schema.pattern === "string" && schema.pattern.length > 0) {
      parts.push(t("capabilityManagement.settings.constraints.pattern", { pattern: schema.pattern }));
    }
  }
  if (type === "number" || type === "integer") {
    const minimum = typeof schema.minimum === "number" ? schema.minimum : undefined;
    const maximum = typeof schema.maximum === "number" ? schema.maximum : undefined;
    if (minimum !== undefined && maximum !== undefined) {
      parts.push(t("capabilityManagement.settings.constraints.range", { min: minimum, max: maximum }));
    } else if (minimum !== undefined) {
      parts.push(t("capabilityManagement.settings.constraints.minimum", { min: minimum }));
    } else if (maximum !== undefined) {
      parts.push(t("capabilityManagement.settings.constraints.maximum", { max: maximum }));
    }
  }
  return parts.length > 0 ? parts.join(t("capabilityManagement.settings.constraints.separator")) : undefined;
}

function createArrayItem(schema: JsonObject | null): unknown {
  if (!schema) return "";
  if (schema.default !== undefined) return cloneJsonValue(schema.default);
  const type = primarySchemaType(schema);
  if (type === "boolean") return false;
  if (type === "number" || type === "integer") return 0;
  if (type === "string") {
    if (Array.isArray(schema.enum) && typeof schema.enum[0] === "string") return schema.enum[0];
    return "";
  }
  return null;
}

function NumberInput({
  value,
  onChange,
  integer,
  disabled,
  invalid,
  required,
  ariaLabel,
  ariaLabelledBy,
  ariaDescribedBy,
}: {
  value: unknown;
  onChange: (value: number | undefined) => void;
  integer: boolean;
  disabled?: boolean;
  invalid?: boolean;
  required?: boolean;
  ariaLabel?: string;
  ariaLabelledBy?: string;
  ariaDescribedBy?: string;
}) {
  const toText = (next: unknown) => (
    typeof next === "number" && Number.isFinite(next)
      ? String(next)
      : typeof next === "string"
        ? next
        : ""
  );
  const [text, setText] = useState(() => toText(value));
  const textRef = useRef(text);
  textRef.current = text;
  const pattern = integer ? /^-?\d*$/ : /^-?\d*\.?\d*$/;

  useEffect(() => {
    const trimmed = textRef.current.trim();
    const parsed = trimmed === "" ? undefined : Number(trimmed);
    if (parsed === value) return;
    if ((value === undefined || value === null) && trimmed === "") return;
    if ((value === undefined || value === null) && (trimmed === "-" || trimmed === "." || trimmed === "-.")) return;
    setText(toText(value));
  }, [value]);

  const handleChange = (raw: string) => {
    if (!pattern.test(raw)) return;
    setText(raw);
    const trimmed = raw.trim();
    if (trimmed === "" || trimmed === "-" || trimmed === "." || trimmed === "-.") {
      onChange(undefined);
      return;
    }
    const parsed = Number(trimmed);
    if (Number.isFinite(parsed)) onChange(parsed);
  };

  return (
    <TextInput
      value={text}
      onChange={(event) => handleChange(event.target.value)}
      onBlur={() => {
        const trimmed = text.trim();
        if (trimmed === "") {
          setText(typeof value === "number" ? String(value) : "");
          return;
        }
        const parsed = Number(trimmed);
        if (!Number.isFinite(parsed)) {
          setText(toText(value));
          return;
        }
        setText(String(parsed));
      }}
      inputMode={integer ? "numeric" : "decimal"}
      autoComplete="off"
      spellCheck={false}
      disabled={disabled}
      aria-label={ariaLabel}
      aria-labelledby={ariaLabelledBy}
      aria-describedby={ariaDescribedBy}
      aria-invalid={invalid || undefined}
      aria-required={required || undefined}
      className="font-variant-numeric tabular-nums"
    />
  );
}

function PasswordControl({
  id,
  value,
  onChange,
  disabled,
  invalid,
  required,
  ariaLabelledBy,
  ariaDescribedBy,
}: {
  id: string;
  value: string;
  onChange: (value: string) => void;
  disabled?: boolean;
  invalid?: boolean;
  required?: boolean;
  ariaLabelledBy?: string;
  ariaDescribedBy?: string;
}) {
  const { t } = useTranslation("pages");
  const [revealed, setRevealed] = useState(false);

  return (
    <div className="relative min-w-0">
      <TextInput
        id={id}
        type={revealed ? "text" : "password"}
        value={value}
        onChange={(event) => onChange(event.target.value)}
        disabled={disabled}
        autoComplete="new-password"
        spellCheck={false}
        aria-labelledby={ariaLabelledBy}
        aria-describedby={ariaDescribedBy}
        aria-invalid={invalid || undefined}
        aria-required={required || undefined}
        className="pr-16"
      />
      <Button
        type="button"
        size="sm"
        variant="ghost"
        className="absolute right-1 top-1/2 h-7 -translate-y-1/2 px-2 text-xs"
        aria-label={t(revealed ? "capabilityManagement.settings.schema.hidePassword" : "capabilityManagement.settings.schema.showPassword")}
        aria-pressed={revealed}
        disabled={disabled}
        onClick={() => setRevealed((current) => !current)}
      >
        {t(revealed ? "capabilityManagement.settings.schema.hide" : "capabilityManagement.settings.schema.show")}
      </Button>
    </div>
  );
}

function FieldTitle({ id, title, required }: { id: string; title: string; required: boolean }) {
  return (
    <span id={id} className="text-sm font-medium leading-5 text-[var(--color-on-surface)]">
      {title}
      {required ? <span aria-hidden="true" className="ml-0.5 text-[var(--color-error)]">*</span> : null}
    </span>
  );
}

function FieldSupport({
  description,
  descriptionId,
  secretHint,
  secretHintId,
  hint,
  hintId,
  error,
  errorId,
}: {
  description?: string | null;
  descriptionId: string;
  secretHint?: string | null;
  secretHintId: string;
  hint?: string;
  hintId: string;
  error?: string;
  errorId: string;
}) {
  if (!description && !secretHint && !hint && !error) return null;
  return (
    <div className="space-y-1">
      {description ? <p id={descriptionId} className="text-xs leading-5 text-[var(--color-on-surface-variant)]">{description}</p> : null}
      {secretHint ? <p id={secretHintId} className="text-xs leading-5 text-[var(--color-on-surface-variant)]">{secretHint}</p> : null}
      {hint ? <p id={hintId} className="text-xs leading-5 text-[var(--color-on-surface-variant)]">{hint}</p> : null}
      {error ? <p id={errorId} role="alert" className="text-xs leading-5 text-[var(--color-error)]">{error}</p> : null}
    </div>
  );
}

function ArrayItemControl({
  schema,
  value,
  onChange,
  label,
  disabled,
  invalid,
  errorId,
}: {
  schema: JsonObject;
  value: unknown;
  onChange: (value: unknown) => void;
  label: string;
  disabled?: boolean;
  invalid?: boolean;
  errorId?: string;
}) {
  const { t } = useTranslation("pages");
  const type = primarySchemaType(schema);
  if (type === "boolean") {
    return (
      <div className="flex h-[2.25rem] items-center sm:h-[2.125rem]">
        <Switch
          checked={value === true}
          disabled={disabled}
          aria-label={label}
          aria-describedby={errorId}
          aria-invalid={invalid || undefined}
          onCheckedChange={(checked) => onChange(checked)}
        />
      </div>
    );
  }
  if (type === "integer" || type === "number") {
    return (
      <NumberInput
        value={value}
        onChange={onChange}
        integer={type === "integer"}
        disabled={disabled}
        invalid={invalid}
        ariaLabel={label}
        ariaDescribedBy={errorId}
      />
    );
  }
  const stringEnum = Array.isArray(schema.enum)
    ? schema.enum.filter((entry): entry is string => typeof entry === "string")
    : [];
  if (stringEnum.length > 0 && Array.isArray(schema.enum) && stringEnum.length === schema.enum.length) {
    return (
      <SelectInput
        value={typeof value === "string" ? value : null}
        onValueChange={(next: string | null) => {
          if (typeof next === "string") onChange(next);
        }}
        aria-label={label}
        aria-describedby={errorId}
        disabled={disabled}
        placeholder={t("capabilityManagement.settings.schema.selectPlaceholder")}
      >
        {stringEnum.map((option) => <SelectItem key={option} value={option}>{option}</SelectItem>)}
      </SelectInput>
    );
  }
  return (
    <TextInput
      value={toInputValue(value)}
      onChange={(event) => onChange(event.target.value)}
      disabled={disabled}
      aria-label={label}
      aria-describedby={errorId}
      aria-invalid={invalid || undefined}
      autoComplete="off"
      spellCheck={false}
    />
  );
}

interface SchemaFieldProps {
  schema: JsonObject;
  value: unknown;
  onChange: (value: unknown) => void;
  name: string;
  path: string;
  required: boolean;
  errors: Readonly<Record<string, string>>;
  configuredSecretPaths: readonly string[];
  disabled?: boolean;
}

function SchemaField({
  schema,
  value,
  onChange,
  name,
  path,
  required,
  errors,
  configuredSecretPaths,
  disabled,
}: SchemaFieldProps) {
  const { t } = useTranslation("pages");
  const id = useId();
  const labelId = `${id}-label`;
  const descriptionId = `${id}-description`;
  const hintId = `${id}-hint`;
  const secretHintId = `${id}-secret`;
  const errorId = `${id}-error`;
  const type = primarySchemaType(schema);
  const title = typeof schema.title === "string" && schema.title.trim() ? schema.title : name;
  const description = typeof schema.description === "string" && schema.description.trim() ? schema.description : null;
  const error = errors[path];
  const hint = buildConstraintHint(schema, t);
  const secretHint = schema.writeOnly === true && configuredSecretPaths.includes(path)
    ? t("capabilityManagement.settings.schema.secretConfigured")
    : null;
  const describedBy = [
    description ? descriptionId : null,
    secretHint ? secretHintId : null,
    hint ? hintId : null,
    error ? errorId : null,
  ].filter(Boolean).join(" ") || undefined;
  const support = (
    <FieldSupport
      description={description}
      descriptionId={descriptionId}
      secretHint={secretHint}
      secretHintId={secretHintId}
      hint={hint}
      hintId={hintId}
      error={error}
      errorId={errorId}
    />
  );

  if (type === "boolean") {
    return (
      <div className="flex min-w-0 items-start justify-between gap-4 rounded-md border border-[var(--color-outline-variant)] px-3 py-2.5 sm:col-span-2">
        <div className="min-w-0 space-y-1">
          <FieldTitle id={labelId} title={title} required={required} />
          {support}
        </div>
        <Switch
          checked={value === true}
          disabled={disabled}
          aria-labelledby={labelId}
          aria-describedby={describedBy}
          aria-invalid={error ? true : undefined}
          aria-required={required || undefined}
          onCheckedChange={(checked) => onChange(checked)}
          className="mt-0.5"
        />
      </div>
    );
  }

  if (type === "object") {
    const properties = isJsonObject(schema.properties) ? schema.properties : null;
    if (properties && Object.keys(properties).length > 0) {
      const objectValue = isJsonObject(value) ? value : {};
      const requiredKeys = Array.isArray(schema.required)
        ? schema.required.filter((key): key is string => typeof key === "string")
        : [];
      return (
        <section
          aria-labelledby={`${id}-group`}
          className="min-w-0 space-y-3 border-t border-[var(--color-outline-variant)] pt-4 sm:col-span-2"
        >
          <div className="space-y-1">
            <h3 id={`${id}-group`} className="text-sm font-semibold leading-5 text-[var(--color-on-surface)]">
              {title}
              {required ? <span aria-hidden="true" className="ml-0.5 text-[var(--color-error)]">*</span> : null}
            </h3>
            {support}
          </div>
          <div className="grid min-w-0 gap-x-4 gap-y-4 sm:grid-cols-2">
            {Object.entries(properties).map(([key, definition]) => {
              if (!isJsonObject(definition)) return null;
              return (
                <SchemaField
                  key={key}
                  name={key}
                  path={joinPath(path, key)}
                  schema={definition}
                  value={objectValue[key]}
                  required={requiredKeys.includes(key)}
                  errors={errors}
                  configuredSecretPaths={configuredSecretPaths}
                  disabled={disabled}
                  onChange={(next) => {
                    const updated: JsonObject = { ...objectValue };
                    if (next === undefined) delete updated[key];
                    else updated[key] = next;
                    onChange(updated);
                  }}
                />
              );
            })}
          </div>
        </section>
      );
    }
  }

  if (type === "array") {
    const itemSchema = isJsonObject(schema.items) ? schema.items : null;
    const itemType = itemSchema ? primarySchemaType(itemSchema) : undefined;
    const supportedItem = Boolean(itemSchema) && (itemType === "string" || itemType === "number" || itemType === "integer" || itemType === "boolean");
    if (itemSchema && supportedItem) {
      const items = Array.isArray(value) ? value : [];
      return (
        <div role="group" aria-labelledby={labelId} className="min-w-0 space-y-2 sm:col-span-2">
          <div className="space-y-1">
            <FieldTitle id={labelId} title={title} required={required} />
            {support}
          </div>
          {items.length > 0 ? (
            <div className="space-y-2">
              {items.map((item, index) => {
                const itemPath = joinPath(path, index);
                const itemError = errors[itemPath];
                const itemErrorId = `${id}-item-${index}-error`;
                const itemLabel = t("capabilityManagement.settings.schema.itemLabel", { label: title, index: index + 1 });
                return (
                  <div key={index} className="space-y-1">
                    <div className="flex items-start gap-2">
                      <div className="min-w-0 flex-1">
                        <ArrayItemControl
                          schema={itemSchema}
                          value={item}
                          label={itemLabel}
                          disabled={disabled}
                          invalid={Boolean(itemError)}
                          errorId={itemError ? itemErrorId : undefined}
                          onChange={(next) => {
                            const updated = [...items];
                            updated[index] = next;
                            onChange(updated);
                          }}
                        />
                      </div>
                      <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        disabled={disabled}
                        aria-label={t("capabilityManagement.settings.schema.removeItemLabel", { label: title, index: index + 1 })}
                        onClick={() => onChange(items.filter((_, itemIndex) => itemIndex !== index))}
                      >
                        {t("capabilityManagement.settings.schema.removeItem")}
                      </Button>
                    </div>
                    {itemError ? <p id={itemErrorId} role="alert" className="text-xs leading-5 text-[var(--color-error)]">{itemError}</p> : null}
                  </div>
                );
              })}
            </div>
          ) : null}
          <Button
            type="button"
            variant="outline"
            size="sm"
            disabled={disabled}
            aria-label={t("capabilityManagement.settings.schema.addItemLabel", { label: title })}
            onClick={() => onChange([...items, createArrayItem(itemSchema)])}
          >
            {t("capabilityManagement.settings.schema.addItem")}
          </Button>
        </div>
      );
    }
  }

  if (type === "string") {
    const enumValues = Array.isArray(schema.enum)
      ? schema.enum.filter((entry): entry is string => typeof entry === "string")
      : [];
    const hasStringEnum = enumValues.length > 0 && Array.isArray(schema.enum) && enumValues.length === schema.enum.length;
    const multiline = schema.format === "multiline";
    const password = schema.format === "password" || schema.writeOnly === true;

    if (hasStringEnum) {
      return (
        <div className="min-w-0 space-y-1.5">
          <FieldTitle id={labelId} title={title} required={required} />
          <SelectInput
            value={typeof value === "string" ? value : null}
            onValueChange={(next: string | null) => {
              if (typeof next === "string") onChange(next);
            }}
            aria-labelledby={labelId}
            aria-describedby={describedBy}
            disabled={disabled}
            placeholder={t("capabilityManagement.settings.schema.selectPlaceholder")}
          >
            {enumValues.map((option) => <SelectItem key={option} value={option}>{option}</SelectItem>)}
          </SelectInput>
          {support}
        </div>
      );
    }

    if (password) {
      return (
        <div className="min-w-0 space-y-1.5">
          <FieldTitle id={labelId} title={title} required={required} />
          <PasswordControl
            id={id}
            value={typeof value === "string" ? value : toInputValue(value)}
            onChange={(next) => onChange(next)}
            disabled={disabled}
            invalid={Boolean(error)}
            required={required}
            ariaLabelledBy={labelId}
            ariaDescribedBy={describedBy}
          />
          {support}
        </div>
      );
    }

    if (multiline) {
      return (
        <div className="min-w-0 space-y-1.5 sm:col-span-2">
          <FieldTitle id={labelId} title={title} required={required} />
          <TextArea
            id={id}
            rows={4}
            value={toInputValue(value)}
            onChange={(event) => onChange(event.target.value)}
            disabled={disabled}
            aria-labelledby={labelId}
            aria-describedby={describedBy}
            aria-invalid={error ? true : undefined}
            aria-required={required || undefined}
            spellCheck={false}
          />
          {support}
        </div>
      );
    }

    return (
      <div className="min-w-0 space-y-1.5">
        <FieldTitle id={labelId} title={title} required={required} />
        <TextInput
          id={id}
          value={toInputValue(value)}
          onChange={(event) => onChange(event.target.value)}
          disabled={disabled}
          aria-labelledby={labelId}
          aria-describedby={describedBy}
          aria-invalid={error ? true : undefined}
          aria-required={required || undefined}
          autoComplete="off"
          spellCheck={false}
        />
        {support}
      </div>
    );
  }

  if (type === "integer" || type === "number") {
    return (
      <div className="min-w-0 space-y-1.5">
        <FieldTitle id={labelId} title={title} required={required} />
        <NumberInput
          value={value}
          onChange={onChange}
          integer={type === "integer"}
          disabled={disabled}
          invalid={Boolean(error)}
          required={required}
          ariaLabelledBy={labelId}
          ariaDescribedBy={describedBy}
        />
        {support}
      </div>
    );
  }

  return (
    <div className="min-w-0 space-y-1.5 sm:col-span-2">
      <FieldTitle id={labelId} title={title} required={required} />
      {support}
      <pre className="max-h-48 overflow-auto whitespace-pre-wrap break-all rounded-md border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-3 py-2 font-mono text-xs leading-5 text-[var(--color-on-surface)]">
        {value === undefined ? "—" : JSON.stringify(value, null, 2)}
      </pre>
      <p className="text-xs leading-5 text-[var(--color-on-surface-variant)]">
        {t("capabilityManagement.settings.schema.unsupportedField")}
      </p>
    </div>
  );
}

export interface JsonSchemaFormProps {
  schema: Record<string, unknown> | null;
  value: unknown;
  onChange: (value: unknown) => void;
  configuredSecretPaths?: readonly string[];
  errors?: Readonly<Record<string, string>>;
  disabled?: boolean;
  className?: string;
}

export function JsonSchemaForm({
  schema,
  value,
  onChange,
  configuredSecretPaths = [],
  errors = {},
  disabled = false,
  className,
}: JsonSchemaFormProps) {
  const { t } = useTranslation("pages");
  const properties = isJsonObject(schema) && isJsonObject(schema.properties) ? schema.properties : null;
  if (!properties || Object.keys(properties).length === 0) {
    return (
      <p role="status" className="text-sm text-[var(--color-on-surface-variant)]">
        {t("capabilityManagement.settings.emptySchema")}
      </p>
    );
  }
  const requiredKeys = Array.isArray(schema?.required)
    ? schema.required.filter((key): key is string => typeof key === "string")
    : [];
  const rootValue = isJsonObject(value) ? value : {};
  const rootError = errors[""];

  return (
    <div className={cn("grid min-w-0 gap-x-4 gap-y-5 sm:grid-cols-2", className)}>
      {rootError ? <p role="alert" className="text-xs leading-5 text-[var(--color-error)] sm:col-span-2">{rootError}</p> : null}
      {Object.entries(properties).map(([key, definition]) => {
        if (!isJsonObject(definition)) return null;
        return (
          <SchemaField
            key={key}
            name={key}
            path={key}
            schema={definition}
            value={rootValue[key]}
            required={requiredKeys.includes(key)}
            errors={errors}
            configuredSecretPaths={configuredSecretPaths}
            disabled={disabled}
            onChange={(next) => {
              const updated: JsonObject = { ...rootValue };
              if (next === undefined) delete updated[key];
              else updated[key] = next;
              onChange(updated);
            }}
          />
        );
      })}
    </div>
  );
}
