import { openUrl, revealItemInDir } from "@tauri-apps/plugin-opener";
import { isDemoMode, isTauri } from "./invoke";

/**
 * 桌面壳本地能力桥接（不在 `mcugl.kernel/v1` 内核方法表内）。
 * 演示模式或非 Tauri 环境下返回 false，由调用方优雅回退。
 */
export async function revealInFileManager(path: string): Promise<boolean> {
  if (isDemoMode() || !isTauri()) return false;
  try {
    await revealItemInDir(path);
    return true;
  } catch {
    return false;
  }
}

/** 用系统默认浏览器打开 http/https 外部链接。 */
export async function openExternalUrl(rawUrl: string): Promise<boolean> {
  let parsed: URL;
  try {
    parsed = new URL(rawUrl);
  } catch {
    return false;
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return false;
  }
  if (!isDemoMode() && isTauri()) {
    try {
      await openUrl(parsed.toString());
      return true;
    } catch {
      // 回退到 window.open
    }
  }
  window.open(parsed.toString(), "_blank", "noopener,noreferrer");
  return true;
}
