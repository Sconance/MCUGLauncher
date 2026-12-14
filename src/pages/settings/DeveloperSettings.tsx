import { useEffect, useState } from "react";
import { getEscapeShortcut, setEscapeShortcut } from "../../api/commands/frontend";
import { openFolder as openFolderCommand, readLog as readLogCommand } from "../../api/commands/settings";
import { isTauri } from "../../api/invoke";
import { AppTextarea } from "../../components/AppInput";
import { setTopStatusForced, useTopStatusForced } from "../../shell/topStatusPreference";
import {
  setVanillaReleaseTimeShown,
  useVanillaReleaseTimeShown,
} from "../../shell/releaseTimePreference";
import { setJavaArchShown, useJavaArchShown } from "../../shell/javaDisplayPreference";
import SettingRow from "./SettingRow";
import SettingsCard from "./SettingsCard";
import { useSettingsStatus } from "./useSettingsStatus";

interface DeveloperSettingsProps {
  active: boolean;
}

const DEFAULT_ESCAPE_SHORTCUT = "Ctrl+Alt+C";
const MODIFIER_KEYS = new Set(["Control", "Alt", "Shift", "Meta"]);

function formatKeyEvent(e: KeyboardEvent): string | null {
  if (MODIFIER_KEYS.has(e.key)) return null;
  const mods: string[] = [];
  if (e.ctrlKey) mods.push("Ctrl");
  if (e.altKey) mods.push("Alt");
  if (e.shiftKey) mods.push("Shift");
  if (e.metaKey) mods.push("Meta");
  if (mods.length === 0) return null;

  let main = "";
  if (e.code.startsWith("Key") && e.code.length === 4) {
    main = e.code.slice(3).toUpperCase();
  } else if (e.code.startsWith("Digit") && e.code.length === 6) {
    main = e.code.slice(5);
  } else if (e.code === "Slash" || e.code === "NumpadDivide" || e.key === "/") {
    main = "/";
  } else if (e.code === "Space" || e.key === " ") {
    main = "Space";
  } else if (/^F([1-9]|1[0-9]|2[0-4])$/.test(e.key)) {
    main = e.key;
  } else if (e.key.length === 1) {
    main = e.key.toUpperCase();
  } else {
    main = e.key;
  }

  if (!main) return null;
  return [...mods, main].join("+");
}

function setHostRecordingFlag(recording: boolean) {
  (window as Window & { __MCUGL_RECORDING_SHORTCUT__?: boolean }).__MCUGL_RECORDING_SHORTCUT__ =
    recording;
}

/** 开发者选项：状态栏按钮、调试显示偏好、前端包逃生快捷键与运行日志。 */
export default function DeveloperSettings({ active }: DeveloperSettingsProps) {
  const forceGames = useTopStatusForced("games");
  const forceTasks = useTopStatusForced("tasks");
  const showReleaseTime = useVanillaReleaseTimeShown();
  const showJavaArch = useJavaArchShown();
  const { say } = useSettingsStatus();
  const [log, setLog] = useState("");
  const [escapeEnabled, setEscapeEnabled] = useState(false);
  const [escapeShortcut, setEscapeShortcutState] = useState(DEFAULT_ESCAPE_SHORTCUT);
  const [recordingShortcut, setRecordingShortcut] = useState(false);
  const [shortcutHint, setShortcutHint] = useState("");

  const readLog = async () => {
    setLog(await readLogCommand().catch((error: unknown) => String(error)));
    say("developer:logs", "");
  };

  useEffect(() => {
    if (!active) return;
    void readLogCommand().then(setLog).catch((error: unknown) => setLog(String(error)));
    if (isTauri()) {
      void getEscapeShortcut()
        .then((cfg) => {
          setEscapeEnabled(cfg.enabled);
          setEscapeShortcutState(cfg.shortcut || DEFAULT_ESCAPE_SHORTCUT);
        })
        .catch(() => {});
    }
  }, [active]);

  const persistEscapeShortcut = async (nextEnabled: boolean, nextShortcut: string) => {
    setEscapeEnabled(nextEnabled);
    setEscapeShortcutState(nextShortcut);
    if (!isTauri()) return;
    try {
      const saved = await setEscapeShortcut(nextEnabled, nextShortcut);
      setEscapeEnabled(saved.enabled);
      setEscapeShortcutState(saved.shortcut);
    } catch {
      setShortcutHint("保存快捷键失败，请重试");
    }
  };

  useEffect(() => {
    if (!recordingShortcut) {
      setHostRecordingFlag(false);
      return;
    }
    setHostRecordingFlag(true);
    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape" && !e.ctrlKey && !e.altKey && !e.shiftKey && !e.metaKey) {
        setRecordingShortcut(false);
        setShortcutHint("");
        return;
      }
      if (MODIFIER_KEYS.has(e.key)) return;
      const combo = formatKeyEvent(e);
      if (!combo) {
        setShortcutHint("请至少包含一个修饰键（Ctrl / Alt / Shift / Meta）");
        return;
      }
      setRecordingShortcut(false);
      setShortcutHint("");
      void persistEscapeShortcut(escapeEnabled, combo);
    };
    const onBlur = () => {
      setRecordingShortcut(false);
      setShortcutHint("");
    };
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", onBlur);
    return () => {
      setHostRecordingFlag(false);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", onBlur);
    };
  }, [recordingShortcut, escapeEnabled]);

  useEffect(() => {
    if (!active && recordingShortcut) {
      setRecordingShortcut(false);
      setShortcutHint("");
    }
  }, [active, recordingShortcut]);

  if (!active) return null;

  const escapeSubtitle = recordingShortcut
    ? shortcutHint || "请按下包含修饰键的新组合键，按 Esc 取消"
    : shortcutHint || "窗口级快捷键，在第三方前端界面下强制切回官方前端包（默认关闭）";

  return (
    <div className="settings-cards">
      <SettingsCard
        title={
          <>
            开发者选项
          </>
        }
      >
        <SettingRow
          title={
            <>
              强制显示运行实例按钮
            </>
          }
          control={
            <button
              type="button"
              role="switch"
              aria-checked={forceGames}
              aria-label="强制显示运行实例按钮"
              className={`switch${forceGames ? " on" : ""}`}
              onClick={() => setTopStatusForced("games", !forceGames)}
            >
              <span className="switch-thumb" />
            </button>
          }
        />
        <SettingRow
          title={
            <>
              强制显示下载任务按钮
            </>
          }
          control={
            <button
              type="button"
              role="switch"
              aria-checked={forceTasks}
              aria-label="强制显示下载任务按钮"
              className={`switch${forceTasks ? " on" : ""}`}
              onClick={() => setTopStatusForced("tasks", !forceTasks)}
            >
              <span className="switch-thumb" />
            </button>
          }
        />
        <SettingRow
          title={
            <>
              原版列表显示发布时分秒
            </>
          }
          control={
            <button
              type="button"
              role="switch"
              aria-checked={showReleaseTime}
              aria-label="原版列表显示发布时分秒"
              className={`switch${showReleaseTime ? " on" : ""}`}
              onClick={() => setVanillaReleaseTimeShown(!showReleaseTime)}
            >
              <span className="switch-thumb" />
            </button>
          }
        />
        <SettingRow
          title={
            <>
              显示本机Java架构
            </>
          }
          control={
            <button
              type="button"
              role="switch"
              aria-checked={showJavaArch}
              aria-label="显示本机Java架构"
              className={`switch${showJavaArch ? " on" : ""}`}
              onClick={() => setJavaArchShown(!showJavaArch)}
            >
              <span className="switch-thumb" />
            </button>
          }
        />
        <SettingRow
          title="强制切回官方前端包快捷键"
          control={
            <div className="shortcut-control">
              <button
                type="button"
                className={`btn ghost shortcut-bind-btn${recordingShortcut ? " recording" : ""}`}
                data-tip="点击后按下新组合键以修改键位"
                onClick={() => {
                  setShortcutHint("");
                  setRecordingShortcut((prev) => !prev);
                }}
              >
                {recordingShortcut ? "按下组合键…" : escapeShortcut}
              </button>
              <button
                type="button"
                role="switch"
                aria-checked={escapeEnabled}
                aria-label="启用强制切回官方前端包快捷键"
                className={`switch${escapeEnabled ? " on" : ""}`}
                onClick={() => void persistEscapeShortcut(!escapeEnabled, escapeShortcut)}
              >
                <span className="switch-thumb" />
              </button>
            </div>
          }
        >
          <span className="setting-subtitle">{escapeSubtitle}</span>
        </SettingRow>
      </SettingsCard>

      <SettingsCard title="运行日志">
        <SettingRow
          title="启动器日志"
          control={
            <div className="setting-control">
              <button type="button" className="btn primary" onClick={() => void readLog()}>
                刷新
              </button>
              <button
                type="button"
                className="btn ghost"
                onClick={() =>
                  void openFolderCommand("config").then((result) =>
                    say("developer:logs", result.message),
                  )
                }
              >
                打开
              </button>
            </div>
          }
        >
          <span className="setting-subtitle">显示本次启动最近 500 条记录，或打开配置目录</span>
        </SettingRow>
        <AppTextarea className="log-box" readOnly value={log} />
      </SettingsCard>
    </div>
  );
}
