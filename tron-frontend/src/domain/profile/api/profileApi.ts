import { requestApi } from "@/shared/api/httpClient";

export interface LocalProfile {
  profileId: string;
  displayName: string;
  avatarUrl: string | null;
  active: boolean;
}

export function fetchBootstrapProfileStatus(signal?: AbortSignal) {
  return requestApi<{ timeZone: string; activeProfile: LocalProfile }>("GET /api/v1/bootstrap/status", { signal });
}

export function updateProfileTimeZone(timeZone: string) {
  return requestApi<{ timeZone: string }>("PATCH /api/v1/profiles/active/preferences", { body: { timeZone } });
}

type Result = { profileId: string };
export const profiles = {
  list: () => requestApi<LocalProfile[]>("GET /api/v1/profiles"),
  save: ({ profileId, displayName, avatarUrl }: LocalProfile) => {
    const body = { displayName, avatarUrl };
    return profileId
      ? requestApi<Result>("PATCH /api/v1/profiles/{profileId}", { body, pathParams: { profileId } })
      : requestApi<Result>("POST /api/v1/profiles", { body });
  },
  activate: (profileId: string) => requestApi<Result>("POST /api/v1/profiles/{profileId}/activate", { pathParams: { profileId } }),
  remove: (profileId: string) => requestApi<Result>("DELETE /api/v1/profiles/{profileId}", { pathParams: { profileId } }),
};
