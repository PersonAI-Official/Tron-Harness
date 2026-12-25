import { useEffect, useState } from "react";
import { useMutation } from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { ExternalLink, LoaderCircle, Star } from "lucide-react";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Button } from "@/components/ui/button";
import { Badge } from "@/components/ui/badge";
import { Field, SelectInput, TextInput } from "@/components/forms";
import { SelectItem } from "@/components/ui/select";
import { useLocaleFormatters } from "@/shared/hooks/useLocaleFormatters";
import {
  inspectGithubRepo,
  type CenterPack,
  type GithubRepoInspection,
} from "../api/capabilityCenterApi";
import { formatByteSize, safeGithubRepoUrl } from "../model/platformLabels";

interface Props {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onReviewPack: (pack: CenterPack) => void;
}

export function GithubInstallDialog({
  open,
  onOpenChange,
  onReviewPack,
}: Props) {
  const { t, i18n } = useTranslation("pages");
  const { formatNumber } = useLocaleFormatters();
  const text = (key: string) => t(`capabilityCenter.githubInstall.${key}`);

  const [repoInput, setRepoInput] = useState("");
  const [inspection, setInspection] = useState<GithubRepoInspection | null>(
    null
  );
  const [selectedReleaseId, setSelectedReleaseId] = useState("");
  const [errorMessage, setErrorMessage] = useState<string | null>(null);

  useEffect(() => {
    if (!open) return;
    setErrorMessage(null);
  }, [open]);

  const inspectMutation = useMutation({
    mutationFn: ({ repo, tag }: { repo: string; tag?: string }) =>
      inspectGithubRepo(repo, tag),
    onSuccess: (result) => {
      setInspection(result);
      setErrorMessage(null);
      const preferred =
        result.assets.find((asset) => asset.recommended) ?? result.assets[0];
      setSelectedReleaseId(preferred?.releaseId ?? "");
    },
    onError: (error) => {
      setErrorMessage(
        error instanceof Error ? error.message : text("inspectFailed")
      );
    },
  });

  const handleInspect = (tag?: string) => {
    const trimmed = repoInput.trim();
    if (!trimmed) {
      setErrorMessage(text("repoRequired"));
      return;
    }
    setErrorMessage(null);
    inspectMutation.mutate({ repo: trimmed, tag });
  };

  const selectedAsset = inspection?.assets.find(
    (a) => a.releaseId === selectedReleaseId
  );
  const repoHref = safeGithubRepoUrl(inspection?.repoUrl);
  const busy = inspectMutation.isPending;

  const handleReview = () => {
    if (!inspection || !selectedAsset) return;
    const tagInfo = inspection.tags.find(
      (tagItem) => tagItem.tag === inspection.selectedTag
    );
    const placeholderPack: CenterPack = {
      packId: inspection.repo,
      releaseId: selectedAsset.releaseId,
      name: selectedAsset.assetName,
      description: inspection.description ?? "",
      author: inspection.repo.split("/")[0] ?? "GitHub",
      version: tagInfo?.version ?? inspection.selectedTag,
      source: "third_party",
      category: null,
      installedVersion: null,
      enabled: false,
      lastError: null,
      builtin: false,
      lifecycle: "external",
      canDisable: true,
      canUninstall: true,
      updateAvailable: false,
      updateCheckFailed: false,
      fileSize: selectedAsset.fileSize,
      downloads: null,
      stars: inspection.stars,
      repoUrl: inspection.repoUrl,
      platformScope: "universal",
      platforms: [],
      compatibleWithCurrentPlatform: true,
    };
    onOpenChange(false);
    onReviewPack(placeholderPack);
  };

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        if (!busy) onOpenChange(next);
      }}
    >
      <DialogContent className="sm:max-w-2xl" showCloseButton={!busy}>
        <DialogHeader>
          <DialogTitle>{text("title")}</DialogTitle>
          <DialogDescription>{text("description")}</DialogDescription>
        </DialogHeader>

        <div className="space-y-4">
          <Field label={text("repoLabel")} required>
            <div className="flex gap-2">
              <TextInput
                data-dialog-enter="ignore"
                className="min-w-0 flex-1"
                value={repoInput}
                disabled={busy}
                placeholder="PersonAI-Official/eliteforge-capability-computer-use"
                onChange={(e) => {
                  setRepoInput(e.target.value);
                  setInspection(null);
                  setSelectedReleaseId("");
                  setErrorMessage(null);
                }}
                onKeyDown={(e) => {
                  if (e.key === "Enter") {
                    e.preventDefault();
                    handleInspect();
                  }
                }}
              />
              <Button
                type="button"
                variant="outline"
                disabled={busy || !repoInput.trim()}
                onClick={() => handleInspect()}
              >
                {busy ? (
                  <LoaderCircle
                    size={15}
                    aria-hidden="true"
                    className="animate-spin motion-reduce:animate-none"
                  />
                ) : null}
                {text("fetch")}
              </Button>
            </div>
          </Field>

          {errorMessage && (
            <p
              role="alert"
              className="break-words text-sm text-[var(--color-error)]"
            >
              {errorMessage}
            </p>
          )}

          {inspection && (
            <div className="space-y-4 rounded-md border border-[var(--color-outline-variant)] p-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="min-w-0">
                  {repoHref ? (
                    <a
                      href={repoHref}
                      target="_blank"
                      rel="noopener noreferrer"
                      className="inline-flex items-center gap-1 font-mono text-sm font-medium underline underline-offset-2"
                    >
                      {inspection.repo}
                      <ExternalLink size={13} aria-hidden="true" />
                    </a>
                  ) : (
                    <span className="font-mono text-sm font-medium">
                      {inspection.repo}
                    </span>
                  )}
                  {inspection.description && (
                    <p className="mt-1 text-xs text-[var(--color-on-surface-variant)]">
                      {inspection.description}
                    </p>
                  )}
                </div>
                {inspection.stars != null && (
                  <span className="inline-flex items-center gap-1 text-xs tabular-nums text-[var(--color-on-surface-variant)]">
                    <Star size={13} aria-hidden="true" />
                    {formatNumber(inspection.stars)}
                  </span>
                )}
              </div>

              <Field label={text("tagLabel")}>
                <SelectInput
                  value={inspection.selectedTag}
                  disabled={busy}
                  aria-label={text("tagLabel")}
                  className="w-full"
                  onValueChange={(value) => {
                    if (value && String(value) !== inspection.selectedTag) {
                      handleInspect(String(value));
                    }
                  }}
                >
                  {inspection.tags.map((tagItem) => (
                    <SelectItem key={tagItem.tag} value={tagItem.tag}>
                      {tagItem.tag}
                      {tagItem.prerelease ? ` (${text("prerelease")})` : ""}
                    </SelectItem>
                  ))}
                </SelectInput>
              </Field>

              <Field label={text("assetLabel")}>
                <SelectInput
                  value={selectedReleaseId}
                  disabled={busy}
                  aria-label={text("assetLabel")}
                  className="w-full"
                  onValueChange={(value) => {
                    if (value) setSelectedReleaseId(String(value));
                  }}
                >
                  {inspection.assets.map((asset) => (
                    <SelectItem key={asset.releaseId} value={asset.releaseId}>
                      {asset.assetName}
                      {asset.fileSize != null
                        ? ` (${formatByteSize(asset.fileSize, i18n.language)})`
                        : ""}
                    </SelectItem>
                  ))}
                </SelectInput>
                {selectedAsset?.recommended && (
                  <div className="mt-1.5 flex items-center gap-1.5">
                    <Badge variant="info">{text("recommended")}</Badge>
                    <span className="text-xs text-[var(--color-on-surface-variant)]">
                      {text("recommendedHint")}
                    </span>
                  </div>
                )}
              </Field>
            </div>
          )}
        </div>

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
            disabled={busy || !inspection || !selectedAsset}
            onClick={handleReview}
          >
            {text("reviewAndInstall")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
