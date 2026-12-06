import {
  fromResourceKindCode,
  fromResourceSourceCode,
  type ResourceApiRecord,
} from "@/domain/resource/api";
import type { ResourceRecord } from "@/domain/resource/model";

function toTimestamp(value: number) {
  const timestamp = new Date(value).toISOString();
  if (Number.isNaN(Date.parse(timestamp))) {
    throw new Error("Resource API returned an invalid timestamp");
  }
  return timestamp;
}

export function adaptResourceRecord(record: ResourceApiRecord): ResourceRecord {
  const provenance = record.provenance;
  return {
    allowInheritance: record.allowInheritance,
    attributes: record.attributes,
    category: record.category ?? "",
    createdAt: toTimestamp(record.createdAt),
    description: record.description,
    file: record.file,
    kind: fromResourceKindCode(record.kind),
    name: record.name,
    provenance: {
      agentCode: provenance?.agentCode ?? null,
      agentName: provenance?.agentName ?? null,
      directoryCode: provenance?.directoryCode ?? null,
      directoryName: provenance?.directoryName ?? null,
      producerKind: provenance?.producerKind ?? null,
      projectCode: provenance?.projectCode ?? null,
      projectName: provenance?.projectName ?? null,
      userCode: provenance?.userCode ?? null,
    },
    resourceCode: record.resourceCode,
    sourceKind: fromResourceSourceCode(record.sourceKind),
    updatedAt: toTimestamp(record.updatedAt),
    workspaceCode: record.workspaceCode,
  };
}
