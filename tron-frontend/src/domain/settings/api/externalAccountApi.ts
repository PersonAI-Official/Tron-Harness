import { isApiError, requestApi } from "@/shared/api/httpClient";

export interface ExternalAccountScope {
  id: string;
  name: string;
  description?: string;
}

export interface ExternalAccountRequiredPack {
  packId: string;
  packName: string;
  scopes: string[];
  required: boolean;
}

export type ExternalAccountCredentialSource =
  | "hostVault"
  | "environment"
  | "managed"
  | "unconfigured";

export interface ExternalAccountProviderView {
  providerId: string;
  accountKind: string;
  displayName: string;
  packId: string;
  packName: string;
  engineReady: boolean;
  /** Synthesized entry for a provider whose pack is disabled or uninstalled. */
  orphan: boolean;
  scopes: ExternalAccountScope[];
  requiredByPacks: ExternalAccountRequiredPack[];
  clientCredentialsConfigured: boolean;
  clientId: string | null;
  hasClientSecret: boolean;
  clientSecretRequired: boolean;
  clientCredentialsSource: ExternalAccountCredentialSource;
  redirectUri: string;
}

export interface SaveProviderCredentialsInput {
  clientId: string;
  clientSecret?: string;
}

export type ExternalAccountStatus = "CONNECTED" | "AUTH_REQUIRED" | "REVOKED";

export interface ExternalAccountUsedByPack {
  packId: string;
  packName: string;
}

export interface ExternalAccountView {
  accountCode: string;
  accountKind: string;
  providerId: string;
  displayName: string;
  displayLabel: string;
  isDefault: boolean;
  status: ExternalAccountStatus;
  grantedScopes: string[];
  lastError: string | null;
  createdAt: number;
  updatedAt: number;
  usedByPacks: ExternalAccountUsedByPack[];
}

export interface ExternalAccountAuthorizationSession {
  sessionId: string;
  authorizeUrl: string;
  expiresAt: number;
}

export interface StartExternalAccountAuthorizationInput {
  providerId: string;
  requestedScopes?: string[];
  targetAccountCode?: string | null;
  signal?: AbortSignal;
}

export type ExternalAccountAuthorizationStatus =
  | "PENDING"
  | "COMPLETED"
  | "FAILED"
  | "EXPIRED";

export interface ExternalAccountAuthorizationState {
  sessionId: string;
  status: ExternalAccountAuthorizationStatus;
  account: ExternalAccountView | null;
  errorMessage: string | null;
}

export interface DisconnectExternalAccountResult {
  accountCode: string;
  disconnected: boolean;
}

/** Error code of HTTP 409 when the provider refused to revoke the account's tokens. */
export const EXTERNAL_ACCOUNT_REVOKE_FAILED = "EXTERNAL_ACCOUNT_REVOKE_FAILED";

/** `data` of the 409 revoke failure; `force=true` is allowed only when `forceAvailable`. */
export interface ExternalAccountRevokeFailure {
  accountCode: string;
  forceAvailable: boolean;
  reason: string;
}

export const externalAccountApiEndpoints = {
  providers: "GET /api/v1/external-accounts/providers",
  list: "GET /api/v1/external-accounts",
  startAuthorization: "POST /api/v1/external-accounts/authorizations",
  authorization: "GET /api/v1/external-accounts/authorizations/{sessionId}",
} as const;

function accountEndpoint(accountCode: string, suffix: string, method: string) {
  return `${method} /api/v1/external-accounts/${encodeURIComponent(accountCode)}${suffix}`;
}

function asArray<T>(value: T[] | null | undefined): T[] {
  return Array.isArray(value) ? value : [];
}

/** Providers may come from a newer backend with optional fields; keep the arrays usable. */
function providerCredentialsEndpoint(providerId: string) {
  return `/api/v1/external-accounts/providers/${encodeURIComponent(providerId)}/credentials`;
}

function normalizeProvider(raw: ExternalAccountProviderView): ExternalAccountProviderView {
  const source: ExternalAccountCredentialSource =
    raw.clientCredentialsSource === "hostVault"
    || raw.clientCredentialsSource === "environment"
    || raw.clientCredentialsSource === "managed"
      ? raw.clientCredentialsSource
      : "unconfigured";
  return {
    ...raw,
    engineReady: raw.engineReady === true,
    orphan: raw.orphan === true,
    scopes: asArray(raw.scopes).filter((scope) => typeof scope?.id === "string"),
    requiredByPacks: asArray(raw.requiredByPacks).map((pack) => ({
      ...pack,
      scopes: asArray(pack.scopes),
      required: pack.required === true,
    })),
    clientCredentialsConfigured: raw.clientCredentialsConfigured === true,
    clientId: typeof raw.clientId === "string" && raw.clientId ? raw.clientId : null,
    hasClientSecret: raw.hasClientSecret === true,
    clientSecretRequired: raw.clientSecretRequired === true,
    clientCredentialsSource: source,
    redirectUri: typeof raw.redirectUri === "string" ? raw.redirectUri : "",
  };
}

function normalizeAccount(raw: ExternalAccountView): ExternalAccountView {
  return {
    ...raw,
    grantedScopes: asArray(raw.grantedScopes),
    usedByPacks: asArray(raw.usedByPacks),
    lastError: typeof raw.lastError === "string" ? raw.lastError : null,
    isDefault: raw.isDefault === true,
  };
}

/**
 * Residual entry for an account whose providing pack is disabled or uninstalled:
 * no engine, no declared scopes and no pack that still requires it. Such an
 * entry only supports disconnecting or making its accounts default.
 */
export function isOrphanProvider(provider: ExternalAccountProviderView): boolean {
  return provider.orphan === true;
}

/** Reads the 409 `EXTERNAL_ACCOUNT_REVOKE_FAILED` payload, tolerating missing fields. */
export function readRevokeFailure(error: unknown): ExternalAccountRevokeFailure | null {
  if (!isApiError(error) || error.status !== 409) return null;
  const data = error.data;
  if (!data || typeof data !== "object") return null;
  const record = data as Record<string, unknown>;
  const forceAvailable = record.forceAvailable === true;
  if (error.code !== EXTERNAL_ACCOUNT_REVOKE_FAILED && !forceAvailable) return null;
  return {
    accountCode: typeof record.accountCode === "string" ? record.accountCode : "",
    forceAvailable,
    reason: typeof record.reason === "string" && record.reason ? record.reason : error.message,
  };
}

export async function listProviders(signal?: AbortSignal) {
  const data = await requestApi<{ providers: ExternalAccountProviderView[] }>(
    externalAccountApiEndpoints.providers,
    { signal },
  );
  return (data?.providers ?? []).map(normalizeProvider);
}

export async function listAccounts(signal?: AbortSignal) {
  const data = await requestApi<{ accounts: ExternalAccountView[] }>(
    externalAccountApiEndpoints.list,
    { signal },
  );
  return (data?.accounts ?? []).map(normalizeAccount);
}

export function startAuthorization(input: StartExternalAccountAuthorizationInput) {
  return requestApi<ExternalAccountAuthorizationSession>(externalAccountApiEndpoints.startAuthorization, {
    body: {
      providerId: input.providerId,
      requestedScopes: input.requestedScopes,
      targetAccountCode: input.targetAccountCode ?? null,
    },
    signal: input.signal,
  });
}

export function getAuthorization(sessionId: string, signal?: AbortSignal) {
  return requestApi<ExternalAccountAuthorizationState>(externalAccountApiEndpoints.authorization, {
    pathParams: { sessionId },
    signal,
  });
}

export function setDefault(accountCode: string) {
  return requestApi<ExternalAccountView>(accountEndpoint(accountCode, "/default", "PATCH"), { body: {} });
}

/** `force` drops the local account when the provider could not revoke its tokens (HTTP 409 otherwise). */
export function disconnect(accountCode: string, options: { force?: boolean; signal?: AbortSignal } = {}) {
  return requestApi<DisconnectExternalAccountResult>(accountEndpoint(accountCode, "", "DELETE"), {
    queryParams: { force: options.force ?? false },
    signal: options.signal,
  });
}

export async function saveProviderCredentials(
  providerId: string,
  input: SaveProviderCredentialsInput,
) {
  const body: { clientId: string; clientSecret?: string } = {
    clientId: input.clientId,
  };
  if (input.clientSecret && input.clientSecret.trim()) {
    body.clientSecret = input.clientSecret;
  }
  const data = await requestApi<ExternalAccountProviderView>(
    `PUT ${providerCredentialsEndpoint(providerId)}`,
    { body },
  );
  return normalizeProvider(data);
}

export async function clearProviderCredentials(providerId: string) {
  const data = await requestApi<ExternalAccountProviderView>(
    `DELETE ${providerCredentialsEndpoint(providerId)}`,
  );
  return normalizeProvider(data);
}
