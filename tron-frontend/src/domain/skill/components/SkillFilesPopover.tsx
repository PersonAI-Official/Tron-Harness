import { useMemo, useState } from "react";
import { ChevronDown, ChevronRight, File, FileText, Folder, FolderOpen, FolderTree, Search } from "lucide-react";
import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import type { RegistrySkillFile } from "../model";

interface TreeNode {
  name: string;
  path: string;
  isMarkdown?: boolean;
  children: Map<string, TreeNode>;
  isFile: boolean;
}

function buildFileTree(files: RegistrySkillFile[]): TreeNode {
  const root: TreeNode = { name: "", path: "", children: new Map(), isFile: false };
  const sorted = [...files].sort((a, b) => a.path.localeCompare(b.path));
  for (const file of sorted) {
    const parts = file.path.split("/").filter(Boolean);
    let current = root;
    let prefix = "";
    parts.forEach((part, index) => {
      prefix = prefix ? `${prefix}/${part}` : part;
      const isLast = index === parts.length - 1;
      let child = current.children.get(part);
      if (!child) {
        child = {
          name: part,
          path: prefix,
          isMarkdown: isLast ? file.isMarkdown : undefined,
          children: new Map(),
          isFile: isLast,
        };
        current.children.set(part, child);
      }
      current = child;
    });
  }
  return root;
}

function sortTreeNodes(nodes: Iterable<TreeNode>): TreeNode[] {
  return Array.from(nodes).sort((a, b) => {
    if (a.isFile !== b.isFile) return a.isFile ? 1 : -1;
    return a.name.localeCompare(b.name);
  });
}

function FileTreeItem({
  node,
  depth,
  expandedDirs,
  onToggleDir,
}: {
  node: TreeNode;
  depth: number;
  expandedDirs: Set<string>;
  onToggleDir: (path: string) => void;
}) {
  const paddingLeft = 8 + depth * 14;
  if (node.isFile) {
    const Icon = node.isMarkdown ? FileText : File;
    return (
      <div
        className="flex items-center gap-2 rounded-md py-1 pr-2 font-mono text-xs text-[var(--color-on-surface)] hover:bg-[var(--color-surface-container-low)]"
        style={{ paddingLeft }}
        title={node.path}
      >
        <Icon size={13} className="shrink-0 text-[var(--color-on-surface-variant)]" />
        <span className="truncate">{node.name}</span>
      </div>
    );
  }

  const expanded = expandedDirs.has(node.path);
  const FolderIcon = expanded ? FolderOpen : Folder;
  const ChevronIcon = expanded ? ChevronDown : ChevronRight;
  const children = sortTreeNodes(node.children.values());

  return (
    <div>
      <button
        type="button"
        onClick={() => onToggleDir(node.path)}
        className="flex w-full items-center gap-1.5 rounded-md py-1 pr-2 text-left font-mono text-xs text-[var(--color-on-surface)] hover:bg-[var(--color-surface-container-low)]"
        style={{ paddingLeft }}
        aria-expanded={expanded}
      >
        <ChevronIcon size={12} className="shrink-0 text-[var(--color-on-surface-variant)]" />
        <FolderIcon size={13} className="shrink-0 text-[var(--color-primary)]" />
        <span className="truncate font-medium">{node.name}</span>
      </button>
      {expanded ? (
        <div>
          {children.map((child) => (
            <FileTreeItem
              key={child.path}
              node={child}
              depth={depth + 1}
              expandedDirs={expandedDirs}
              onToggleDir={onToggleDir}
            />
          ))}
        </div>
      ) : null}
    </div>
  );
}

export function SkillFilesPopover({ files }: { files: RegistrySkillFile[] }) {
  const { t } = useTranslation("pages");
  const [query, setQuery] = useState("");
  const tree = useMemo(() => buildFileTree(files), [files]);
  const [expandedDirs, setExpandedDirs] = useState<Set<string>>(() => {
    if (files.length <= 15) {
      const dirs = new Set<string>();
      for (const file of files) {
        const parts = file.path.split("/").filter(Boolean);
        let prefix = "";
        for (let i = 0; i < parts.length - 1; i++) {
          prefix = prefix ? `${prefix}/${parts[i]}` : parts[i];
          dirs.add(prefix);
        }
      }
      return dirs;
    }
    return new Set<string>();
  });

  const normalizedQuery = query.trim().toLowerCase();
  const filteredFiles = useMemo(() => {
    if (!normalizedQuery) return [];
    return files
      .filter((file) => file.path.toLowerCase().includes(normalizedQuery))
      .sort((a, b) => a.path.localeCompare(b.path));
  }, [files, normalizedQuery]);

  const toggleDir = (path: string) => {
    setExpandedDirs((prev) => {
      const next = new Set(prev);
      if (next.has(path)) next.delete(path);
      else next.add(path);
      return next;
    });
  };

  const topNodes = useMemo(() => sortTreeNodes(tree.children.values()), [tree]);

  return (
    <Popover>
      <PopoverTrigger
        render={
          <Button
            variant="outline"
            size="xs"
            className="gap-1.5 font-normal text-[var(--color-on-surface-variant)]"
          />
        }
      >
        <FolderTree size={13} />
        <span>{t("installedSkills.detail.filesCount", { count: files.length })}</span>
        <ChevronDown size={12} className="opacity-60" />
      </PopoverTrigger>
      <PopoverContent align="start" className="w-[min(28rem,calc(100vw-2rem))] overflow-hidden p-0">
        <div className="flex items-center justify-between border-b border-[var(--color-outline-variant)] px-3 py-2">
          <span className="text-xs font-medium text-[var(--color-on-surface)]">
            {t("installedSkills.detail.filesTitle")}
          </span>
          <Badge variant="outline" className="text-[11px]">
            {files.length}
          </Badge>
        </div>
        {files.length > 6 ? (
          <div className="border-b border-[var(--color-outline-variant)] p-2">
            <div className="relative">
              <Search
                size={13}
                className="pointer-events-none absolute top-1/2 left-2.5 -translate-y-1/2 text-[var(--color-on-surface-variant)]"
              />
              <Input
                value={query}
                onChange={(event) => setQuery(event.target.value)}
                placeholder={t("installedSkills.detail.filesFilterPlaceholder")}
                className="h-7 pl-7 text-xs"
              />
            </div>
          </div>
        ) : null}
        <div className="max-h-72 overflow-y-auto p-1.5">
          {normalizedQuery ? (
            filteredFiles.length > 0 ? (
              filteredFiles.map((file) => {
                const Icon = file.isMarkdown ? FileText : File;
                return (
                  <div
                    key={file.path}
                    className="flex items-center gap-2 rounded-md px-2 py-1 font-mono text-xs text-[var(--color-on-surface)] hover:bg-[var(--color-surface-container-low)]"
                    title={file.path}
                  >
                    <Icon size={13} className="shrink-0 text-[var(--color-on-surface-variant)]" />
                    <span className="truncate">{file.path}</span>
                  </div>
                );
              })
            ) : (
              <p className="px-2 py-4 text-center text-xs text-[var(--color-on-surface-variant)]">
                {t("installedSkills.detail.noMatchingFiles")}
              </p>
            )
          ) : (
            topNodes.map((node) => (
              <FileTreeItem
                key={node.path}
                node={node}
                depth={0}
                expandedDirs={expandedDirs}
                onToggleDir={toggleDir}
              />
            ))
          )}
        </div>
      </PopoverContent>
    </Popover>
  );
}
