import { chatApiEndpoints } from "@/domain/chat/api";
import type {
  SessionDirectoryContextData,
  SessionWorkspace,
  SessionWorkspaces,
} from "@/domain/chat/model/SessionDirectoryContext";
import { listDirectories } from "@/domain/directory/api/directoryApi";
import { getTopicMemo } from "@/domain/project/api/topicApi";
import { requestApi } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";

export interface ResolveSessionWorkspacesInput {
  sessionCode?: string;
  workspaceCode?: string;
  draftDirectoryCode?: string;
  draftProjectCode?: string;
  signal?: AbortSignal;
}

function directoryName(path: string): string {
  const parts = path.split(/[\\/]/).filter(Boolean);
  return parts.at(-1) ?? path;
}

function deduplicateWorkspaces(items: SessionWorkspace[]): SessionWorkspace[] {
  const seen = new Set<string>();
  const result: SessionWorkspace[] = [];
  for (const item of items) {
    const path = item.path.trim();
    if (!path || seen.has(path)) continue;
    seen.add(path);
    result.push({ ...item, path });
  }
  return result;
}

export function flattenSessionDirectoryContext(
  context: SessionDirectoryContextData | null | undefined,
): SessionWorkspace[] {
  if (!context) return [];
  const directories = context.directories ?? [];
  if (directories.length > 0) {
    const flattened: SessionWorkspace[] = [];
    for (const dir of directories) {
      flattened.push({
        name: dir.name,
        path: dir.path,
        directoryCode: dir.directoryCode,
        isPrimary: dir.isPrimary,
      });
      for (const sub of dir.subdirectories ?? []) {
        flattened.push({
          name: sub.name,
          path: sub.path,
          directoryCode: dir.directoryCode,
          isPrimary: false,
        });
      }
    }
    return deduplicateWorkspaces(flattened);
  }

  const standaloneDirPath = context.workingDirectoryInfo?.workingDirectory ?? context.workingDirectory ?? null;
  if (!standaloneDirPath?.trim()) return [];
  return deduplicateWorkspaces([{
    name: directoryName(standaloneDirPath),
    path: standaloneDirPath,
    directoryCode: null,
    isPrimary: true,
  }]);
}

export async function resolveCurrentSessionWorkspaces({
  sessionCode,
  workspaceCode,
  draftDirectoryCode,
  draftProjectCode,
  signal,
}: ResolveSessionWorkspacesInput): Promise<SessionWorkspace[]> {
  if (getServiceDataSource("chat") === "mock") {
    return [];
  }

  try {
    if (sessionCode) {
      const response = await requestApi<SessionDirectoryContextData>(chatApiEndpoints.getSessionDirectoryContext, {
        pathParams: { sessionCode },
        signal,
      });
      return flattenSessionDirectoryContext(response);
    }

    if (draftDirectoryCode && workspaceCode) {
      try {
        const response = await requestApi<SessionWorkspaces>(chatApiEndpoints.getSessionWorkspaces, {
          queryParams: { workspaceCode, directoryCode: draftDirectoryCode },
          signal,
        });
        return deduplicateWorkspaces(response.workspaces ?? []);
      } catch (error: unknown) {
        if (signal?.aborted) throw error;
      }
      const directories = await listDirectories(workspaceCode, signal);
      const matched = directories.find((item) => item.directoryCode === draftDirectoryCode && item.available && item.path);
      if (!matched) return [];
      return [{
        name: matched.name,
        path: matched.path,
        directoryCode: matched.directoryCode,
        isPrimary: true,
      }];
    }

    if (draftProjectCode) {
      try {
        const response = await requestApi<SessionWorkspaces>(chatApiEndpoints.getSessionWorkspaces, {
          queryParams: { workspaceCode, projectCode: draftProjectCode },
          signal,
        });
        return deduplicateWorkspaces(response.workspaces ?? []);
      } catch (error: unknown) {
        if (signal?.aborted) throw error;
      }
      const memo = await getTopicMemo(draftProjectCode, signal);
      const workspaces = memo.references
        .filter((reference) => reference.kind === "Directory" && reference.available && Boolean(reference.directoryPath))
        .map((reference, index) => ({
          name: reference.label,
          path: reference.directoryPath!,
          directoryCode: reference.targetCode,
          isPrimary: index === 0,
        }));
      return deduplicateWorkspaces(workspaces);
    }

    return [];
  } catch (error: unknown) {
    if (signal?.aborted) {
      throw error;
    }
    console.warn("[terminal] Failed to resolve session workspaces", error);
    return [];
  }
}
