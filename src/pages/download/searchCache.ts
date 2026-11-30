import type { ContentDetailInfo, SearchContentFilters } from '../../api/commands/content';
import type { ContentItem, ResourceVersionsInfo, VanillaVersionInfo } from '../../types/launcher';

export interface CachedSearchEntry {
    items: ContentItem[];
    status: string;
}

const MAX_SEARCH_ENTRIES = 60;
const MAX_VERSION_ENTRIES = 60;
const MAX_DETAIL_ENTRIES = 60;

const searchCache = new Map<string, CachedSearchEntry>();
const versionsCache = new Map<string, ResourceVersionsInfo>();
const detailCache = new Map<string, ContentDetailInfo>();
const queryByCategory = new Map<string, string>();
let vanillaCache: VanillaVersionInfo[] | null = null;
let rememberedPickInstanceId = '';
let rememberedPackGame = '';
let rememberedPackLoader = '';

function normalizeList(list?: string[]): string {
    if (!list || list.length === 0) return '';
    return [...new Set(list.map((v) => v.trim().toLowerCase()).filter(Boolean))].sort().join(',');
}

export function makeSearchCacheKey(
    category: string,
    query: string,
    game: string,
    loader: string,
    filters?: SearchContentFilters,
): string {
    return [
        category,
        query.trim().toLowerCase(),
        game.trim().toLowerCase(),
        loader.trim().toLowerCase(),
        normalizeList(filters?.gameVersions),
        normalizeList(filters?.loaders),
        normalizeList(filters?.excludedLoaders),
        normalizeList(filters?.categories),
        normalizeList(filters?.excludedCategories),
    ].join('\0');
}

export function getCachedSearch(key: string): CachedSearchEntry | undefined {
    const hit = searchCache.get(key);
    if (!hit) return undefined;
    // 刷新 LRU 顺序
    searchCache.delete(key);
    searchCache.set(key, hit);
    return hit;
}

export function setCachedSearch(key: string, entry: CachedSearchEntry): void {
    searchCache.delete(key);
    searchCache.set(key, entry);
    if (searchCache.size > MAX_SEARCH_ENTRIES) {
        const oldest = searchCache.keys().next().value;
        if (oldest !== undefined) searchCache.delete(oldest);
    }
}

export function makeVersionsCacheKey(id: string, game: string, loader: string): string {
    return `${id}\0${game.trim().toLowerCase()}\0${loader.trim().toLowerCase()}`;
}

export function getCachedVersions(key: string): ResourceVersionsInfo | undefined {
    const hit = versionsCache.get(key);
    if (!hit) return undefined;
    versionsCache.delete(key);
    versionsCache.set(key, hit);
    return hit;
}

export function setCachedVersions(key: string, value: ResourceVersionsInfo): void {
    versionsCache.delete(key);
    versionsCache.set(key, value);
    if (versionsCache.size > MAX_VERSION_ENTRIES) {
        const oldest = versionsCache.keys().next().value;
        if (oldest !== undefined) versionsCache.delete(oldest);
    }
}

export function getCachedDetail(id: string): ContentDetailInfo | undefined {
    const hit = detailCache.get(id);
    if (!hit) return undefined;
    detailCache.delete(id);
    detailCache.set(id, hit);
    return hit;
}

export function setCachedDetail(id: string, value: ContentDetailInfo): void {
    detailCache.delete(id);
    detailCache.set(id, value);
    if (detailCache.size > MAX_DETAIL_ENTRIES) {
        const oldest = detailCache.keys().next().value;
        if (oldest !== undefined) detailCache.delete(oldest);
    }
}

export function getCategoryQuery(category: string): string {
    return queryByCategory.get(category) ?? '';
}

export function setCategoryQuery(category: string, query: string): void {
    queryByCategory.set(category, query);
}

export function getCachedVanilla(): VanillaVersionInfo[] | null {
    return vanillaCache;
}

export function setCachedVanilla(items: VanillaVersionInfo[]): void {
    vanillaCache = items;
}

export function getRememberedDownloadFilters(): {
    pickInstanceId: string;
    packGame: string;
    packLoader: string;
} {
    return {
        pickInstanceId: rememberedPickInstanceId,
        packGame: rememberedPackGame,
        packLoader: rememberedPackLoader,
    };
}

export function setRememberedPickInstanceId(id: string): void {
    rememberedPickInstanceId = id;
}

export function setRememberedPackFilters(game: string, loader: string): void {
    rememberedPackGame = game;
    rememberedPackLoader = loader;
}
