export type PromptCategory = "SYSTEM" | "DEVELOPER" | "PERSONA" | "AGENT_ROLE" | "TOOL" | "TEMPLATE" | "ACTION";
export type PromptVariableType = "STRING" | "NUMBER" | "BOOLEAN" | "JSON";
export type PromptVariableSourceKind = "MANAGED" | "RUNTIME";
export type PromptRuntimeProvider =
  | "AGENT_VISIBLE_DOMAINS"
  | "CHAT_USER_MESSAGE"
  | "CHAT_USER_LANGUAGE"
  | "TERMINAL_EXPLAIN_COMMAND"
  | "TERMINAL_EXPLAIN_OUTPUT"
  | "TERMINAL_CURRENT_COMMAND"
  | "TERMINAL_USER_REQUEST"
  | "TASK_CONTEXT"
  | "RAG_TREE_TITLE"
  | "RAG_TREE_SOURCE_TEXT"
  | "RAG_TREE_CHILD_SUMMARIES";

export interface PromptVariable {
  name: string;
  type: PromptVariableType;
  description: string;
  sourceKind: PromptVariableSourceKind;
  managedVariableKey: string | null;
  runtimeProvider: PromptRuntimeProvider | null;
}

export type PromptParameter = PromptVariable;

export interface PromptAnalyzedVariable {
  name: string;
  type: PromptVariableType;
}

export interface PromptRecord {
  promptCode: string;
  displayName: string;
  category: PromptCategory;
  promptBody: string;
  description: string | null;
  enabled: boolean;
  variables: PromptVariable[];
  builtIn?: boolean;
  runtimeRequired?: boolean;
  catalogKey?: string | null;
  version: number;
  createdAt: string;
  updatedAt: string;
}

export interface PromptPage<T> {
  current: number;
  size: number;
  total: number;
  records: T[];
}

export interface PromptPageQuery {
  current: number;
  size: number;
  search?: string;
  category?: PromptCategory;
  enabled?: boolean;
}

export interface PromptCreatePayload {
  displayName: string;
  category: PromptCategory;
  promptBody: string;
  description: string;
  enabled: boolean;
  variables: PromptVariable[];
}

export interface PromptUpdatePayload {
  promptCode: string;
  expectedVersion: number;
  displayName: string;
  promptBody: string;
  description: string;
  enabled: boolean;
  variables: PromptVariable[];
}

export interface PromptDetailPayload {
  promptCode: string;
}

export interface PromptDuplicatePayload extends PromptDetailPayload {
  targetCategory: PromptCategory;
}

export interface PromptAnalyzeResult {
  variables: PromptAnalyzedVariable[];
  invalidVariables: string[];
}
