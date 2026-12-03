import { chatApiEndpoints } from "@/domain/chat/api";
import type { SessionWorkspace, SessionWorkspaces } from "@/domain/chat/model/SessionApplications";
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
      const response = await requestApi<SessionWorkspaces>(chatApiEndpoints.getSessionWorkspaces, {
        queryParams: { sessionCode },
        signal,
      });
      return deduplicateWorkspaces(response.workspaces ?? []);
    }

    if (draftDirectoryCode && workspaceCode) {
      const directories = await listDirectories(workspaceCode, signal);
      const matched = directories.find((item) => item.directoryCode === draftDirectoryCode && item.available && item.path);
      if (!matched) return [];
      return [{
        name: matched.name,
        path: matched.path,
        directoryCode: matched.directoryCode,
        appCode: null,
        isPrimary: true,
      }];
    }

    if (draftProjectCode) {
      const memo = await getTopicMemo(draftProjectCode, signal);
      const workspaces = memo.references
        .filter((reference) => reference.kind === "Directory" && reference.available && Boolean(reference.directoryPath))
        .map((reference, index) => ({
          name: reference.label,
          path: reference.directoryPath!,
          directoryCode: reference.targetCode,
          appCode: null,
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
