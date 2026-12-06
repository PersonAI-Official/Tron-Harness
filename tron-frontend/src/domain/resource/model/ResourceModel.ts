export type ResourceKind = "FILE" | "IMAGE" | "PDF";

export type ResourceSourceKind = "LOCAL" | "INHERITED" | "OVERRIDE";

export type ResourceProducerKind = "MANUAL" | "AGENT" | "SYSTEM";

export interface ResourceProvenance {
  producerKind: ResourceProducerKind | null;
  userCode: string | null;
  agentCode: string | null;
  agentName: string | null;
  projectCode: string | null;
  projectName: string | null;
  directoryCode: string | null;
  directoryName: string | null;
}

export interface ResourceFileRecord {
  fileName: string;
  fileExtension: string;
  byteSize: number;
}

export interface ResourceRecord {
  workspaceCode: string;
  resourceCode: string;
  kind: ResourceKind;
  name: string;
  description: string;
  category: string;
  provenance: ResourceProvenance;
  sourceKind: ResourceSourceKind;
  allowInheritance: boolean;
  file: ResourceFileRecord | null;
  attributes: Record<string, unknown> | null;
  createdAt: string;
  updatedAt: string;
}
