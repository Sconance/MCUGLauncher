import { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  applyUninstall as applyUninstallCommand,
  applyUpdates as applyUpdatesCommand,
  checkUpdates as checkUpdatesCommand,
  cloneInstance as cloneInstanceCommand,
  deleteMod as deleteModCommand,
  exportInstance as exportInstanceCommand,
  previewUninstall as previewUninstallCommand,
  previewUpdates as previewUpdatesCommand,
  readLaunchOptions as readLaunchOptionsCommand,
  saveLaunchOptions as saveLaunchOptionsCommand,
  toggleMod as toggleModCommand,
} from "../api/commands/instances";
import { launchGame } from "../api/commands/launch";
import { pickSave } from "../api/commands/pathPicker";
import { openFolder as openFolderCommand } from "../api/commands/settings";
import { selectInstance as selectInstanceCommand } from "../api/commands/state";
import banIcon from "../assets/icons/ui/ban.svg";
import checkIcon from "../assets/icons/ui/check.svg";
import cubeIcon from "../assets/icons/ui/cube.svg";
import trashIcon from "../assets/icons/ui/trash.svg";
import { AppInput, AppSelect } from "../components/AppInput";
import SvgIcon from "../components/SvgIcon";
import { LIMITS } from "../constants";
import { useFadeSwap } from "../shell/fade";
import { cleanJavaPath } from "../shell/javaDisplayPreference";
import { useToast } from "../shell/toast";
import { useLauncher } from "../state/launcher";
import { getCachedModIcon, resolveModIcon } from "../utils/modIconSearch";
import type {
  ContentUpdatePreviewInfo,
  ContentUpdatesInfo,
  InstanceInfo,
  LaunchOptionsInfo,
  UninstallPreviewInfo,
} from "../types/launcher";
import InstanceLaunchSettings, { type InstanceLaunchForm } from "./instances/InstanceLaunchSettings";
import "./InstancesPage.css";

const EMPTY_FORM: InstanceLaunchForm = {
  displayName: "",
  java: "",
  autoMemory: true,
  ram: "4096",
  width: "1280",
  height: "720",
  fullScreen: false,
  autoChinese: true,
  windowTitle: "",
  server: "",
  jvmArguments: "",
};

const TABS: (readonly [key: "content" | "launch" | "maintenance", label: string])[] = [
  ["content", "内容"],
  ["launch", "启动设置"],
  ["maintenance", "维护"],
];

function validInstances(items: InstanceInfo[]): InstanceInfo[] {
  return items.filter((item) => item.name.length > 0 && !item.isPlaceholder);
}

function formatSize(bytes: number): string {
  if (bytes <= 0) return "—";
  return bytes < 1024 * 1024 ? `${(bytes / 1024).toFixed(1)} KB` : `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}

/** 仅用于界面展示：去掉禁用模组文件名末尾的 `.disabled` 后缀。 */
function displayModFile(file: string): string {
  return file.replace(/\.disabled$/i, "");
}

interface InstancesPageProps {
  /** 外部控制选中的实例；不传则用页面自己的选择状态（分区页面里这样用） */
  selectedId?: string;
  /** 选中实例变化时回调，供外层同步（例如实例管理器左栏的固定标签） */
  onSelectInstance?: (id: string) => void;
}

/** 实例页：内容（模组）、启动设置与维护（克隆/导出/卸载/更新）。 */
export default function InstancesPage({ selectedId, onSelectInstance }: InstancesPageProps) {
  const { overview, accounts, instances: instanceCatalog, mods, refreshState, refreshSettingsResources } = useLauncher();
  const { notify } = useToast();
  const [internalSelected, setInternalSelected] = useState("");
  const selected = selectedId !== undefined ? selectedId : internalSelected;
  /** 被嵌入左右栏页面（实例管理器）时隐藏实例选择行，标签改为胶囊样式 */
  const embedded = selectedId !== undefined;
  const [tab, setTab] = useState<"content" | "launch" | "maintenance">("content");
  const tabRef = useRef<HTMLDivElement>(null);
  const [indicator, setIndicator] = useState({ left: 0, width: 0 });
  /** 标签内容跟随 fade 后的 shownTab，切换才有淡出淡入 */
  const { shown: shownTab, out: tabOut } = useFadeSwap(tab);

  useLayoutEffect(() => {
    const active = tabRef.current?.querySelector<HTMLButtonElement>(`button[data-tab="${tab}"]`);
    if (!active) return;
    setIndicator({ left: active.offsetLeft, width: active.offsetWidth });
  }, [tab]);
  const [options, setOptions] = useState<LaunchOptionsInfo | null>(null);
  const [form, setForm] = useState<InstanceLaunchForm>(EMPTY_FORM);
  const [inherit, setInherit] = useState(false);
  const [uninstall, setUninstall] = useState<UninstallPreviewInfo | null>(null);
  const [confirmed, setConfirmed] = useState(false);
  const [updates, setUpdates] = useState<ContentUpdatesInfo | null>(null);
  const [selectedUpdates, setSelectedUpdates] = useState<string[]>([]);
  const [updatePreview, setUpdatePreview] = useState<ContentUpdatePreviewInfo | null>(null);
  const [cloneName, setCloneName] = useState("");
  const [cloneSaves, setCloneSaves] = useState(false);
  const [cloneServers, setCloneServers] = useState(false);
  const [exportSaves, setExportSaves] = useState(false);
  const [exportServers, setExportServers] = useState(false);
  const [busyModId, setBusyModId] = useState<string | null>(null);
  const [optimisticEnabled, setOptimisticEnabled] = useState<Record<string, boolean>>({});
  const [togglingMods, setTogglingMods] = useState<Record<string, boolean>>({});
  const [modIcons, setModIcons] = useState<Record<string, string | null>>({});
  const [failedIconIds, setFailedIconIds] = useState<Record<string, boolean>>({});

  const exportPack = async () => {
    try {
      const path = await pickSave({
        title: "导出整合包",
        defaultPath: `${current?.name || "instance"}.zip`,
        filters: [{ name: "ZIP 整合包", extensions: ["zip"] }],
      });
      if (!path) return;
      const result = await exportInstanceCommand(selected, path, exportServers, exportSaves);
      notify(result.message);
    } catch (error) {
      notify(error instanceof Error ? error.message : "导出整合包失败。");
    }
  };

  useEffect(() => {
    if (!instanceCatalog || !overview) return;
    const items = validInstances(instanceCatalog.items);
    if (selected.length === 0 || !items.some((item) => item.id === selected)) {
      setInternalSelected(overview.selectedInstanceId ?? items[0]?.id ?? "");
    }
  }, [instanceCatalog, overview, selected]);

  const loadOptions = useCallback(async (instanceId: string, announce = false) => {
    if (instanceId.length === 0) return;
    const info = await readLaunchOptionsCommand(instanceId);
    setOptions(info);
    setInherit(info.inherited);
    setForm({
      displayName: info.displayName.length > 0 ? info.displayName : instanceId,
      java: cleanJavaPath(info.settings.java),
      autoMemory: info.settings.autoMemory,
      ram: String(info.settings.ramMb),
      width: String(info.settings.width),
      height: String(info.settings.height),
      fullScreen: info.settings.fullScreen,
      autoChinese: info.settings.autoChinese,
      windowTitle: info.settings.windowTitle,
      server: info.settings.server,
      jvmArguments: info.settings.jvmArguments,
    });
    if (announce) notify("已重新读取实例启动设置。");
  }, [notify]);

  useEffect(() => {
    if (selected.length === 0) return;
    void loadOptions(selected);
  }, [selected, loadOptions]);

  // 后端已优先提取 JAR 内嵌图标并按 SHA-1 精确查 Modrinth；仅对仍无图标的模组做前端名称搜索兜底
  useEffect(() => {
    if (shownTab !== "content" || !mods?.length) return;
    let cancelled = false;
    const immediate: Record<string, string | null> = {};
    const pending: typeof mods = [];
    for (const mod of mods) {
      if (mod.icon) continue;
      const hit = getCachedModIcon(mod);
      if (hit !== undefined) {
        immediate[mod.id] = hit;
      } else {
        pending.push(mod);
      }
    }
    if (Object.keys(immediate).length > 0) {
      setModIcons((previous) => {
        let changed = false;
        const next = { ...previous };
        for (const [id, url] of Object.entries(immediate)) {
          if (next[id] !== url) {
            next[id] = url;
            changed = true;
          }
        }
        return changed ? next : previous;
      });
    }
    for (const mod of pending) {
      void resolveModIcon(mod).then((url) => {
        if (cancelled) return;
        setModIcons((previous) => (previous[mod.id] === url ? previous : { ...previous, [mod.id]: url }));
      });
    }
    return () => {
      cancelled = true;
    };
  }, [shownTab, mods]);

  const refresh = async () => {
    await refreshState();
    notify("状态已刷新。");
  };

  const changeInstance = async (instanceId: string) => {
    setInternalSelected(instanceId);
    onSelectInstance?.(instanceId);
    setUninstall(null);
    setUpdates(null);
    setUpdatePreview(null);
    setConfirmed(false);
    const result = await selectInstanceCommand(instanceId);
    await refreshState();
    notify(result.message);
  };

  const launch = async () => {
    if (selected.length === 0) return;
    notify("正在准备启动…");
    const result = await launchGame(selected, overview?.activeAccountId ?? accounts?.[0]?.id ?? "");
    notify(`启动请求已接受：${result.sessionId}`);
  };

  const toggleMod = async (modId: string, file: string, enabled: boolean) => {
    const key = displayModFile(file);
    if (togglingMods[key] || busyModId === modId) return;
    setTogglingMods((previous) => ({ ...previous, [key]: true }));
    setOptimisticEnabled((previous) => ({ ...previous, [key]: enabled }));
    try {
      const result = await toggleModCommand(selected, modId, enabled);
      await refreshSettingsResources(result.changed);
    } catch (error) {
      notify(error instanceof Error ? error.message : "切换模组状态失败。");
    } finally {
      setOptimisticEnabled((previous) => {
        if (!(key in previous)) return previous;
        const next = { ...previous };
        delete next[key];
        return next;
      });
      setTogglingMods((previous) => {
        if (!(key in previous)) return previous;
        const next = { ...previous };
        delete next[key];
        return next;
      });
    }
  };

  const deleteMod = async (modId: string, name: string) => {
    if (busyModId) return;
    setBusyModId(modId);
    try {
      const result = await deleteModCommand(selected, modId);
      await refreshSettingsResources(result.changed);
      notify(`${result.message} ${name}`);
    } catch (error) {
      notify(error instanceof Error ? error.message : "删除模组失败。");
    } finally {
      setBusyModId(null);
    }
  };

  const saveOptions = async () => {
    if (!options) {
      notify("请先重新读取此实例的启动设置。");
      return;
    }
    const name = form.displayName.trim();
    if (name.length === 0 || name.length > LIMITS.displayNameMax) {
      notify(`实例显示名需为 1–${LIMITS.displayNameMax} 个字符。`);
      return;
    }
    const ram = Number.parseInt(form.ram, 10);
    if (!Number.isFinite(ram) || ram < LIMITS.ramMin || ram > LIMITS.ramMax) {
      notify(`内存需在 ${LIMITS.ramMin}–${LIMITS.ramMax} MB 之间。`);
      return;
    }
    const width = Number.parseInt(form.width, 10);
    if (!Number.isFinite(width) || width < LIMITS.windowWidthMin || width > LIMITS.windowWidthMax) {
      notify(`窗口宽需在 ${LIMITS.windowWidthMin}–${LIMITS.windowWidthMax} 之间。`);
      return;
    }
    const height = Number.parseInt(form.height, 10);
    if (!Number.isFinite(height) || height < LIMITS.windowHeightMin || height > LIMITS.windowHeightMax) {
      notify(`窗口高需在 ${LIMITS.windowHeightMin}–${LIMITS.windowHeightMax} 之间。`);
      return;
    }
    const result = await saveLaunchOptionsCommand(
      options.token,
      selected,
      name,
      {
        autoMemory: form.autoMemory,
        fullScreen: form.fullScreen,
        ramMb: ram,
        width,
        height,
        java: form.java.trim(),
        jvmArguments: form.jvmArguments,
        windowTitle: form.windowTitle.trim(),
        server: form.server.trim(),
        autoChinese: form.autoChinese,
      },
      inherit,
    );
    await refreshState();
    notify(result.message);
  };

  const clone = async () => {
    const name = cloneName.trim();
    if (name.length === 0) {
      notify("请填写新实例名称。");
      return;
    }
    try {
      const result = await cloneInstanceCommand(selected, name, cloneSaves, cloneServers);
      await refreshState();
      setCloneName("");
      notify(result.message);
    } catch (error) {
      notify(String(error));
    }
  };

  const previewUninstall = async () => {
    const preview = await previewUninstallCommand(selected);
    setUninstall(preview);
    setConfirmed(false);
  };

  const applyUninstall = async () => {
    if (!uninstall) return;
    const planId = uninstall.planId;
    setUninstall(null);
    setConfirmed(false);
    try {
      const result = await applyUninstallCommand(planId);
      await refreshState();
      notify(result.message);
    } catch (error) {
      notify(String(error));
    }
  };

  const checkUpdates = async () => {
    setUpdates(null);
    setUpdatePreview(null);
    notify("正在检查内容更新…");
    const info = await checkUpdatesCommand(selected);
    setUpdates(info);
    setSelectedUpdates(info.items.filter((item) => item.available).map((item) => item.id));
  };

  const previewUpdates = async () => {
    if (!updates) return;
    if (selectedUpdates.length === 0) {
      notify("请先选择更新项目。");
      return;
    }
    setUpdatePreview(null);
    notify("正在解析更新及必需依赖…");
    const preview = await previewUpdatesCommand(updates.checkId);
    setUpdatePreview(preview);
  };

  const applyUpdates = async () => {
    if (!updatePreview) return;
    const planId = updatePreview.planId;
    setUpdatePreview(null);
    await applyUpdatesCommand(planId);
    await refreshState();
    notify("更新任务已加入队列。");
  };

  const instances = instanceCatalog ? validInstances(instanceCatalog.items) : [];
  const current = instances.find((item) => item.id === selected);

  return (
    <div className="subpage">
      {embedded ? null : (
      <div className="stack" style={{ gap: 8 }}>
        <h1 className="page-title">实例</h1>
        <div className="row" style={{ gap: 8 }}>
          <AppSelect value={selected}
            style={{ flex: 1 }}
            onChange={(event) => void changeInstance(event.target.value)}
          >
            {instances.length === 0 ? <option value="">尚未安装实例</option> : null}
            {instances.map((item) => (
              <option key={item.id} value={item.id}>
                {item.displayName}
                {item.minecraft.length > 0 ? ` · ${item.minecraft}` : ""} · {item.loader}
              </option>
            ))}
          </AppSelect>
          <button type="button" className="btn primary" disabled={!current} onClick={() => void launch()}>
            启动
          </button>
          <button
            type="button"
            className="btn ghost"
            disabled={!current}
            onClick={() => void openFolderCommand("version").then((result) => notify(result.message))}
          >
            版本文件夹
          </button>
          <button type="button" className="btn ghost" style={{ marginRight: 20 }} onClick={() => void refresh()}>
            刷新
          </button>
        </div>
        <p className="muted">
          {instances.length === 0
            ? "尚未找到已安装实例。请先在下载页安装或导入整合包。"
            : `共 ${instances.length} 个实例 · 当前 ${current?.displayName ?? selected} · ${current?.minecraft ?? ""} · ${current?.loader ?? ""}`}
        </p>
      </div>
      )}

      {embedded ? (
        <div className="tab-pill" ref={tabRef}>
          <span
            className="tab-indicator"
            style={{ transform: `translateX(${indicator.left}px)`, width: indicator.width }}
            aria-hidden="true"
          />
          {TABS.map(([key, label]) => (
            <button
              key={key}
              type="button"
              data-tab={key}
              className={`tab-pill-item${tab === key ? " active" : ""}`}
              onClick={() => setTab(key)}
            >
              {label}
            </button>
          ))}
        </div>
      ) : (
        <div className="tabs" style={{ marginTop: 12 }}>
          {TABS.map(([key, label]) => (
            <button
              key={key}
              type="button"
              className={`tab ${tab === key ? "active" : ""}`}
              onClick={() => setTab(key)}
            >
              {label}
            </button>
          ))}
        </div>
      )}

      <div className={`instance-tab-body${tabOut ? " is-fading" : ""}`}>
        {shownTab === "content" ? (
          <section className="card instance-card">
            <div className="instance-scroll">
              <div className="mod-list">
                {mods?.length ? (
                  mods.map((mod) => {
                    const displayFile = displayModFile(mod.file);
                    const effectiveEnabled =
                      displayFile in optimisticEnabled ? optimisticEnabled[displayFile] : mod.enabled;
                    const isBusy = busyModId === mod.id || Boolean(togglingMods[displayFile]);
                    const iconUrl = mod.icon || modIcons[mod.id] || getCachedModIcon(mod) || null;
                    const showImage = Boolean(iconUrl && !failedIconIds[displayFile]);
                    return (
                      <div
                        key={displayFile}
                        className={`mod-row${!effectiveEnabled ? " is-disabled" : ""}`}
                      >
                        <div className="mod-icon" aria-hidden="true">
                          {showImage && iconUrl ? (
                            <img
                              className="mod-icon-img"
                              src={iconUrl}
                              alt=""
                              loading="lazy"
                              onError={() =>
                                setFailedIconIds((previous) =>
                                  previous[displayFile] ? previous : { ...previous, [displayFile]: true },
                                )
                              }
                            />
                          ) : (
                            <SvgIcon src={cubeIcon} className="mod-icon-fallback" />
                          )}
                        </div>
                        <div className="mod-info">
                          <span className="mod-name">{mod.name}</span>
                          <span className="mod-meta">
                            {displayFile}
                            {mod.version.length > 0 ? ` · ${mod.version}` : ""} · {formatSize(mod.size)}
                          </span>
                        </div>
                        <div className="mod-actions">
                          <button
                            type="button"
                            className={`mod-action-btn${effectiveEnabled ? " is-disable" : " is-enable"}`}
                            data-tip={effectiveEnabled ? "禁用模组" : "启用模组"}
                            aria-label={effectiveEnabled ? "禁用模组" : "启用模组"}
                            disabled={isBusy}
                            onClick={() => void toggleMod(mod.id, mod.file, !effectiveEnabled)}
                          >
                            <SvgIcon src={effectiveEnabled ? banIcon : checkIcon} />
                          </button>
                          <button
                            type="button"
                            className="mod-action-btn is-delete"
                            data-tip="删除模组"
                            aria-label="删除模组"
                            disabled={isBusy}
                            onClick={() => void deleteMod(mod.id, mod.name)}
                          >
                            <SvgIcon src={trashIcon} />
                          </button>
                        </div>
                      </div>
                    );
                  })
                ) : (
                  <p className="muted">当前实例没有可管理的模组。</p>
                )}
              </div>
            </div>
          </section>
        ) : null}

        {shownTab === "launch" ? (
          <InstanceLaunchSettings
            form={form}
            inherit={inherit}
            onFormChange={setForm}
            onInheritChange={setInherit}
            onStatusChange={notify}
            onSave={() => void saveOptions()}
            onReload={() => void loadOptions(selected, true)}
          />
        ) : null}

        {shownTab === "maintenance" ? (
          <section className="card instance-card">
            <div className="instance-scroll">
              <div className="stack" style={{ gap: 10, paddingTop: 8 }}>
                <span className="field-label">克隆为独立实例</span>
                <div className="row" style={{ gap: 8 }}>
                  <AppInput placeholder="新实例名称"
                    value={cloneName}
                    onChange={(event) => setCloneName(event.target.value)}
                  />
                  <button type="button" className="btn primary" onClick={() => void clone()}>
                    克隆
                  </button>
                </div>
                <div className="row" style={{ gap: 14 }}>
                  <label className="checkbox">
                    <input type="checkbox" checked={cloneSaves} onChange={(event) => setCloneSaves(event.target.checked)} />
                    包含存档
                  </label>
                  <label className="checkbox">
                    <input
                      type="checkbox"
                      checked={cloneServers}
                      onChange={(event) => setCloneServers(event.target.checked)}
                    />
                    包含服务器列表
                  </label>
                </div>

                <span className="field-label">导出整合包 ZIP</span>
                <div className="row" style={{ gap: 14 }}>
                  <label className="checkbox">
                    <input type="checkbox" checked={exportSaves} onChange={(event) => setExportSaves(event.target.checked)} />
                    包含存档
                  </label>
                  <label className="checkbox">
                    <input
                      type="checkbox"
                      checked={exportServers}
                      onChange={(event) => setExportServers(event.target.checked)}
                    />
                    包含服务器列表
                  </label>
                  <button
                    type="button"
                    className="btn ghost"
                    disabled={!current}
                    onClick={() => void exportPack()}
                  >
                    选择导出位置
                  </button>
                </div>

                <span className="field-label">卸载 / 删除版本</span>
                <p className="muted">确认后将版本移入游戏目录下的 .mcugl-trash，保留共享数据。</p>
                <button
                  type="button"
                  className="btn ghost"
                  style={{ alignSelf: "flex-start" }}
                  disabled={!current}
                  onClick={() => void previewUninstall().catch((error: unknown) => notify(String(error)))}
                >
                  预览卸载范围
                </button>
                <div className="stack" style={{ gap: 6 }}>
                  {uninstall ? (
                    <div className="stack" style={{ gap: 6 }}>
                      <span className="field-label">卸载 {uninstall.name}</span>
                      <p className="muted">{uninstall.notice}</p>
                      {uninstall.paths.map((path) => (
                        <span className="muted" key={path}>
                          · {path}
                        </span>
                      ))}
                      <label className="checkbox">
                        <input
                          type="checkbox"
                          checked={confirmed}
                          onChange={(event) => setConfirmed(event.target.checked)}
                        />
                        我已检查删除范围并确认备份
                      </label>
                      <button
                        type="button"
                        className="btn ghost"
                        style={{ alignSelf: "flex-start" }}
                        disabled={!confirmed}
                        onClick={() => void applyUninstall()}
                      >
                        确认卸载
                      </button>
                    </div>
                  ) : (
                    <p className="muted">尚未生成卸载预览。</p>
                  )}
                </div>

                <span className="field-label">内容更新</span>
                <p className="muted">只检查通过启动器管理的内容；执行前会再次核对本地指纹。</p>
                <button
                  type="button"
                  className="btn ghost"
                  style={{ alignSelf: "flex-start" }}
                  disabled={!current}
                  onClick={() => void checkUpdates()}
                >
                  检查内容更新
                </button>
                <div className="stack" style={{ gap: 6 }}>
                  {updates ? (
                    updates.items.length === 0 ? (
                      <p className="muted">当前实例没有启动器管理的内容。</p>
                    ) : (
                      <>
                        {updates.items.map((item) => (
                          <label className="checkbox" key={item.id}>
                            <input
                              type="checkbox"
                              disabled={!item.available}
                              checked={selectedUpdates.includes(item.id)}
                              onChange={(event) =>
                                setSelectedUpdates((previous) =>
                                  event.target.checked
                                    ? [...previous, item.id]
                                    : previous.filter((id) => id !== item.id),
                                )
                              }
                            />
                            {item.name} · {item.before} → {item.after.length > 0 ? item.after : item.error}
                          </label>
                        ))}
                        <button
                          type="button"
                          className="btn ghost"
                          style={{ alignSelf: "flex-start" }}
                          onClick={() => void previewUpdates()}
                        >
                          生成所选更新预览
                        </button>
                      </>
                    )
                  ) : (
                    <p className="muted">尚未检查内容更新。</p>
                  )}
                </div>
                <div className="stack" style={{ gap: 6 }}>
                  {updatePreview ? (
                    <>
                      <span className="field-label">
                        更新预览 · {(updatePreview.bytes / 1048576).toFixed(2)} MiB
                      </span>
                      {updatePreview.changes.map((change) => (
                        <span className="muted" key={`${change.project}-${change.path}`}>
                          {change.project}: {change.before} → {change.after}
                          {"\n"}
                          {change.path}
                        </span>
                      ))}
                      <button
                        type="button"
                        className="btn ghost"
                        style={{ alignSelf: "flex-start" }}
                        onClick={() => void applyUpdates()}
                      >
                        按预览加入更新队列
                      </button>
                    </>
                  ) : (
                    <p className="muted">尚未生成更新预览。</p>
                  )}
                </div>
              </div>
            </div>
          </section>
        ) : null}
      </div>

    </div>
  );
}
