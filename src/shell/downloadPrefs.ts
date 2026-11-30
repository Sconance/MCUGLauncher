import { useEffect, useState } from "react";
import type { InstanceInfo, ResourceVersionInfo } from "../types/launcher";

const PREFER_RELEASE_KEY = "mcugl.download.preferRelease";
const listeners = new Set<(value: boolean) => void>();

/** 读取「默认优先下载正式版」偏好，默认为 true（优先正式版，无正式版时回退测试版）。 */
export function getPreferReleaseDownload(): boolean {
  const raw = window.localStorage.getItem(PREFER_RELEASE_KEY);
  return raw === "false" ? false : true;
}

/** 更新「默认优先下载正式版」偏好并通知订阅组件。 */
export function setPreferReleaseDownload(value: boolean): void {
  window.localStorage.setItem(PREFER_RELEASE_KEY, value ? "true" : "false");
  listeners.forEach((listener) => listener(value));
}

/** 订阅「默认优先下载正式版」偏好。 */
export function usePreferReleaseDownload(): boolean {
  const [preferRelease, setPreferRelease] = useState<boolean>(getPreferReleaseDownload);

  useEffect(() => {
    listeners.add(setPreferRelease);
    return () => {
      listeners.delete(setPreferRelease);
    };
  }, []);

  return preferRelease;
}

/** 归一化版本通道类型。 */
export function normalizeVersionChannel(versionType?: string): "release" | "beta" | "alpha" {
  const value = (versionType ?? "release").trim().toLowerCase();
  if (value === "alpha") return "alpha";
  if (value === "beta") return "beta";
  return "release";
}

/**
 * 根据下载通道偏好从已按时间倒序排列的兼容版本列表中选出默认版本：
 * - preferRelease = true：优先最新正式版 → 无正式版则最新 Beta → 再无则最新 Alpha/任意最新
 * - preferRelease = false：直接取最新版本（不限正式版/测试版）
 */
export function pickPreferredVersion(
  items: ResourceVersionInfo[],
  preferRelease: boolean,
): ResourceVersionInfo | null {
  if (items.length === 0) return null;
  if (!preferRelease) return items[0];
  const release = items.find((item) => normalizeVersionChannel(item.versionType) === "release");
  if (release) return release;
  const beta = items.find((item) => normalizeVersionChannel(item.versionType) === "beta");
  if (beta) return beta;
  return items[0];
}

/** 判断一个实例的加载器与游戏版本在给定全量版本列表中兼容的所有版本。 */
export function filterVersionsForInstance(
  items: ResourceVersionInfo[],
  instance: Pick<InstanceInfo, "minecraft" | "loader">,
): ResourceVersionInfo[] {
  const game = instance.minecraft.trim();
  const rawLoader = instance.loader.trim().toLowerCase();
  const isVanilla = !rawLoader || rawLoader === "vanilla" || rawLoader === "原版";

  return items.filter((version) => {
    const gvs = version.gameVersions ?? [];
    const lds = (version.loaders ?? []).map((entry) => entry.trim().toLowerCase());
    const gameOk = !game || gvs.length === 0 || gvs.includes(game);
    if (!gameOk) return false;
    if (lds.length === 0) return true;
    if (isVanilla) {
      return lds.includes("minecraft") || lds.includes("vanilla");
    }
    return lds.includes(rawLoader);
  });
}
