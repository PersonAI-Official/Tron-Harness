import { useCallback, useEffect, useMemo, useRef } from "react";
import { useSearchParams } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { useToast } from "@/components/ui/toast";
import {
  notifyCapabilityResourcesChanged,
  CAPABILITY_RESOURCES_CHANGED,
} from "@/domain/skill/api";
import {
  getCenterCategories,
  getCenterPage,
  installCenterRelease,
  isCenterReleaseUnavailable,
  refreshCenterIndex,
  updateCenterReleases,
  type CenterInstallResult,
  type CenterQuery,
  type CenterStatus,
} from "../api/capabilityCenterApi";
import {
  importCapabilityPack,
  type ImportCapabilityPackResult,
} from "../api/capabilityApi";

export type CenterAction =
  | {
      kind: "install";
      releaseId: string;
      installedVersion: string | null;
      expectedSha256: string;
    }
  | { kind: "import"; file: File };

export interface CenterBatchInstall {
  releaseId: string;
  installedVersion: string | null;
  expectedSha256: string;
  packName?: string;
}

const VALID_STATUSES = new Set<CenterStatus>([
  "all",
  "installed",
  "pending_config",
  "updatable",
  "enabled",
  "disabled",
]);

function parsePositiveInt(value: string | null, fallback: number): number {
  if (!value) return fallback;
  const parsed = Number.parseInt(value, 10);
  return Number.isFinite(parsed) && parsed > 0 ? parsed : fallback;
}

function parseQuery(searchParams: URLSearchParams): CenterQuery {
  const rawStatus = searchParams.get("status");
  const status: CenterStatus =
    rawStatus && VALID_STATUSES.has(rawStatus as CenterStatus)
      ? (rawStatus as CenterStatus)
      : "all";
  return {
    current: parsePositiveInt(searchParams.get("current"), 1),
    size: parsePositiveInt(searchParams.get("size"), 20),
    keyword: searchParams.get("keyword") ?? "",
    category: searchParams.get("category") ?? "",
    source: searchParams.get("source") ?? "",
    status,
  };
}

interface UseCapabilityCenterOptions {
  onLocalImportQueued?: (itemId: string) => void;
}

export function useCapabilityCenter(options?: UseCapabilityCenterOptions) {
  const { t, i18n } = useTranslation("pages");
  const toast = useToast();
  const client = useQueryClient();
  const lock = useRef(false);
  const onLocalImportQueuedRef = useRef(options?.onLocalImportQueued);
  onLocalImportQueuedRef.current = options?.onLocalImportQueued;
  useEffect(() => {
    const changed = () => {
      if (!lock.current)
        void client.invalidateQueries({ queryKey: ["capability-center"] });
    };
    window.addEventListener(CAPABILITY_RESOURCES_CHANGED, changed);
    return () =>
      window.removeEventListener(CAPABILITY_RESOURCES_CHANGED, changed);
  }, [client]);
  const [searchParams, setSearchParams] = useSearchParams();
  const query = useMemo(() => parseQuery(searchParams), [searchParams]);
  const focusPackId = searchParams.get("focus") ?? "";
  const filters = useCallback(
    (patch: Partial<CenterQuery>) => {
      setSearchParams(
        (prev) => {
          const nextQuery: CenterQuery = {
            ...parseQuery(prev),
            ...patch,
            current: patch.current ?? 1,
          };
          const next = new URLSearchParams(prev);
          next.delete("focus");
          if (nextQuery.status && nextQuery.status !== "all") {
            next.set("status", nextQuery.status);
          } else {
            next.delete("status");
          }
          if (nextQuery.keyword) {
            next.set("keyword", nextQuery.keyword);
          } else {
            next.delete("keyword");
          }
          if (nextQuery.category) {
            next.set("category", nextQuery.category);
          } else {
            next.delete("category");
          }
          if (nextQuery.source) {
            next.set("source", nextQuery.source);
          } else {
            next.delete("source");
          }
          if (nextQuery.current > 1) {
            next.set("current", String(nextQuery.current));
          } else {
            next.delete("current");
          }
          if (nextQuery.size !== 20) {
            next.set("size", String(nextQuery.size));
          } else {
            next.delete("size");
          }
          return next;
        },
        { replace: true }
      );
    },
    [setSearchParams]
  );
  const search = useCallback(
    (keyword: string) => filters({ keyword }),
    [filters]
  );
  const page = useQuery({
    queryKey: ["capability-center", "page", i18n.resolvedLanguage, query],
    queryFn: ({ signal }) => getCenterPage(query, signal),
    retry: false,
  });
  const pendingConfigCountQuery = useQuery({
    queryKey: [
      "capability-center",
      "pending-config-count",
      i18n.resolvedLanguage,
      query.keyword,
      query.category,
      query.source,
    ],
    queryFn: ({ signal }) =>
      getCenterPage(
        {
          current: 1,
          size: 1,
          keyword: query.keyword,
          category: query.category,
          source: query.source,
          status: "pending_config",
        },
        signal
      ),
    retry: false,
    enabled: query.status !== "pending_config",
  });
  const pendingConfigCount =
    query.status === "pending_config"
      ? page.data?.total
      : pendingConfigCountQuery.data?.total;
  const updatableCountQuery = useQuery({
    queryKey: [
      "capability-center",
      "updatable-count",
      i18n.resolvedLanguage,
      query.keyword,
      query.category,
      query.source,
    ],
    queryFn: ({ signal }) =>
      getCenterPage(
        {
          current: 1,
          size: 1,
          keyword: query.keyword,
          category: query.category,
          source: query.source,
          status: "updatable",
        },
        signal
      ),
    retry: false,
    enabled: query.status !== "updatable",
  });
  const updatableCount =
    query.status === "updatable"
      ? page.data?.total
      : updatableCountQuery.data?.total;
  const categories = useQuery({
    queryKey: ["capability-center", "categories"],
    queryFn: ({ signal }) => getCenterCategories(signal),
    retry: false,
    staleTime: 60_000,
  });
  useEffect(() => {
    if (
      page.data &&
      query.current > 1 &&
      (query.current - 1) * query.size >= page.data.total
    ) {
      filters({
        current: Math.max(1, Math.ceil(page.data.total / query.size)),
      });
    }
  }, [page.data, query.current, query.size, filters]);
  const notifyInstallSuccess = useCallback(
    (result: CenterInstallResult) => {
      if (result.status === "pending") {
        toast.info(t("capabilityCenter.installQueuedNotice"));
        return;
      }
      const key = !result.enabled
        ? "installedDisabledNotice"
        : "installedNotice";
      toast.success(t(`capabilityCenter.${key}`));
    },
    [t, toast]
  );
  const settleAction = useCallback(
    async (
      result: { status?: string } | undefined,
      error: unknown
    ) => {
      const pending = result?.status === "pending";
      // Reconcile even after a partial runtime failure; never leave an optimistic installed state.
      if (!pending) {
        notifyCapabilityResourcesChanged();
        window.dispatchEvent(new Event("tron:navigation-updated"));
      }
      await Promise.all([
        client.invalidateQueries({ queryKey: ["capability-queue"] }),
        client.invalidateQueries({
          queryKey: ["capability-center"],
          predicate: (query) =>
            !isCenterReleaseUnavailable(error) || query.queryKey[1] !== "detail",
        }),
      ]);
    },
    [client]
  );
  const mutation = useMutation({
    mutationFn: async (action: CenterAction) => {
      if (action.kind === "install")
        return installCenterRelease(
          action.releaseId,
          action.installedVersion,
          action.expectedSha256
        );
      const result = await importCapabilityPack(action.file);
      if (result.status === "failed") {
        // Route immediate import failures through the mutation error path so
        // callers keep the confirm dialog open and can show the real reason.
        throw new Error(
          result.error?.trim() || t("capabilityCenter.operationFailed")
        );
      }
      return result;
    },
    onSuccess: (result, action) => {
      if (action.kind === "install") {
        notifyInstallSuccess(result as CenterInstallResult);
        return;
      }
      const importResult = result as ImportCapabilityPackResult;
      if (importResult.status === "failed") {
        toast.error(
          importResult.error?.trim() || t("capabilityCenter.operationFailed"),
          { title: t("capabilityCenter.operationFailed") }
        );
        return;
      }
      if (importResult.status === "pending") {
        if (importResult.itemId) {
          onLocalImportQueuedRef.current?.(importResult.itemId);
        }
        toast.info(t("capabilityCenter.importQueuedNotice"));
        return;
      }
      toast.success(
        t(
          importResult.enabled
            ? "capabilityCenter.installedNotice"
            : "capabilityCenter.importedNotice"
        )
      );
    },
    onError: (error) =>
      toast.error(error.message, {
        title: t("capabilityCenter.operationFailed"),
      }),
    onSettled: async (result, error) => {
      await settleAction(
        result != null && "status" in result ? result : undefined,
        error
      );
    },
  });
  const batchMutation = useMutation({
    mutationFn: (installs: CenterBatchInstall[]) =>
      updateCenterReleases(
        installs.map((install) => ({
          releaseId: install.releaseId,
          expectedInstalledVersion: install.installedVersion,
          expectedSha256: install.expectedSha256,
        }))
      ),
    onSuccess: (result, installs) => {
      toast.info(
        t("capabilityCenter.batchUpdateQueuedNotice", {
          count: result.enqueued.length || installs.length,
        })
      );
    },
    onError: (error) =>
      toast.error(error.message, {
        title: t("capabilityCenter.batchUpdateFailed"),
      }),
    onSettled: async (result) => {
      const pending =
        result != null &&
        "status" in result &&
        result.status === "pending";
      if (!pending) {
        notifyCapabilityResourcesChanged();
        window.dispatchEvent(new Event("tron:navigation-updated"));
      }
      await Promise.all([
        client.invalidateQueries({ queryKey: ["capability-queue"] }),
        client.invalidateQueries({ queryKey: ["capability-center"] }),
      ]);
    },
  });
  const installRelease = useCallback(
    async (
      releaseId: string,
      installedVersion: string | null,
      expectedSha256: string
    ) => {
      let result: CenterInstallResult | undefined;
      let failure: unknown = null;
      try {
        result = await installCenterRelease(
          releaseId,
          installedVersion,
          expectedSha256
        );
        notifyInstallSuccess(result);
        return { ok: true as const, result };
      } catch (error) {
        failure = error;
        toast.error(error instanceof Error ? error.message : String(error), {
          title: t("capabilityCenter.operationFailed"),
        });
        return { ok: false as const, error };
      } finally {
        await settleAction(result, failure);
      }
    },
    [notifyInstallSuccess, settleAction, t, toast]
  );
  const execute = async (action: CenterAction) => {
    if (lock.current) return { ok: false as const, error: null };
    lock.current = true;
    try {
      const result = await mutation.mutateAsync(action);
      return { ok: true as const, result };
    } catch (error) {
      return { ok: false as const, error };
    } finally {
      lock.current = false;
    }
  };
  const updateMany = async (installs: CenterBatchInstall[]) => {
    if (lock.current) return { ok: false as const, error: null };
    lock.current = true;
    try {
      const result = await batchMutation.mutateAsync(installs);
      return { ok: true as const, result };
    } catch (error) {
      return { ok: false as const, error };
    } finally {
      lock.current = false;
    }
  };
  const refresh = async () => {
    try {
      await refreshCenterIndex();
    } catch (error) {
      if (error instanceof Error) {
        toast.error(error.message, { title: t("capabilityCenter.loadFailed") });
      }
    } finally {
      await client.invalidateQueries({ queryKey: ["capability-center"] });
    }
  };
  return {
    query,
    focusPackId,
    filters,
    search,
    page,
    pendingConfigCount,
    updatableCount,
    categories,
    mutation,
    execute,
    installRelease,
    updateMany,
    batchUpdatePending: batchMutation.isPending,
    refresh,
  };
}
