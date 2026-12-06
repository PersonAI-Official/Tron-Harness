import { useTranslation } from "react-i18next";
import { AppearanceRow, AppearanceSection } from "./AppearanceLayout";
import { setMotionPreference, useMotionPreference, type MotionPreference } from "@/shared/motion/motionPreferences";
import { ItemActions, ItemContent, ItemDescription, ItemTitle } from "@/components/ui/item";
import { OptionSelect } from "@/components/option-select/OptionSelect";

export function MotionSettings() {
  const { t } = useTranslation("pages");
  const mode = useMotionPreference();
  return <AppearanceSection data-setting-id="appearance.motion" aria-label={t("settingsAppearance.motion")}>
    <AppearanceRow>
      <ItemContent className="min-w-0 gap-1">
        <ItemTitle>{t("settingsAppearance.motion")}</ItemTitle>
        <ItemDescription className="line-clamp-none">{t("settingsAppearance.motionDescription")}</ItemDescription>
      </ItemContent>
      <ItemActions>
        <div className="w-40 max-w-full">
          <OptionSelect ariaLabel={t("settingsAppearance.motion")} value={mode}
            onChange={(value) => setMotionPreference(value as MotionPreference)}
            options={[
              { value: "system", label: t("settingsAppearance.motionSystem") },
              { value: "reduced", label: t("settingsAppearance.motionReduced") },
              { value: "off", label: t("settingsAppearance.motionOff") },
            ]} />
        </div>
      </ItemActions>
    </AppearanceRow>
  </AppearanceSection>;
}
