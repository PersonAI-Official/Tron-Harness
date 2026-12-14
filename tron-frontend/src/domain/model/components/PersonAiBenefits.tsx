import { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import { useToast } from "@/components/ui/toast";
import { checkinApi } from "../api/checkinApi";

export function PersonAiBenefits({ refresh }: { refresh: () => Promise<void> }) {
  const { t } = useTranslation("shell");
  const toast = useToast();
  const [status, setStatus] = useState<Awaited<ReturnType<typeof checkinApi.status>>>();
  const [pending, setPending] = useState(false);
  const [revision, setRevision] = useState(0);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let active = true;
    setFailed(false);
    void checkinApi.status().then((value) => {
      if (active) setStatus(value);
    }).catch(() => { if (active) setFailed(true); });
    return () => { active = false; };
  }, [revision]);

  async function checkin() {
    if (failed) { setRevision((n) => n + 1); return; }
    if (pending || status?.todayCheckedIn !== false) return;
    setPending(true);
    try {
      const result = await checkinApi.checkin();
      setStatus({ todayCheckedIn: true, todayRewardPoints: result.points });
      toast.success(result.points === null ? t("userMenu.checkinDone") : t("userMenu.checkinSuccess", { points: result.points }));
    } catch (error) {
      toast.error(error instanceof Error ? error.message : t("userMenu.checkinFailed"));
    } finally {
      setRevision((n) => n + 1);
      await refresh();
      setPending(false);
    }
  }

  return <div className="mt-4 flex flex-wrap items-center gap-3 text-sm">
    <Button variant="outline" size="sm" disabled={pending || (!failed && status?.todayCheckedIn !== false)} onClick={() => void checkin()}>
      {failed ? t("userMenu.retryStatus") : pending ? t("userMenu.checkingIn") : status?.todayCheckedIn ? t("userMenu.checkedIn") : t("userMenu.checkin")}
    </Button>
    {status?.todayCheckedIn && status.todayRewardPoints != null && <span>{t("userMenu.checkinSuccess", { points: status.todayRewardPoints })}</span>}
    <a className="underline" href="https://personai.chat/person-ai-index/user/home/usage" target="_blank" rel="noreferrer">{t("userMenu.website")}</a>
  </div>;
}
