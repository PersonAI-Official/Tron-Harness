import { useCallback, useEffect, useMemo, useRef } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { useTabVisibility } from "@/components/editable-tabs";
import { useToast } from "@/components/ui/toast";
import { notifyCapabilityResourcesChanged } from "@/domain/skill/api";
import type { CenterPack } from "../api/capabilityCenterApi";
import {
  enqueueCapabilityOperation,
  getCapabilityQueue,
  type CapabilityOperationLog,
  type CapabilityQueueOperation,
} from "../api/capabilityQueueApi";

const QUEUE_KEY = ["capability-queue"] as const;
const CENTER_KEY = ["capability-center"] as const;

/** Backend `uninstall_pack` code for a package still pinned by unfinished runs or dependents. */
export const DURABLE_PACK_IN_USE = "101031002";

interface EnqueueInput {
  packId: string;
  packName: string;
  operation: CapabilityQueueOperation;
  force: boolean;
}

interface UseCapabilityQueueOptions {
  onForceUninstallRequired?: (entry: CapabilityOperationLog) => void;
}

export function useCapabilityQueue(options?: UseCapabilityQueueOptions) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const client = useQueryClient();
  const active = useTabVisibility();
  const onForceUninstallRequiredRef = useRef(options?.onForceUninstallRequired);
  onForceUninstallRequiredRef.current = options?.onForceUninstallRequired;
  const localImportIdsRef = useRef<Set<string>>(new Set());
  const markLocalImport = useCallback((itemId: string) => {
    if (itemId) localImportIdsRef.current.add(itemId);
  }, []);
  const query = useQuery({
    queryKey: QUEUE_KEY,
    queryFn: ({ signal }) => getCapabilityQueue(signal),
    retry: false,
    refetchInterval: (current) =>
      active && (current.state.data?.items.length ?? 0) > 0 ? 2000 : false,
  });
  // Background execution finishes while the user may be elsewhere. Watching the
  // log lets the open page refresh pack state and navigation exactly once per
  // completed operation instead of polling the center list.
  const seenLogIds = useRef<Set<string> | null>(null);
  useEffect(() => {
    const log = query.data?.log;
    if (!log) return;
    const ids = new Set(log.map((entry) => entry.id));
    const previous = seenLogIds.current;
    seenLogIds.current = ids;
    if (!previous) return;
    const finished = log.filter((entry) => !previous.has(entry.id));
    if (finished.length === 0) return;
    for (const entry of finished) {
      if (entry.operation === "install") {
        const isLocalImport = localImportIdsRef.current.delete(entry.id);
        if (entry.succeeded) {
          toast.success(
            t(
              isLocalImport
                ? "capabilityCenter.importedNotice"
                : "capabilityCenter.installedNotice"
            )
          );
        } else {
          toast.error(entry.error ?? t("capabilityCenter.queue.failed"), {
            title: t("capabilityCenter.operationFailed"),
          });
        }
      } else if (entry.operation === "uninstall") {
        if (entry.succeeded) {
          toast.success(t("capabilityCenter.uninstalledNotice"));
        } else if (entry.errorCode === DURABLE_PACK_IN_USE) {
          onForceUninstallRequiredRef.current?.(entry);
        } else {
          toast.error(entry.error ?? t("capabilityCenter.queue.failed"), {
            title: t("capabilityCenter.operationFailed"),
          });
        }
      } else if (entry.operation === "enable" || entry.operation === "disable") {
        if (entry.succeeded) {
          toast.success(
            t(
              `capabilityCenter.${
                entry.operation === "enable" ? "enabledNotice" : "disabledNotice"
              }`
            )
          );
        } else {
          toast.error(entry.error ?? t("capabilityCenter.queue.failed"), {
            title: t("capabilityCenter.operationFailed"),
          });
        }
      }
    }
    notifyCapabilityResourcesChanged();
    window.dispatchEvent(new Event("tron:navigation-updated"));
    void client.invalidateQueries({ queryKey: CENTER_KEY });
  }, [query.data, client, t, toast]);
  const mutation = useMutation({
    mutationFn: (input: EnqueueInput) => enqueueCapabilityOperation(input),
    onSuccess: (result, input) => {
      if (result.status === "succeeded") {
        const notice =
          input.operation === "uninstall"
            ? "uninstalledNotice"
            : input.operation === "install"
            ? "installedNotice"
            : input.operation === "enable"
            ? "enabledNotice"
            : "disabledNotice";
        toast.success(t(`capabilityCenter.${notice}`));
        notifyCapabilityResourcesChanged();
        window.dispatchEvent(new Event("tron:navigation-updated"));
      } else if (result.status === "failed") {
        if (
          input.operation === "uninstall" &&
          result.code === DURABLE_PACK_IN_USE
        ) {
          return;
        }
        toast.error(result.error ?? t("capabilityCenter.queue.failed"), {
          title: t("capabilityCenter.operationFailed"),
        });
      } else {
        toast.info(t("capabilityCenter.queue.queuedNotice"));
      }
    },
    onError: (error) =>
      toast.error(error.message, {
        title: t("capabilityCenter.queue.enqueueFailed"),
      }),
    onSettled: async () => {
      await Promise.all([
        client.invalidateQueries({ queryKey: QUEUE_KEY }),
        client.invalidateQueries({ queryKey: CENTER_KEY }),
      ]);
    },
  });
  const pendingItemsByPack = useMemo(
    () =>
      new Map(
        (query.data?.items ?? []).map((item) => [item.packId, item] as const)
      ),
    [query.data?.items]
  );
  const pendingPackIds = useMemo(
    () => new Set(pendingItemsByPack.keys()),
    [pendingItemsByPack]
  );
  const enqueue = useCallback(
    (
      pack: Pick<CenterPack, "packId" | "name">,
      operation: CapabilityQueueOperation,
      force = false
    ) =>
      mutation.mutateAsync({
        packId: pack.packId,
        packName: pack.name,
        operation,
        force,
      }),
    [mutation]
  );
  const toggle = useCallback(
    (pack: Pick<CenterPack, "packId" | "name" | "enabled">) => {
      if (mutation.isPending) return;
      void enqueue(pack, pack.enabled ? "disable" : "enable").catch(() => {});
    },
    [enqueue, mutation.isPending]
  );
  const uninstall = useCallback(
    (pack: Pick<CenterPack, "packId" | "name">, force = false) =>
      enqueue(pack, "uninstall", force),
    [enqueue]
  );
  return {
    query,
    toggle,
    uninstall,
    markLocalImport,
    pending: mutation.isPending,
    pendingPackIds,
    pendingItemsByPack,
  };
}
