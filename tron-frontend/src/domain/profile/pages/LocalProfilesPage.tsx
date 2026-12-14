import { ArrowRightLeft } from "lucide-react";
import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Link } from "react-router";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { useProfileStore } from "@/store/profileStore";
import { useTabStore } from "@/store/tabStore";
import { fetchBootstrapProfileStatus, profiles, type LocalProfile } from "../api";

export function ProfileMenuLink() {
  const { t } = useTranslation("pages");
  return <Link title={t("localProfiles.title")} aria-label={t("localProfiles.title")} to="/local-profiles"
    className="inline-flex size-8 items-center justify-center rounded-md hover:bg-[var(--color-hover-surface)]">
    <ArrowRightLeft className="size-4" />
  </Link>;
}

const blank: LocalProfile = { profileId: "", displayName: "", avatarUrl: null, active: false };

export function LocalProfilesPage() {
  const { t } = useTranslation("pages");
  const [items, setItems] = useState<LocalProfile[]>([]);
  const [draft, setDraft] = useState<LocalProfile>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const initialize = useProfileStore((s) => s.initialize);

  useEffect(() => {
    void profiles.list().then(setItems).catch(() => setError(t("localProfiles.failed")));
  }, [t]);

  async function perform(action: () => Promise<void>) {
    setBusy(true);
    setError("");
    try { await action(); }
    catch (cause) { setError(cause instanceof Error ? cause.message : t("localProfiles.failed")); }
    finally { setBusy(false); }
  }

  async function change(item: LocalProfile, remove: boolean) {
    if (remove && !window.confirm(t("localProfiles.confirm", { name: item.displayName }))) return;
    if ((!remove || item.active) && !window.confirm(t("localProfiles.switch"))) return;
    const next = await (remove ? profiles.remove(item.profileId) : profiles.activate(item.profileId));
    if (remove && !item.active) {
      setItems(await profiles.list());
      return;
    }
    useTabStore.getState().resetAllTabs();
    // The backend retires the old profile runtime before binding the new database.
    for (let i = 0; i < 120; i++) {
      await new Promise((resolve) => setTimeout(resolve, 500));
      const current = await fetchBootstrapProfileStatus().catch(() => null);
      if (current?.activeProfile.profileId === next.profileId) {
        window.location.replace("/workspace");
        return;
      }
    }
    window.location.replace("/");
  }

  async function save() {
    if (!draft) return;
    await profiles.save(draft);
    setItems(await profiles.list());
    setDraft(undefined);
    if (draft.active) await initialize();
  }

  function avatar(file?: File) {
    if (!file) return;
    if (file.size > 180 * 1024 || !["image/png", "image/jpeg", "image/webp"].includes(file.type)) {
      setError(t("localProfiles.invalid"));
      return;
    }
    setError("");
    const reader = new FileReader();
    reader.onload = () => setDraft((item) => item && item.profileId === draft?.profileId ? { ...item, avatarUrl: String(reader.result) } : item);
    reader.readAsDataURL(file);
  }

  return <main className="mx-auto h-screen max-w-2xl overflow-auto px-6 py-12 text-sm">
    <Link to="/workspace" className="text-[var(--color-on-surface-variant)] hover:underline">← {t("localProfiles.back")}</Link>
    <div className="my-6 flex items-center justify-between gap-3">
      <h1 className="text-xl font-semibold">{t("localProfiles.title")}</h1>
      <Button disabled={busy} onClick={() => setDraft(blank)}>{t("localProfiles.create")}</Button>
    </div>
    {error && <p role="alert" className="mb-4 text-[var(--color-error)]">{error}</p>}
    {busy && <p role="status">{t("localProfiles.waiting")}</p>}
    {draft ? <form className="grid gap-4" onSubmit={(e) => { e.preventDefault(); void perform(save); }}>
      <label>{t("localProfiles.name")}<Input autoFocus required maxLength={64} value={draft.displayName} onChange={(e) => setDraft({ ...draft, displayName: e.target.value })} /></label>
      <label>{t("localProfiles.avatar")}<Input type="file" accept="image/png,image/jpeg,image/webp" onChange={(e) => avatar(e.target.files?.[0])} /></label>
      {draft.avatarUrl && <div className="flex items-center gap-3"><img className="size-12 rounded-full object-cover" src={draft.avatarUrl} alt="" />
        <Button type="button" variant="outline" onClick={() => setDraft({ ...draft, avatarUrl: null })}>{t("localProfiles.clear")}</Button></div>}
      <div className="flex gap-2">
        <Button type="submit" disabled={busy || !draft.displayName.trim()}>{t("localProfiles.save")}</Button>
        <Button type="button" variant="outline" disabled={busy} onClick={() => setDraft(undefined)}>{t("common:dialogSelect.cancel")}</Button>
      </div>
    </form> : items.map((item) => <div key={item.profileId} className="flex flex-wrap items-center gap-3 border-b border-[var(--color-card-border)] py-4">
      {item.avatarUrl && <img className="size-10 rounded-full object-cover" src={item.avatarUrl} alt="" />}
      <strong className="min-w-24 flex-1 truncate">{item.displayName}</strong>
      {item.active ? <span>{t("localProfiles.current")}</span> : <Button size="sm" disabled={busy} onClick={() => void perform(() => change(item, false))}>{t("localProfiles.use")}</Button>}
      <Button size="sm" variant="outline" disabled={busy} onClick={() => setDraft(item)}>{t("localProfiles.edit")}</Button>
      <Button size="sm" variant="outline" disabled={busy} onClick={() => void perform(() => change(item, true))}>{t("localProfiles.remove")}</Button>
    </div>)}
  </main>;
}
