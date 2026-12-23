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
  type CenterQuery,
  type CenterStatus,
} from "../api/capabilityCenterApi";
import { importCapabilityPack } from "../api/capabilityApi";

export type CenterAction =
  | {
      kind: "install";
      releaseId: string;
      installedVersion: string | null;
      expectedSha256: string;
    }
  | { kind: "import"; file: File };

const VALID_STATUSES = new Set<CenterStatus>([
  "all",
  "installed",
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

export function useCapabilityCenter() {
  const { t, i18n } = useTranslation("pages");
  const toast = useToast();
  const client = useQueryClient();
  const lock = useRef(false);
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
  const mutation = useMutation({
    mutationFn: async (action: CenterAction) => {
      if (action.kind === "install")
        return installCenterRelease(
          action.releaseId,
          action.installedVersion,
          action.expectedSha256
        );
      return importCapabilityPack(action.file);
    },
    onSuccess: (result, action) => {
      if (action.kind === "install") {
        if ("status" in result && result.status === "pending") {
          toast.info(t("capabilityCenter.installQueuedNotice"));
          return;
        }
        const key =
          "enabled" in result && !result.enabled
            ? "installedDisabledNotice"
            : "installedNotice";
        toast.success(t(`capabilityCenter.${key}`));
        return;
      }
      toast.success(t("capabilityCenter.importedNotice"));
    },
    onError: (error) =>
      toast.error(error.message, {
        title: t("capabilityCenter.operationFailed"),
      }),
    onSettled: async (result, error, action) => {
      const pending =
        action.kind === "install" &&
        result != null &&
        "status" in result &&
        result.status === "pending";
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
  });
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
    filters,
    search,
    page,
    categories,
    mutation,
    execute,
    refresh,
  };
}
