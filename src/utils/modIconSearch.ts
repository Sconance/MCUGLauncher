import { searchContent } from "../api/commands/content";
import type { ContentItem, ModInfo } from "../types/launcher";

const STORAGE_KEY = "mcugl:mod-icon-cache:v1";
const HIT_TTL_MS = 7 * 24 * 60 * 60 * 1000;
const MISS_TTL_MS = 24 * 60 * 60 * 1000;
const MAX_CACHE_ENTRIES = 500;
const MAX_CONCURRENT = 3;

interface StoredEntry {
  url: string | null;
  ts: number;
}

const memoryCache = new Map<string, StoredEntry>();
const inFlight = new Map<string, Promise<string | null>>();
let storageHydrated = false;
let activeWorkers = 0;
const waitQueue: (() => void)[] = [];

function hydrateStorage(): void {
  if (storageHydrated) return;
  storageHydrated = true;
  if (typeof window === "undefined") return;
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return;
    const parsed = JSON.parse(raw) as Record<string, StoredEntry>;
    const now = Date.now();
    for (const [key, entry] of Object.entries(parsed)) {
      if (!entry || typeof entry.ts !== "number") continue;
      const ttl = entry.url ? HIT_TTL_MS : MISS_TTL_MS;
      if (now - entry.ts < ttl) {
        memoryCache.set(key, entry);
      }
    }
  } catch {
    // 忽略损坏的本地缓存
  }
}

function persistStorage(): void {
  if (typeof window === "undefined") return;
  try {
    if (memoryCache.size > MAX_CACHE_ENTRIES) {
      const sorted = [...memoryCache.entries()].sort((a, b) => b[1].ts - a[1].ts);
      memoryCache.clear();
      for (const [key, entry] of sorted.slice(0, MAX_CACHE_ENTRIES)) {
        memoryCache.set(key, entry);
      }
    }
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(Object.fromEntries(memoryCache)));
  } catch {
    // localStorage 不可用或配额不足时静默降级为纯内存缓存
  }
}

function normalizeToken(value: string): string {
  return value
    .toLowerCase()
    .replace(/[^a-z0-9\u4e00-\u9fff]+/g, "");
}

function tokenize(value: string): string[] {
  return value
    .toLowerCase()
    .split(/[^a-z0-9\u4e00-\u9fff]+/)
    .filter((token) => token.length >= 2);
}

/** 从模组名称或文件名提取适合 Modrinth 搜索的干净关键词。 */
export function buildModSearchQuery(mod: Pick<ModInfo, "name" | "file">): string {
  const rawName = mod.name.trim();
  const base =
    rawName.length > 0 && !/\.jar(\.disabled)?$/i.test(rawName)
      ? rawName
      : mod.file
          .replace(/\.disabled$/i, "")
          .replace(/\.jar$/i, "")
          .replace(/[-_+]?(fabric|forge|neoforge|quilt|mc\d[\d.]*|v?\d+\.\d+[\w.+-]*).*$/i, "")
          .replace(/[-_]+/g, " ")
          .trim();
  return base.replace(/\s+/g, " ").trim();
}

export function modIconCacheKey(mod: Pick<ModInfo, "name" | "file">): string {
  return normalizeToken(buildModSearchQuery(mod));
}

function pickBestIcon(query: string, items: ContentItem[]): string | null {
  const normQuery = normalizeToken(query);
  if (normQuery.length < 2) return null;
  const queryTokens = tokenize(query);

  let bestUrl: string | null = null;
  let bestScore = 0;

  for (let i = 0; i < items.length; i += 1) {
    const item = items[i];
    const icon = item.icon?.trim();
    if (!icon || !/^https?:\/\//i.test(icon)) continue;

    const normName = normalizeToken(item.name);
    const normId = normalizeToken(item.id);
    let score = 0;

    if (normName === normQuery || normId === normQuery) {
      score = 100;
    } else if (
      normName.startsWith(normQuery) ||
      normQuery.startsWith(normName) ||
      normId.startsWith(normQuery)
    ) {
      score = 80;
    } else if (normName.includes(normQuery) || normQuery.includes(normName)) {
      score = 65;
    } else if (i === 0 && queryTokens.length > 0) {
      const candidateTokens = new Set([...tokenize(item.name), ...tokenize(item.id)]);
      const overlap = queryTokens.filter((token) => candidateTokens.has(token)).length;
      if (overlap > 0) {
        score = 45;
      }
    }

    if (score > bestScore) {
      bestScore = score;
      bestUrl = icon;
    }
  }

  return bestScore >= 45 ? bestUrl : null;
}

function acquireSlot(): Promise<void> {
  if (activeWorkers < MAX_CONCURRENT) {
    activeWorkers += 1;
    return Promise.resolve();
  }
  return new Promise((resolve) => {
    waitQueue.push(() => {
      activeWorkers += 1;
      resolve();
    });
  });
}

function releaseSlot(): void {
  activeWorkers = Math.max(0, activeWorkers - 1);
  const next = waitQueue.shift();
  if (next) next();
}

/** 同步读取已缓存的模组图标 URL；未缓存返回 undefined，已确认无图标返回 null。 */
export function getCachedModIcon(mod: Pick<ModInfo, "name" | "file">): string | null | undefined {
  hydrateStorage();
  const key = modIconCacheKey(mod);
  if (!key) return null;
  const entry = memoryCache.get(key);
  if (!entry) return undefined;
  const ttl = entry.url ? HIT_TTL_MS : MISS_TTL_MS;
  if (Date.now() - entry.ts >= ttl) {
    memoryCache.delete(key);
    return undefined;
  }
  return entry.url;
}

/**
 * 通过内核 `search_content` 命令按模组名搜索并缓存图标（带并发限流、去重与本地持久化）。
 */
export function resolveModIcon(mod: Pick<ModInfo, "name" | "file">): Promise<string | null> {
  const cached = getCachedModIcon(mod);
  if (cached !== undefined) return Promise.resolve(cached);

  const query = buildModSearchQuery(mod);
  const key = normalizeToken(query);
  if (key.length < 2) return Promise.resolve(null);

  const existing = inFlight.get(key);
  if (existing) return existing;

  const task = (async () => {
    await acquireSlot();
    try {
      const result = await searchContent("mod", query);
      const url = pickBestIcon(query, result.items);
      memoryCache.set(key, { url, ts: Date.now() });
      persistStorage();
      return url;
    } catch {
      return null;
    } finally {
      releaseSlot();
      inFlight.delete(key);
    }
  })();

  inFlight.set(key, task);
  return task;
}
