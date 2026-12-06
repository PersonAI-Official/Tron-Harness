import { useMemo, useState } from "react";
import { ChevronDown, ChevronRight } from "lucide-react";
import { useTranslation } from "react-i18next";

import { Button } from "@/components/ui/button";
import { parseYaml } from "../model/parseYaml";

interface StructuredArtifactPreviewProps {
  format: "json" | "yaml";
  text: string;
}

type ParsedResult =
  | { ok: true; documents: unknown[] }
  | { ok: false };

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

function ScalarValue({ value }: { value: unknown }) {
  if (value === null || value === undefined) {
    return <span className="font-mono text-xs text-[var(--color-on-surface-variant)] italic">null</span>;
  }
  if (typeof value === "boolean") {
    return <span className="font-mono text-xs text-[var(--color-warning)]">{String(value)}</span>;
  }
  if (typeof value === "number") {
    return <span className="font-mono text-xs text-[var(--color-warning)] tabular-nums">{String(value)}</span>;
  }
  if (typeof value === "string") {
    if (value.includes("\n")) {
      return (
        <pre className="mt-1 whitespace-pre-wrap break-words rounded border border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-2.5 py-2 font-mono text-xs text-[var(--color-success)]">
          {value}
        </pre>
      );
    }
    return <span className="break-words font-mono text-xs text-[var(--color-success)]">{JSON.stringify(value)}</span>;
  }
  return <span className="font-mono text-xs text-[var(--color-on-surface)]">{String(value)}</span>;
}

function TreeNode({
  label,
  value,
  depth,
  defaultExpanded,
  expansionSignal,
}: {
  label?: string;
  value: unknown;
  depth: number;
  defaultExpanded: boolean;
  expansionSignal: { version: number; expanded: boolean };
}) {
  const { t } = useTranslation("pages");
  const isArray = Array.isArray(value);
  const isObj = isPlainObject(value);
  const isExpandable = isArray || isObj;
  const [expanded, setExpanded] = useState(defaultExpanded);
  const [lastVersion, setLastVersion] = useState(expansionSignal.version);

  if (expansionSignal.version !== lastVersion) {
    setLastVersion(expansionSignal.version);
    setExpanded(expansionSignal.expanded);
  }

  if (!isExpandable) {
    return (
      <div className="flex items-start gap-2 py-0.5 leading-5">
        {label !== undefined ? (
          <span className="shrink-0 font-mono text-xs font-medium text-[var(--color-primary)]">
            {label}
            <span className="text-[var(--color-on-surface-variant)]">:</span>
          </span>
        ) : null}
        <div className="min-w-0 flex-1">
          <ScalarValue value={value} />
        </div>
      </div>
    );
  }

  const entries = isArray
    ? value.map((item, idx) => [String(idx), item] as const)
    : Object.entries(value);
  const isEmpty = entries.length === 0;
  const summary = isArray
    ? `[${entries.length}]`
    : `{${entries.length}}`;

  return (
    <div className="py-0.5">
      <div className="flex items-center gap-1 leading-5">
        {!isEmpty ? (
          <button
            type="button"
            onClick={() => setExpanded((prev) => !prev)}
            aria-expanded={expanded}
            className="inline-flex size-4 shrink-0 items-center justify-center rounded text-[var(--color-on-surface-variant)] hover:bg-[var(--color-hover-overlay)] hover:text-[var(--color-on-surface)]"
          >
            {expanded ? <ChevronDown className="size-3.5" /> : <ChevronRight className="size-3.5" />}
          </button>
        ) : (
          <span className="inline-block size-4 shrink-0" />
        )}
        {label !== undefined ? (
          <span className="font-mono text-xs font-medium text-[var(--color-primary)]">
            {label}
            <span className="text-[var(--color-on-surface-variant)]">:</span>
          </span>
        ) : null}
        <span className="font-mono text-xs text-[var(--color-on-surface-variant)]">
          {isEmpty
            ? isArray
              ? t("chat.artifactPreview.emptyArray")
              : t("chat.artifactPreview.emptyObject")
            : summary}
        </span>
      </div>
      {expanded && !isEmpty ? (
        <div className="ml-2.5 border-l border-[var(--color-outline-variant)] pl-3">
          {entries.map(([key, childValue]) => (
            <TreeNode
              key={key}
              label={isArray ? `[${key}]` : key}
              value={childValue}
              depth={depth + 1}
              defaultExpanded={depth < 3}
              expansionSignal={expansionSignal}
            />
          ))}
        </div>
      ) : null}
    </div>
  );
}

export function StructuredArtifactPreview({ format, text }: StructuredArtifactPreviewProps) {
  const { t } = useTranslation("pages");
  const [expansionSignal, setExpansionSignal] = useState({ version: 0, expanded: true });

  const parsed = useMemo<ParsedResult>(() => {
    try {
      if (format === "json") {
        const value: unknown = JSON.parse(text);
        return { ok: true, documents: [value] };
      }
      const { documents } = parseYaml(text);
      return { ok: true, documents };
    } catch {
      return { ok: false };
    }
  }, [format, text]);

  if (!parsed.ok) {
    return (
      <div className="flex h-full flex-col">
        <p role="note" className="border-b border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-4 py-2 text-xs text-[var(--color-on-surface-variant)]">
          {t("chat.artifactPreview.parseError")}
        </p>
        <pre className="min-h-0 flex-1 overflow-auto whitespace-pre-wrap break-words p-4 font-mono text-sm">
          {text}
        </pre>
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col" data-tron-selectable="">
      <div className="flex items-center justify-end gap-1.5 border-b border-[var(--color-outline-variant)] bg-[var(--color-surface-container-low)] px-4 py-2">
        <Button
          type="button"
          variant="ghost"
          size="xs"
          onClick={() => setExpansionSignal((prev) => ({ version: prev.version + 1, expanded: true }))}
        >
          {t("chat.artifactPreview.expandAll")}
        </Button>
        <Button
          type="button"
          variant="ghost"
          size="xs"
          onClick={() => setExpansionSignal((prev) => ({ version: prev.version + 1, expanded: false }))}
        >
          {t("chat.artifactPreview.collapseAll")}
        </Button>
      </div>
      <div className="min-h-0 flex-1 overflow-auto p-4">
        {parsed.documents.length === 0 ? (
          <p className="font-mono text-xs text-[var(--color-on-surface-variant)]">
            {t("chat.artifactPreview.emptyObject")}
          </p>
        ) : (
          <div className="space-y-4">
            {parsed.documents.map((doc, index) => (
              <div key={index} className={parsed.documents.length > 1 ? "rounded-md border border-[var(--color-outline-variant)] p-3" : undefined}>
                {parsed.documents.length > 1 ? (
                  <p className="mb-2 text-xs font-medium text-[var(--color-on-surface-variant)]">
                    {t("chat.artifactPreview.documentLabel", { index: index + 1 })}
                  </p>
                ) : null}
                <TreeNode
                  value={doc}
                  depth={0}
                  defaultExpanded
                  expansionSignal={expansionSignal}
                />
              </div>
            ))}
          </div>
        )}
      </div>
    </div>
  );
}
