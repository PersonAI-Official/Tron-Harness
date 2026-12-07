import type {
  ProjectRecord,
  SaveProjectInput,
} from "@/domain/project/model/ProjectModel";
import { reorderBySlots } from "@/shared/lib/reorderSlots";

let projects: ProjectRecord[] = [
  {
    projectCode: "PROJECT-TRON",
    workspaceCode: "TRON_CORE",
    name: "Tron",
    sortOrder: 0,
    updatedAt: "2026-09-14T08:00:00Z",
  },
];

export function listMockProjects(workspaceCode: string) {
  return projects.filter((project) => project.workspaceCode === workspaceCode);
}

export function saveMockProject(input: SaveProjectInput): ProjectRecord {
  const existingIndex = input.projectCode
    ? projects.findIndex((project) => project.projectCode === input.projectCode)
    : -1;
  const projectCode = input.projectCode ?? `PROJECT-${Date.now()}`;
  const record: ProjectRecord = {
    projectCode,
    workspaceCode: input.workspaceCode,
    name: input.name.trim(),
    updatedAt: new Date().toISOString(),
  };
  if (existingIndex >= 0) {
    projects = projects.map((project, index) =>
      index === existingIndex ? { ...project, ...record } : project,
    );
  } else {
    projects = [record, ...projects];
  }
  return record;
}

export function reorderMockProjects(workspaceCode: string, projectCodes: string[]) {
  const scoped = projects.filter((project) => project.workspaceCode === workspaceCode);
  const reordered = reorderBySlots(scoped, (project) => project.projectCode, projectCodes);
  let cursor = 0;
  projects = projects.map((project) =>
    project.workspaceCode === workspaceCode ? reordered[cursor++] : project,
  );
}

export function archiveMockProject(projectCode: string) {
  projects = projects.filter((project) => project.projectCode !== projectCode);
}
