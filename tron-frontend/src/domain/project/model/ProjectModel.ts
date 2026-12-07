export interface ProjectRecord {
  projectCode: string;
  workspaceCode: string;
  name: string;
  sortOrder?: number;
  updatedAt: string;
}

export interface SaveProjectInput {
  projectCode?: string | null;
  workspaceCode: string;
  name: string;
}
