import { useEffect, useState } from "react";
import { openPathInExplorer } from "../../api/commands/pathPicker";
import {
  getSystemInfo as getSystemInfoCommand,
  resetWindow as resetWindowCommand,
} from "../../api/commands/settings";
import {
  backupSaves as backupSavesCommand,
  listSaveBackups as listSaveBackupsCommand,
  restoreSave as restoreSaveCommand,
} from "../../api/commands/saves";
import { AppTextarea } from "../../components/AppInput";
import type { SaveBackupInfo, SystemInfo } from "../../types/launcher";
import SettingHint from "./SettingHint";
import SettingRow from "./SettingRow";
import SettingsCard from "./SettingsCard";
import { useSettingsStatus } from "./useSettingsStatus";

interface MaintenanceSettingsProps {
  active: boolean;
}

/** 维护：存档备份、窗口/目录恢复与系统信息。 */
export default function MaintenanceSettings({ active }: MaintenanceSettingsProps) {
  const { say } = useSettingsStatus();
  const [backups, setBackups] = useState<SaveBackupInfo[]>([]);
  const [sysInfo, setSysInfo] = useState<SystemInfo | null>(null);
  const [diagnostics, setDiagnostics] = useState("");

  const formatDiagnostics = (info: SystemInfo) =>
    [
      `MCUG Launcher ${info.app}`,
      ...(info.dotnet ? [`.NET ${info.dotnet}`] : []),
      `WebView2 ${info.webview}`,
      `系统 ${info.os}`,
      `游戏目录 ${info.root}`,
      `数据目录 ${info.data}`,
    ].join("\n");

  useEffect(() => {
    if (!active) return;
    void listSaveBackupsCommand().then(setBackups).catch((error: unknown) => say("maintenance:saves", String(error)));
    void getSystemInfoCommand().then((info) => {
      setSysInfo(info);
      setDiagnostics(formatDiagnostics(info));
    });
  }, [active]);

  if (!active) return null;

  const backupSaves = async () => {
    say("maintenance:saves", "正在备份存档…");
    const result = await backupSavesCommand();
    setBackups(await listSaveBackupsCommand());
    say("maintenance:saves", result.message);
  };

  const restoreSave = async (id: string, world: string) => {
    say("maintenance:saves", "正在恢复存档…");
    const result = await restoreSaveCommand(id, world);
    say("maintenance:saves", result.message);
  };

  const copyDiagnostics = async () => {
    if (diagnostics.length === 0) {
      say("maintenance:system", "请先读取系统信息。");
      return;
    }
    try {
      await navigator.clipboard.writeText(diagnostics);
      say("maintenance:system", "诊断信息已复制。");
    } catch {
      say("maintenance:system", "剪贴板不可用。");
    }
  };

  const readSystemInfo = async () => {
    const info = await getSystemInfoCommand();
    setSysInfo(info);
    setDiagnostics(formatDiagnostics(info));
    say("maintenance:system", "系统信息已更新。");
  };

  return (
    <div className="settings-cards">
      <SettingsCard
        title={
          <>
            存档保护
            <SettingHint tip="备份保存到数据目录的 backups 文件夹，恢复时同名世界将另存为副本" />
          </>
        }
      >
        <SettingRow
          title="存档备份"
          control={
            <div className="setting-control">
              <button type="button" className="btn primary" onClick={() => void backupSaves().catch((error: unknown) => say("maintenance:saves", String(error)))}>
                立即备份
              </button>
              <button
                type="button"
                className="btn ghost"
                onClick={() =>
                  void openPathInExplorer("", "saves").then((message) =>
                    say("maintenance:saves", message),
                  )
                }
              >
                打开
              </button>
            </div>
          }
        >
          <span className="setting-subtitle">备份保存到数据目录的 backups 文件夹，恢复时同名世界将另存为副本</span>
        </SettingRow>
        <div className="stack settings-list">
          {backups.length === 0 ? (
            <p className="muted">还没有存档备份。</p>
          ) : (
            backups.map((backup) => (
              <div className="stack settings-list-group" key={backup.id}>
                <span>{`${backup.created} · ${backup.worlds.length} 个存档`}</span>
                {backup.worlds.map((world) => (
                  <button
                    key={world}
                    type="button"
                    className="btn ghost settings-self-start"
                    onClick={() => void restoreSave(backup.id, world).catch((error: unknown) => say("maintenance:saves", String(error)))}
                  >
                    恢复为 {world}
                  </button>
                ))}
              </div>
            ))
          )}
        </div>
      </SettingsCard>

      <SettingsCard title="任务与恢复">
        <SettingRow
          title="恢复窗口尺寸"
          control={
            <button
              type="button"
              className="btn ghost"
              onClick={() =>
                void resetWindowCommand()
                  .then((result) => say("maintenance:recovery", result.message))
                  .catch((error) =>
                    say(
                      "maintenance:recovery",
                      error instanceof Error ? error.message : "重置窗口尺寸失败。",
                    ),
                  )
              }
            >
              恢复
            </button>
          }
        >
          <span className="setting-subtitle">将启动器窗口恢复到默认大小</span>
        </SettingRow>

        <SettingRow
          title="配置目录"
          control={
            <button
              type="button"
              className="btn ghost"
              onClick={() =>
                void openPathInExplorer(sysInfo?.data ?? "", "config").then((message) =>
                  say("maintenance:recovery", message),
                )
              }
            >
              打开
            </button>
          }
        >
          <span className="setting-subtitle">{sysInfo?.data || "启动器配置与数据所在目录"}</span>
        </SettingRow>

        <SettingRow
          title="游戏目录"
          control={
            <button
              type="button"
              className="btn ghost"
              onClick={() =>
                void openPathInExplorer(sysInfo?.root ?? "", "root").then((message) =>
                  say("maintenance:recovery", message),
                )
              }
            >
              打开
            </button>
          }
        >
          <span className="setting-subtitle">{sysInfo?.root || "当前活动的游戏根目录"}</span>
        </SettingRow>
      </SettingsCard>

      <SettingsCard
        title={
          <>
            系统信息
            <SettingHint tip="反馈问题时请附上这些运行环境信息" />
          </>
        }
      >
        <SettingRow
          title="运行环境诊断信息"
          control={
            <div className="setting-control">
              <button type="button" className="btn primary" onClick={() => void readSystemInfo()}>
                读取
              </button>
              <button type="button" className="btn ghost" onClick={() => void copyDiagnostics()}>
                复制
              </button>
            </div>
          }
        >
          <span className="setting-subtitle">反馈问题时请附上这些运行环境信息</span>
        </SettingRow>
        <AppTextarea className="log-box" readOnly value={diagnostics} />
      </SettingsCard>
    </div>
  );
}
