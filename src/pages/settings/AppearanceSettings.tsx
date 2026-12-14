import { useRef } from "react";
import { isLiquidGlassAvailable } from "@mcugl/frontpack-sdk";
import { resetWindow as resetWindowCommand } from "../../api/commands/settings";
import { AppSelect } from "../../components/AppInput";
import { useI18n } from "../../i18n";
import { setBackgroundStyle, useBackgroundStyle } from "../../shell/backgroundStyle";
import { setHomeAlignment, useHomeAlignment } from "../../shell/homeAlignment";
import { useToast } from "../../shell/toast";
import SettingHint from "./SettingHint";
import SettingRow from "./SettingRow";
import SettingsCard from "./SettingsCard";
import WallpaperSettings from "./WallpaperSettings";

interface AppearanceSettingsProps {
  active: boolean;
}

/** 外观：个性化（背景样式等）、语言、主页对齐与窗口尺寸。 */
export default function AppearanceSettings({ active }: AppearanceSettingsProps) {
  const { locale, setLocale, t, packs, labelOf, builtinCodes, importPack, removePack } = useI18n();
  const { notify } = useToast();
  const backgroundStyle = useBackgroundStyle();
  const homeAlignment = useHomeAlignment();
  const languageInput = useRef<HTMLInputElement>(null);

  if (!active) return null;

  const importLanguageFile = async (files: FileList | null) => {
    const file = files?.[0];
    if (!file) return;
    try {
      const pack = importPack(await file.text());
      notify(
        t("settings.languageImported", {
          name: pack.nativeName ?? pack.name ?? pack.code,
          code: pack.code,
        }),
      );
    } catch (error) {
      notify(error instanceof Error ? error.message : "导入失败。");
    } finally {
      if (languageInput.current) languageInput.current.value = "";
    }
  };

  return (
    <div className="settings-cards">
      <SettingsCard title="个性化">
        <SettingRow
          title={
            <>
              背景样式
              {backgroundStyle === "liquid" && !isLiquidGlassAvailable() ? (
                <SettingHint tip="当前环境未检测到宿主 liquid-rust WebGPU 引擎，已自动回退为磨砂样式。" />
              ) : null}
            </>
          }
          control={
            <div className="segmented" role="radiogroup" aria-label="背景样式">
              {(
                [
                  ["frosted", "磨砂"],
                  ["liquid", "液态玻璃"],
                  ["opaque", "不透明"],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={backgroundStyle === value}
                  className={`segmented-option${backgroundStyle === value ? " is-selected" : ""}`}
                  onClick={() => setBackgroundStyle(value)}
                >
                  {label}
                </button>
              ))}
            </div>
          }
        />
      </SettingsCard>

      <WallpaperSettings />

      <SettingsCard title="外观">
        <SettingRow
          title={
            <>
              {t("settings.language")}
            </>
          }
          control={
            <div className="setting-control">
              <AppSelect
                className="setting-control-select"
                value={locale}
                onChange={(event) => {
                  setLocale(event.target.value);
                }}
              >
                {packs.map((pack) => (
                  <option key={pack.code} value={pack.code}>
                    {labelOf(pack)}
                  </option>
                ))}
              </AppSelect>
              <button type="button" className="btn ghost" onClick={() => languageInput.current?.click()}>
                {t("settings.languageImport")}
              </button>
              {builtinCodes.includes(locale) ? null : (
                <button
                  type="button"
                  className="btn ghost"
                  onClick={() => {
                    removePack(locale);
                  }}
                >
                  {t("settings.languageRemove")}
                </button>
              )}
            </div>
          }
        />
        <input
          ref={languageInput}
          type="file"
          accept="application/json,.json"
          hidden
          onChange={(event) => void importLanguageFile(event.target.files)}
        />

        <SettingRow
          title={
            <>
              主页按钮对齐
            </>
          }
          control={
            <div className="segmented" role="radiogroup" aria-label="主页按钮对齐">
              {(
                [
                  ["right", "向右对齐"],
                  ["center", "居中对齐"],
                ] as const
              ).map(([value, label]) => (
                <button
                  key={value}
                  type="button"
                  role="radio"
                  aria-checked={homeAlignment === value}
                  className={`segmented-option${homeAlignment === value ? " is-selected" : ""}`}
                  onClick={() => setHomeAlignment(value)}
                >
                  {label}
                </button>
              ))}
            </div>
          }
        />
        <SettingRow
          title="恢复默认窗口尺寸"
          control={
            <button
              type="button"
              className="btn ghost"
              onClick={() =>
                void resetWindowCommand()
                  .then((result) => notify(result.message))
                  .catch((error) =>
                    notify(error instanceof Error ? error.message : "重置窗口尺寸失败。"),
                  )
              }
            >
              恢复默认
            </button>
          }
        >
          <span className="setting-subtitle">将启动器窗口恢复到默认大小</span>
        </SettingRow>
      </SettingsCard>
    </div>
  );
}
