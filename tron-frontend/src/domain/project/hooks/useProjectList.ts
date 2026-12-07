import { useCallback, useEffect, useState } from "react";
import { fetchProjects, reorderProjectsRequest, saveProject } from "@/domain/project/api/projectApi";
import { listMockProjects, reorderMockProjects, saveMockProject } from "@/domain/project/mock/data";
import type {
  ProjectRecord,
  SaveProjectInput,
} from "@/domain/project/model/ProjectModel";
import { getServiceDataSource } from "@/shared/api/serviceConfig";
import { reorderBySlots } from "@/shared/lib/reorderSlots";

export function useProjectList(workspaceCode: string) {
  const [refreshKey, setRefreshKey] = useState(0);
  const [projects, setProjects] = useState<ProjectRecord[]>([]);
  const [loading, setLoading] = useState(false);
  useEffect(() => {
    if (!workspaceCode) {
      setProjects([]);
      return;
    }
    if (getServiceDataSource("project") === "mock") {
      setProjects(listMockProjects(workspaceCode));
      return;
    }
    const controller = new AbortController();
    setLoading(true);
    fetchProjects(workspaceCode)
      .then(setProjects)
      .catch(() => setProjects([]))
      .finally(() => {
        if (!controller.signal.aborted) setLoading(false);
      });
    return () => controller.abort();
  }, [workspaceCode, refreshKey]);
  const applyOrder = useCallback((projectCodes: string[]) => {
    setProjects((current) => reorderBySlots(current, (project) => project.projectCode, projectCodes));
  }, []);
  const restoreProjects = useCallback((snapshot: ProjectRecord[]) => {
    setProjects(snapshot);
  }, []);
  return {
    projects,
    loading,
    refresh: useCallback(() => setRefreshKey((value) => value + 1), []),
    applyOrder,
    restoreProjects,
  };
}

export function createProject(input: SaveProjectInput): Promise<ProjectRecord> {
  return getServiceDataSource("project") === "mock"
    ? Promise.resolve(saveMockProject(input))
    : saveProject(input);
}

export function reorderProjects(workspaceCode: string, projectCodes: string[]): Promise<void> {
  if (getServiceDataSource("project") === "mock") {
    reorderMockProjects(workspaceCode, projectCodes);
    return Promise.resolve();
  }
  return reorderProjectsRequest(workspaceCode, projectCodes);
}
