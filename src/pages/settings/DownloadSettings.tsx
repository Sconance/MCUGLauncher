import { setPreferReleaseDownload, usePreferReleaseDownload } from "../../shell/downloadPrefs";
import SettingRow from "./SettingRow";
import SettingsCard from "./SettingsCard";

interface DownloadSettingsProps {
  active: boolean;
}

/** 下载设置：控制模组一键添加到实例与快速下载的默认版本通道策略。 */
export default function DownloadSettings({ active }: DownloadSettingsProps) {
  const preferRelease = usePreferReleaseDownload();

  if (!active) return null;

  return (
    <div className="settings-cards">
      <SettingsCard title="下载偏好">
        <SettingRow
          title="默认优先下载正式版"
          control={
            <button
              type="button"
              role="switch"
              aria-checked={preferRelease}
              aria-label="默认优先下载正式版"
              className={`switch${preferRelease ? " on" : ""}`}
              onClick={() => setPreferReleaseDownload(!preferRelease)}
            >
              <span className="switch-thumb" />
            </button>
          }
        >
          <span className="setting-subtitle">
            开启时，「添加到实例」与快速安装优先下载最新正式版（若无正式版则自动回退至最新测试版）；关闭时直接下载最新版本（包含 Beta / Alpha 测试版）。
          </span>
        </SettingRow>
      </SettingsCard>
    </div>
  );
}
