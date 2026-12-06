import { call } from "../invoke";
import type {
  ContentSearchResult,
  LoaderListInfo,
  PackPreviewInfo,
  ResourceVersionsInfo,
  SavedInfo,
  VanillaVersionInfo,
} from "../../types/launcher";

export interface ContentDonationLink {
  id: string;
  platform: string;
  url: string;
}

export interface ContentLicenseInfo {
  id: string;
  name: string;
  url?: string | null;
}

export interface ContentGalleryItem {
  url: string;
  rawUrl?: string | null;
  title?: string | null;
  description?: string | null;
  featured: boolean;
  created: string;
}

export interface ContentDetailInfo {
  id: string;
  slug: string;
  title: string;
  description: string;
  body: string;
  iconUrl?: string | null;
  downloads: number;
  followers: number;
  categories: string[];
  additionalCategories: string[];
  loaders: string[];
  gameVersions: string[];
  clientSide: string;
  serverSide: string;
  projectType: string;
  published: string;
  updated: string;
  issuesUrl?: string | null;
  sourceUrl?: string | null;
  wikiUrl?: string | null;
  discordUrl?: string | null;
  donationUrls: ContentDonationLink[];
  license?: ContentLicenseInfo | null;
  gallery: ContentGalleryItem[];
  projectUrl: string;
}

export interface SearchContentFilters {
  gameVersions?: string[];
  loaders?: string[];
  excludedLoaders?: string[];
  categories?: string[];
  excludedCategories?: string[];
}

/** 按分类与关键词搜索资源项目；`game` / `loader` 用于按实例的版本与加载器过滤，`filters` 用于服务端多条件筛选。 */
export const searchContent = (
  category: string,
  query: string,
  game = "",
  loader = "",
  filters?: SearchContentFilters,
) =>
  call<ContentSearchResult>("search_content", {
    category,
    query,
    game,
    loader,
    gameVersions: filters?.gameVersions,
    loaders: filters?.loaders,
    excludedLoaders: filters?.excludedLoaders,
    categories: filters?.categories,
    excludedCategories: filters?.excludedCategories,
  });

/** 读取项目详情（Modrinth 完整 Markdown 描述、图库、兼容性与外链）。 */
export const getContentDetail = (id: string) =>
  call<ContentDetailInfo>("get_content_detail", { id });

/** 读取项目的兼容版本与安装令牌；`game` / `loader` 留空表示返回全部版本。 */
export const listContentVersions = (
  id: string,
  options?: { requestId?: string; game?: string; loader?: string },
) =>
  call<ResourceVersionsInfo>("list_content_versions", {
    id,
    requestId: options?.requestId ?? "",
    game: options?.game ?? "",
    loader: options?.loader ?? "",
  });

/** 将资源版本加入下载队列；`mode` 为 instance（安装到实例，需传 `instanceId`）或 local（下载到目录）。 */
export const queueContentVersion = (
  token: string,
  versionId: string,
  mode = "instance",
  path = "",
  instanceId = "",
) =>
  call<SavedInfo>("queue_content_version", {
    token,
    versionId,
    mode,
    path,
    instanceId: instanceId || undefined,
  });

/** 收藏或取消收藏资源项目。 */
export const toggleBookmark = (id: string, name: string, description: string, kind: string) =>
  call<SavedInfo>("toggle_bookmark", { id, name, description, kind });

/** 读取 Mojang 原版版本清单。 */
export const listVanillaVersions = () => call<VanillaVersionInfo[]>("list_vanilla_versions");

/** 读取中文 Minecraft Wiki 原版版本主题映射（后端自带 24 小时本地缓存）。 */
export const listVanillaThemes = (forceRefresh = false) =>
  call<Record<string, string>>("list_vanilla_themes", { forceRefresh });

/** 安装指定原版版本，可指定自定义实例名。 */
export const installVanilla = (minecraftVersion: string, instanceName?: string) =>
  call<SavedInfo>("install_vanilla", {
    minecraftVersion,
    instanceName: instanceName?.trim() || undefined,
  });

/** 读取指定游戏版本可用的加载器版本。 */
export const listLoaders = (minecraftVersion: string, loader: string) =>
  call<LoaderListInfo>("list_loaders", { minecraftVersion, loader });

/** 安装指定加载器版本，可指定自定义实例名。 */
export const installLoader = (
  minecraftVersion: string,
  loader: string,
  loaderVersion: string,
  instanceName?: string,
) =>
  call<SavedInfo>("install_loader", {
    minecraftVersion,
    loader,
    loaderVersion,
    instanceName: instanceName?.trim() || undefined,
  });

/** 读取整合包预览信息（名称、游戏版本、加载器）。 */
export const previewPack = (path: string) => call<PackPreviewInfo>("preview_pack", { path });

/** 确认导入整合包到指定目录。 */
export const confirmPack = (planId: string, name: string, directory: string) =>
  call<SavedInfo>("confirm_pack", { planId, name, directory });
