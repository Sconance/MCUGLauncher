import { readAvatar } from "../api/commands/accounts";
import type { AvatarInfo } from "../types/launcher";

const cache = new Map<string, AvatarInfo>();
const inFlight = new Map<string, Promise<AvatarInfo>>();

/** 同步读取某个账号已缓存的头像信息。 */
export function getCachedAccountAvatar(accountId: string): AvatarInfo | undefined {
  return cache.get(accountId);
}

/** 获取当前已缓存的所有账号头像快照。 */
export function getAllCachedAccountAvatars(): Record<string, AvatarInfo> {
  return Object.fromEntries(cache.entries());
}

/** 写入或更新某个账号的头像缓存。 */
export function setCachedAccountAvatar(accountId: string, info: AvatarInfo): void {
  cache.set(accountId, info);
}

/**
 * 读取指定账号头像并写入共享缓存；同一账号并发请求会自动去重。
 * `refresh = true` 时强制向后端重新拉取。
 */
export function loadAccountAvatar(accountId: string, refresh = false): Promise<AvatarInfo> {
  if (!refresh) {
    const hit = cache.get(accountId);
    if (hit) return Promise.resolve(hit);
    const pending = inFlight.get(accountId);
    if (pending) return pending;
  }
  const request = readAvatar({ accountId, refresh })
    .then((info) => {
      cache.set(accountId, info);
      return info;
    })
    .finally(() => {
      if (inFlight.get(accountId) === request) {
        inFlight.delete(accountId);
      }
    });
  inFlight.set(accountId, request);
  return request;
}
