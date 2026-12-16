import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { LoaderCircle, RotateCcw } from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Field, TextInput } from "@/components/forms";
import { useToast } from "@/components/ui/toast";
import {
  getCenterSettings,
  updateCenterSettings,
} from "../api/capabilityCenterApi";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
}

export function CapabilityCenterSettingsDialog({ open, onOpenChange }: Props) {
  const { t } = useTranslation("pages");
  const toast = useToast();
  const client = useQueryClient();
  const text = (key: string) => t(`capabilityCenter.settings.${key}`);

  const settingsQuery = useQuery({
    queryKey: ["capability-center", "settings"],
    queryFn: ({ signal }) => getCenterSettings(signal),
    enabled: open,
    retry: false,
  });

  const [registryUrl, setRegistryUrl] = useState("");
  const [mirrorBaseUrl, setMirrorBaseUrl] = useState("");
  const [indexTtlSeconds, setIndexTtlSeconds] = useState("600");
  const [formError, setFormError] = useState<string | null>(null);

  useEffect(() => {
    if (!open || !settingsQuery.data) return;
    setRegistryUrl(settingsQuery.data.registryUrl);
    setMirrorBaseUrl(settingsQuery.data.mirrorBaseUrl);
    setIndexTtlSeconds(String(settingsQuery.data.indexTtlSeconds));
    setFormError(null);
  }, [open, settingsQuery.data]);

  const saveMutation = useMutation({
    mutationFn: () => {
      const trimmedTtl = indexTtlSeconds.trim();
      const parsedTtl = /^\d+$/.test(trimmedTtl)
        ? Number.parseInt(trimmedTtl, 10)
        : Number.NaN;
      if (!Number.isFinite(parsedTtl) || parsedTtl < 30 || parsedTtl > 86400) {
        return Promise.reject(new Error(text("ttlRangeError")));
      }
      return updateCenterSettings({
        revision: settingsQuery.data?.revision,
        registryUrl: registryUrl.trim(),
        mirrorBaseUrl: mirrorBaseUrl.trim(),
        indexTtlSeconds: parsedTtl,
      });
    },
    onSuccess: async () => {
      toast.success(text("savedNotice"));
      await client.invalidateQueries({ queryKey: ["capability-center"] });
      onOpenChange(false);
    },
    onError: (error) => {
      setFormError(error instanceof Error ? error.message : text("saveFailed"));
    },
  });

  const busy = saveMutation.isPending;
  const data = settingsQuery.data;

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!busy) onOpenChange(next);
      }}
    >
      <DialogContent className="sm:max-w-lg" showCloseButton={!busy}>
        <DialogHeader>
          <DialogTitle>{text("title")}</DialogTitle>
          <DialogDescription>{text("description")}</DialogDescription>
        </DialogHeader>

        {settingsQuery.isLoading ? (
          <div
            role="status"
            className="flex items-center gap-2 py-6 text-sm text-[var(--color-on-surface-variant)]"
          >
            <LoaderCircle
              size={16}
              className="animate-spin motion-reduce:animate-none"
            />
            {t("capabilityCenter.loading")}
          </div>
        ) : settingsQuery.isError ? (
          <div role="alert" className="space-y-3 py-2">
            <p className="text-sm text-[var(--color-error)]">
              {settingsQuery.error.message}
            </p>
            <Button
              variant="outline"
              size="sm"
              onClick={() => void settingsQuery.refetch()}
            >
              {t("capabilityCenter.retry")}
            </Button>
          </div>
        ) : (
          <div className="space-y-4">
            <Field
              label={text("registryUrl")}
              required
              hint={text("registryUrlHint")}
              actions={
                data &&
                !data.registryUrlOverriddenByEnv &&
                registryUrl !== data.defaultRegistryUrl ? (
                  <Button
                    type="button"
                    variant="ghost"
                    size="sm"
                    className="h-6 px-2 text-xs"
                    disabled={busy}
                    onClick={() => {
                      setRegistryUrl(data.defaultRegistryUrl);
                      setFormError(null);
                    }}
                  >
                    <RotateCcw size={12} aria-hidden="true" />
                    {text("resetDefault")}
                  </Button>
                ) : undefined
              }
            >
              <TextInput
                value={registryUrl}
                disabled={busy || Boolean(data?.registryUrlOverriddenByEnv)}
                placeholder={data?.defaultRegistryUrl}
                onChange={(e) => {
                  setRegistryUrl(e.target.value);
                  setFormError(null);
                }}
              />
              {data?.registryUrlOverriddenByEnv && (
                <p className="mt-1 text-xs text-[var(--color-warning)]">
                  {text("envOverridden")} (TRON_CAPABILITY_REGISTRY_URL)
                </p>
              )}
            </Field>

            <Field
              label={text("mirrorBaseUrl")}
              hint={text("mirrorBaseUrlHint")}
            >
              <TextInput
                value={mirrorBaseUrl}
                disabled={busy || Boolean(data?.mirrorBaseUrlOverriddenByEnv)}
                placeholder="https://gh-proxy.com"
                onChange={(e) => {
                  setMirrorBaseUrl(e.target.value);
                  setFormError(null);
                }}
              />
              {data?.mirrorBaseUrlOverriddenByEnv && (
                <p className="mt-1 text-xs text-[var(--color-warning)]">
                  {text("envOverridden")} (TRON_CAPABILITY_MIRROR_URL)
                </p>
              )}
            </Field>

            <Field
              label={text("indexTtlSeconds")}
              hint={text("indexTtlSecondsHint")}
            >
              <TextInput
                type="number"
                min={30}
                max={86400}
                step={30}
                value={indexTtlSeconds}
                disabled={busy}
                onChange={(e) => {
                  setIndexTtlSeconds(e.target.value);
                  setFormError(null);
                }}
              />
            </Field>

            {formError && (
              <p
                role="alert"
                className="break-words text-sm text-[var(--color-error)]"
              >
                {formError}
              </p>
            )}
          </div>
        )}

        <DialogFooter>
          <Button
            variant="outline"
            disabled={busy}
            onClick={() => onOpenChange(false)}
          >
            {t("capabilityCenter.cancel")}
          </Button>
          <Button
            data-dialog-primary
            disabled={busy || settingsQuery.isLoading || settingsQuery.isError}
            onClick={() => saveMutation.mutate()}
          >
            {busy && (
              <LoaderCircle
                size={16}
                aria-hidden="true"
                className="animate-spin motion-reduce:animate-none"
              />
            )}
            {text("save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
