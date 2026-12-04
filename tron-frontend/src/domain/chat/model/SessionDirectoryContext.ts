export interface SessionDirectoryContext {
  configuredDirectory: string;
  workingDirectory: string | null;
  repositoryRoot: string | null;
  branchName: string | null;
  headCommit: string | null;
  worktreePath: string | null;
  isWorktree: boolean;
  status: "Ready" | "NotGit" | "MissingDirectory" | "Unavailable";
}

export interface SessionSubdirectoryItem {
  name: string;
  path: string;
  branchName: string | null;
  headCommit: string | null;
  worktreePath: string | null;
  isWorktree: boolean;
  status: "Ready" | "NotGit" | "MissingDirectory" | "Unavailable";
}

export interface SessionDirectoryItem {
  name: string;
  path: string;
  directoryCode: string | null;
  isPrimary: boolean;
  branchName: string | null;
  headCommit: string | null;
  worktreePath: string | null;
  isWorktree: boolean;
  status: "Ready" | "NotGit" | "MissingDirectory" | "Unavailable";
  subdirectories?: SessionSubdirectoryItem[];
}

export interface SessionDirectoryContextData {
  projectCode: string | null;
  workingDirectory: string | null;
  workingDirectoryInfo?: SessionDirectoryContext | null;
  directories?: SessionDirectoryItem[];
}

export interface SessionWorkspace {
  name: string;
  path: string;
  directoryCode: string | null;
  isPrimary: boolean;
}

export interface SessionWorkspaces {
  workspaces: SessionWorkspace[];
}
