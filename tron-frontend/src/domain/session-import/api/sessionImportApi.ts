import { requestApi } from "@/shared/api/httpClient";
import { getServiceDataSource } from "@/shared/api/serviceConfig";

export type SessionImportProvider = "opencode" | "codex" | "dsh";

export type OnboardingStatus = "PENDING" | "COMPLETED" | "DISMISSED" | "AUTO_SKIPPED";

export type WorkspaceMappingMode = "CREATE" | "EXISTING" | "QUICK_CHAT";

export type DuplicateImportPolicy = "SKIP" | "OVERWRITE";

export type SessionImportJobStatus = "RUNNING" | "COMPLETED" | "CANCELLED" | "FAILED";

export type SessionImportItemStatus = "SUCCEEDED" | "SKIPPED" | "FAILED";

export const sessionImportApiEndpoints = {
  onboardingStatus: "GET /api/v1/session-imports/onboarding-status",
  onboardingDismiss: "POST /api/v1/session-imports/onboarding-dismiss",
  discover: "POST /api/v1/session-imports/discover",
  createJob: "POST /api/v1/session-imports/jobs",
  getJob: "GET /api/v1/session-imports/jobs/{jobId}",
  cancelJob: "POST /api/v1/session-imports/jobs/{jobId}/cancel",
} as const;

export interface DetectedSourceSummary {
  provider: SessionImportProvider;
  available: boolean;
  rootPath: string | null;
  workspaceCount: number;
  sessionCount: number;
}

export interface OnboardingStatusResponse {
  shouldPrompt: boolean;
  status: OnboardingStatus;
  detectedSources: DetectedSourceSummary[];
}

export interface OnboardingDismissPayload {
  action: "DISMISS" | "COMPLETE";
}

export interface DiscoverSessionsPayload {
  workspaceCode?: string;
  providers?: SessionImportProvider[];
}

export interface DiscoverSourceStatus {
  provider: SessionImportProvider;
  available: boolean;
  rootPath: string | null;
  workspaceCount: number;
  sessionCount: number;
  error: string | null;
}

export interface DiscoveredExternalSession {
  externalSessionId: string;
  provider: SessionImportProvider;
  title: string;
  turnCount: number;
  createdAt: number;
  updatedAt: number;
  cwd: string | null;
  alreadyImported: boolean;
  existingTronSessionCode: string | null;
}

export interface DiscoveredWorkspaceGroup {
  groupKey: string;
  displayName: string;
  canonicalPath: string | null;
  isDefaultBucket: boolean;
  providers: SessionImportProvider[];
  suggestedMode: WorkspaceMappingMode;
  matchedDirectoryCode: string | null;
  canRegister: boolean;
  sessions: DiscoveredExternalSession[];
}

export interface DiscoverSessionsResponse {
  workspaceCode: string;
  sources: DiscoverSourceStatus[];
  workspaceGroups: DiscoveredWorkspaceGroup[];
}

export interface SessionImportWorkspaceMapping {
  groupKey: string;
  mode: WorkspaceMappingMode;
  name?: string | null;
  path?: string | null;
  targetDirectoryCode?: string | null;
}

export interface SessionImportSelection {
  provider: SessionImportProvider;
  externalSessionId: string;
  groupKey: string;
}

export interface CreateSessionImportJobPayload {
  workspaceCode: string;
  workspaceMappings: SessionImportWorkspaceMapping[];
  selections: SessionImportSelection[];
  duplicatePolicy?: DuplicateImportPolicy;
}

export interface CreateSessionImportJobResponse {
  jobId: string;
  total: number;
}

export interface SessionImportCreatedWorkspace {
  groupKey: string;
  directoryCode: string;
  name: string;
}

export interface SessionImportJobItem {
  provider: SessionImportProvider;
  externalSessionId: string;
  title: string;
  status: SessionImportItemStatus;
  tronSessionCode: string | null;
  tronWorkspaceCode: string | null;
  boundAgentCode: string | null;
  errorCode: string | null;
  errorMessage: string | null;
}

export interface SessionImportJobResponse {
  jobId: string;
  status: SessionImportJobStatus;
  processed: number;
  total: number;
  succeeded: number;
  skipped: number;
  failed: number;
  currentTitle?: string | null;
  reusedWorkspaceCount?: number;
  createdWorkspaces: SessionImportCreatedWorkspace[];
  items: SessionImportJobItem[];
}

export interface CancelSessionImportJobResponse {
  cancelled: boolean;
}

function isMockMode() {
  return getServiceDataSource("chat") === "mock" && getServiceDataSource("admin") === "mock";
}

const mockJobs = new Map<string, SessionImportJobResponse>();

function buildMockDiscoverResponse(payload: DiscoverSessionsPayload): DiscoverSessionsResponse {
  const now = Date.now();
  const enabledProviders = new Set<SessionImportProvider>(
    payload.providers?.length ? payload.providers : ["opencode", "codex", "dsh"],
  );
  const allGroups: DiscoveredWorkspaceGroup[] = [
    {
      groupKey: "mock:/workspace/tron-harness",
      displayName: "TronHarness",
      canonicalPath: "/workspace/tron-harness",
      isDefaultBucket: false,
      providers: ["codex", "opencode"].filter((p): p is SessionImportProvider => enabledProviders.has(p as SessionImportProvider)),
      suggestedMode: "CREATE" as WorkspaceMappingMode,
      matchedDirectoryCode: null,
      canRegister: true,
      sessions: [
        {
          externalSessionId: "codex-mock-1",
          provider: "codex" as SessionImportProvider,
          title: "Refactor session import pipeline",
          turnCount: 6,
          createdAt: now - 86_400_000,
          updatedAt: now - 3_600_000,
          cwd: "/workspace/tron-harness",
          alreadyImported: false,
          existingTronSessionCode: null,
        },
        {
          externalSessionId: "opencode-mock-1",
          provider: "opencode" as SessionImportProvider,
          title: "Investigate agent switching lock",
          turnCount: 3,
          createdAt: now - 172_800_000,
          updatedAt: now - 7_200_000,
          cwd: "/workspace/tron-harness",
          alreadyImported: true,
          existingTronSessionCode: "sess-mock-existing",
        },
      ].filter((session) => enabledProviders.has(session.provider)),
    },
    {
      groupKey: "mock:default",
      displayName: "Default",
      canonicalPath: null,
      isDefaultBucket: true,
      providers: (["dsh"] as SessionImportProvider[]).filter((p) => enabledProviders.has(p)),
      suggestedMode: "QUICK_CHAT" as WorkspaceMappingMode,
      matchedDirectoryCode: null,
      canRegister: false,
      sessions: (enabledProviders.has("dsh")
        ? [{
          externalSessionId: "dsh-mock-1",
          provider: "dsh" as SessionImportProvider,
          title: "Quick shell troubleshooting",
          turnCount: 2,
          createdAt: now - 259_200_000,
          updatedAt: now - 14_400_000,
          cwd: "/tmp/scratch",
          alreadyImported: false,
          existingTronSessionCode: null,
        }]
        : []),
    },
  ].filter((group) => group.sessions.length > 0);

  return {
    workspaceCode: payload.workspaceCode || "default",
    sources: (["opencode", "codex", "dsh"] as SessionImportProvider[]).map((provider) => {
      const sessions = allGroups.flatMap((group) => group.sessions).filter((session) => session.provider === provider);
      return {
        provider,
        available: sessions.length > 0,
        rootPath: `~/.${provider}`,
        workspaceCount: allGroups.filter((group) => group.providers.includes(provider)).length,
        sessionCount: sessions.length,
        error: null,
      };
    }),
    workspaceGroups: allGroups,
  };
}

export async function fetchSessionImportOnboardingStatus(signal?: AbortSignal): Promise<OnboardingStatusResponse> {
  if (isMockMode()) {
    return {
      shouldPrompt: false,
      status: "AUTO_SKIPPED",
      detectedSources: [
        { provider: "opencode", available: false, rootPath: null, workspaceCount: 0, sessionCount: 0 },
        { provider: "codex", available: false, rootPath: null, workspaceCount: 0, sessionCount: 0 },
        { provider: "dsh", available: false, rootPath: null, workspaceCount: 0, sessionCount: 0 },
      ],
    };
  }
  return requestApi<OnboardingStatusResponse>(sessionImportApiEndpoints.onboardingStatus, { signal });
}

export async function dismissSessionImportOnboarding(
  payload: OnboardingDismissPayload,
  signal?: AbortSignal,
): Promise<void> {
  if (isMockMode()) return;
  await requestApi<unknown>(sessionImportApiEndpoints.onboardingDismiss, {
    body: payload,
    signal,
  });
}

export async function discoverExternalSessions(
  payload: DiscoverSessionsPayload = {},
  signal?: AbortSignal,
): Promise<DiscoverSessionsResponse> {
  if (isMockMode()) {
    return buildMockDiscoverResponse(payload);
  }
  return requestApi<DiscoverSessionsResponse>(sessionImportApiEndpoints.discover, {
    body: payload,
    signal,
  });
}

export async function createSessionImportJob(
  payload: CreateSessionImportJobPayload,
  signal?: AbortSignal,
): Promise<CreateSessionImportJobResponse> {
  if (isMockMode()) {
    const jobId = `mock-job-${Date.now()}`;
    const createdWorkspaces: SessionImportCreatedWorkspace[] = payload.workspaceMappings
      .filter((mapping) => mapping.mode === "CREATE")
      .map((mapping, idx) => ({
        groupKey: mapping.groupKey,
        directoryCode: `dir-mock-${idx + 1}`,
        name: mapping.name?.trim() || mapping.groupKey,
      }));
    const items: SessionImportJobItem[] = payload.selections.map((sel, idx) => ({
      provider: sel.provider,
      externalSessionId: sel.externalSessionId,
      title: sel.externalSessionId,
      status: "SUCCEEDED",
      tronSessionCode: `sess-import-${idx + 1}`,
      tronWorkspaceCode: payload.workspaceCode,
      boundAgentCode: sel.provider,
      errorCode: null,
      errorMessage: null,
    }));
    mockJobs.set(jobId, {
      jobId,
      status: "COMPLETED",
      processed: items.length,
      total: items.length,
      succeeded: items.length,
      skipped: 0,
      failed: 0,
      createdWorkspaces,
      items,
    });
    return { jobId, total: items.length };
  }
  return requestApi<CreateSessionImportJobResponse>(sessionImportApiEndpoints.createJob, {
    body: payload,
    signal,
  });
}

export async function fetchSessionImportJob(
  jobId: string,
  signal?: AbortSignal,
): Promise<SessionImportJobResponse> {
  if (isMockMode()) {
    const existing = mockJobs.get(jobId);
    if (existing) return existing;
    return {
      jobId,
      status: "COMPLETED",
      processed: 0,
      total: 0,
      succeeded: 0,
      skipped: 0,
      failed: 0,
      createdWorkspaces: [],
      items: [],
    };
  }
  return requestApi<SessionImportJobResponse>(sessionImportApiEndpoints.getJob, {
    pathParams: { jobId },
    signal,
  });
}

export async function cancelSessionImportJob(
  jobId: string,
  signal?: AbortSignal,
): Promise<CancelSessionImportJobResponse> {
  if (isMockMode()) {
    return { cancelled: true };
  }
  return requestApi<CancelSessionImportJobResponse>(sessionImportApiEndpoints.cancelJob, {
    pathParams: { jobId },
    signal,
  });
}
