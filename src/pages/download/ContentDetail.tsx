import { useCallback, useEffect, useMemo, useState, type CSSProperties } from 'react';
import { createPortal } from 'react-dom';
import type { ContentDetailInfo } from '../../api/commands/content';
import { openExternalUrl } from '../../api/shellBridge';
import { AppSelect } from '../../components/AppInput';
import SvgIcon from '../../components/SvgIcon';
import chevronDownIcon from '../../assets/icons/ui/chevron-down.svg';
import chevronLeftIcon from '../../assets/icons/ui/chevron-left.svg';
import chevronRightIcon from '../../assets/icons/ui/chevron-right.svg';
import closeIcon from '../../assets/icons/ui/close.svg';
import downloadIcon from '../../assets/icons/ui/download.svg';
import jumpIcon from '../../assets/icons/ui/jump.svg';
import navBookmarks from '../../assets/icons/nav/nav-bookmarks.svg';
import type {
    ContentItem,
    InstanceInfo,
    ResourceVersionInfo,
    ResourceVersionsInfo,
} from '../../types/launcher';
import { isAprilFoolsId, resolveSnapshotTargetRelease } from '../vanillaThemes';
import { formatTagLabel, getLoaderIcon, getTagIcon, isModLoaderTag } from './modIcons';
import MarkdownView from './MarkdownView';
import QuickDownloadDialog from './QuickDownloadDialog';

interface ContentDetailProps {
    item: ContentItem;
    /** 返回按钮上的文字，取当前分区的名称 */
    categoryLabel: string;
    /** 当前选中的实例；为空表示「不选择实例」，按游戏版本与加载器分类展示 */
    scopedInstance?: InstanceInfo;
    detail: ContentDetailInfo | null;
    detailLoading: boolean;
    detailError: string;
    onReloadDetail: () => void;
    bookmarked: boolean;
    onToggleBookmark: () => void;
    versions: ResourceVersionsInfo | null;
    versionsLoading: boolean;
    versionsExiting?: boolean;
    versionsHint: string;
    versionId: string;
    onVersionChange: (id: string) => void;
    targetMode: string;
    onTargetModeChange: (mode: string) => void;
    /** 整合包 / 数据包 / 未选实例时只能下载到目录 */
    localOnly: boolean;
    onLoadVersions: () => void;
    onDownload: () => void;
    onQuickDownload: (token: string, versionId: string, mode: 'instance' | 'local') => void;
    onBack: () => void;
}

type DetailTab = 'description' | 'gallery' | 'versions';

interface LightboxState {
    items: Array<{ src: string; title?: string; description?: string }>;
    index: number;
}

const LOADER_DISPLAY: Record<string, string> = {
    neoforge: 'NeoForge',
    fabric: 'Fabric',
    forge: 'Forge',
    quilt: 'Quilt',
    liteloader: 'LiteLoader',
    rift: 'Rift',
    iris: 'Iris',
    optifine: 'OptiFine',
    minecraft: '原版',
    vanilla: '原版',
};

const LOADER_RANK: Record<string, number> = {
    neoforge: 0,
    fabric: 1,
    forge: 2,
    quilt: 3,
    iris: 4,
    optifine: 5,
};

function formatLoaderLabel(raw: string): string {
    const key = raw.trim().toLowerCase();
    return LOADER_DISPLAY[key] ?? (raw.length > 0 ? raw[0].toUpperCase() + raw.slice(1) : '通用');
}

function formatCompactCount(value: number): string {
    if (!Number.isFinite(value) || value <= 0) return '0';
    if (value >= 100_000_000) {
        return `${(value / 100_000_000).toFixed(2).replace(/\.?0+$/, '')}亿`;
    }
    if (value >= 10_000) {
        return `${(value / 10_000).toFixed(1).replace(/\.0$/, '')}万`;
    }
    return value.toLocaleString();
}

function formatIsoDate(raw: string): string {
    if (!raw) return '';
    const date = new Date(raw);
    if (Number.isNaN(date.getTime())) return raw.slice(0, 10);
    const y = date.getFullYear();
    const m = String(date.getMonth() + 1).padStart(2, '0');
    const d = String(date.getDate()).padStart(2, '0');
    return `${y}-${m}-${d}`;
}

function isPreviewVersion(versionType?: string): boolean {
    const t = (versionType ?? 'release').toLowerCase();
    return t === 'beta' || t === 'alpha';
}

function versionTypeBadge(versionType?: string): string {
    const t = (versionType ?? 'release').toLowerCase();
    if (t === 'alpha') return 'Alpha';
    if (t === 'beta') return 'Beta';
    return '';
}

/** 纯正式版本号判断（如 26.3、1.21.4、1.20） */
function isPureReleaseVersion(gameVersion: string): boolean {
    return /^\d+\.\d+(?:\.\d+)?$/.test(gameVersion.trim());
}

/** 取正式版本号的大版本系列（1.21.4 → 1.21；26.3 → 26.3） */
function toMajorSeries(releaseVersion: string): string {
    const match = /^(\d+\.\d+)/.exec(releaseVersion.trim());
    return match ? match[1] : releaseVersion.trim();
}

interface GameVersionBucket {
    majorLabel: string;
    groupVersionLabel: string;
    sortVersion: string;
    isSnapshot: boolean;
}

function classifyGameVersion(gameVersion: string): GameVersionBucket {
    const trimmed = gameVersion.trim();
    if (!trimmed) {
        return { majorLabel: '其他', groupVersionLabel: '其他', sortVersion: '', isSnapshot: true };
    }
    if (isAprilFoolsId(trimmed)) {
        return { majorLabel: '愚人节版', groupVersionLabel: '愚人节版', sortVersion: '', isSnapshot: true };
    }
    if (isPureReleaseVersion(trimmed)) {
        return {
            majorLabel: toMajorSeries(trimmed),
            groupVersionLabel: trimmed,
            sortVersion: trimmed,
            isSnapshot: false,
        };
    }
    const targetRelease = resolveSnapshotTargetRelease(trimmed);
    if (targetRelease) {
        const series = toMajorSeries(targetRelease);
        const label = `${series} 快照版`;
        return {
            majorLabel: label,
            groupVersionLabel: label,
            sortVersion: series,
            isSnapshot: true,
        };
    }
    return { majorLabel: '其他快照版', groupVersionLabel: '其他快照版', sortVersion: '', isSnapshot: true };
}

function compareVersionDesc(a: string, b: string): number {
    const parse = (value: string): { nums: number[]; isSnapshot: boolean } | null => {
        const match = value.match(/^(\d+)(?:\.(\d+))?(?:\.(\d+))?/);
        if (!match) return null;
        return {
            nums: [
                Number.parseInt(match[1], 10),
                Number.parseInt(match[2] ?? '0', 10),
                Number.parseInt(match[3] ?? '0', 10),
            ],
            isSnapshot: value.includes('快照'),
        };
    };
    const pa = parse(a);
    const pb = parse(b);
    if (pa && pb) {
        for (let i = 0; i < 3; i += 1) {
            if (pa.nums[i] !== pb.nums[i]) return pb.nums[i] - pa.nums[i];
        }
        if (pa.isSnapshot !== pb.isSnapshot) return pa.isSnapshot ? 1 : -1;
        return b.localeCompare(a);
    }
    if (pa) return -1;
    if (pb) return 1;
    return a.localeCompare(b);
}

/** 像 Modrinth 侧栏那样把密集小版本压缩为 `1.21.x` / `26.3` 等简洁胶囊。 */
function summarizeGameVersions(rawVersions: string[]): string[] {
    const releases = rawVersions.filter(isPureReleaseVersion);
    if (releases.length === 0) return rawVersions.slice(0, 12);
    const seriesMap = new Map<string, string[]>();
    for (const version of releases) {
        const series = toMajorSeries(version);
        const list = seriesMap.get(series) ?? [];
        if (!list.includes(version)) list.push(version);
        seriesMap.set(series, list);
    }
    return [...seriesMap.entries()]
        .sort(([a], [b]) => compareVersionDesc(a, b))
        .map(([series, list]) => {
            if (list.length === 1) return list[0];
            return `${series}.x`;
        });
}

function formatEnvironmentPills(clientSide: string, serverSide: string): string[] {
    const c = clientSide.toLowerCase();
    const s = serverSide.toLowerCase();
    if (!c && !s) return [];
    if (c === 'required' && s === 'unsupported') return ['仅客户端'];
    if (c === 'unsupported' && s === 'required') return ['仅服务端'];
    if (c === 'required' && s === 'required') return ['客户端与服务端'];
    if (c === 'optional' && s === 'optional') return ['客户端或服务端'];

    const pills: string[] = [];
    if (c === 'required') pills.push('客户端必需');
    else if (c === 'optional') pills.push('客户端可选');
    if (s === 'required') pills.push('服务端必需');
    else if (s === 'optional') pills.push('服务端可选');
    return pills;
}

interface VersionDrawerGroup {
    key: string;
    title: string;
    major: string;
    sortVersion: string;
    isSnapshot: boolean;
    loaderKey: string;
    preview: boolean;
    items: ResourceVersionInfo[];
}

function buildVersionGroups(items: ResourceVersionInfo[]): {
    majors: string[];
    groups: VersionDrawerGroup[];
} {
    const groupMap = new Map<string, VersionDrawerGroup>();
    const majorSet = new Set<string>();

    for (const item of items) {
        const games = item.gameVersions && item.gameVersions.length > 0 ? item.gameVersions : ['其他'];
        const loaders = item.loaders && item.loaders.length > 0 ? item.loaders : [''];
        const preview = isPreviewVersion(item.versionType);

        const bestPerMajor = new Map<string, GameVersionBucket>();
        for (const gv of games) {
            const bucket = classifyGameVersion(gv);
            majorSet.add(bucket.majorLabel);
            const prev = bestPerMajor.get(bucket.majorLabel);
            if (!prev || compareVersionDesc(bucket.sortVersion, prev.sortVersion) < 0) {
                bestPerMajor.set(bucket.majorLabel, bucket);
            }
        }

        for (const bucket of bestPerMajor.values()) {
            for (const loader of loaders) {
                const loaderKey = loader.trim().toLowerCase();
                const loaderLabel = loaderKey.length > 0 ? formatLoaderLabel(loaderKey) : '';
                const showPreviewSuffix = preview && !bucket.isSnapshot;
                const title = [loaderLabel, bucket.groupVersionLabel, showPreviewSuffix ? '预览版' : '']
                    .filter((part) => part.length > 0)
                    .join(' ');
                const key = `${loaderKey}|${bucket.groupVersionLabel}|${showPreviewSuffix ? 'preview' : 'release'}`;
                let group = groupMap.get(key);
                if (!group) {
                    group = {
                        key,
                        title,
                        major: bucket.majorLabel,
                        sortVersion: bucket.sortVersion,
                        isSnapshot: bucket.isSnapshot,
                        loaderKey,
                        preview: showPreviewSuffix,
                        items: [],
                    };
                    groupMap.set(key, group);
                }
                if (!group.items.some((existing) => existing.id === item.id)) {
                    group.items.push(item);
                }
            }
        }
    }

    const majors = [...majorSet].sort(compareVersionDesc);
    const groups = [...groupMap.values()].sort((a, b) => {
        const gameDiff = compareVersionDesc(
            a.isSnapshot ? `${a.sortVersion} 快照版` : a.sortVersion,
            b.isSnapshot ? `${b.sortVersion} 快照版` : b.sortVersion,
        );
        if (gameDiff !== 0) return gameDiff;
        if (a.preview !== b.preview) return a.preview ? 1 : -1;
        const rankA = LOADER_RANK[a.loaderKey] ?? 99;
        const rankB = LOADER_RANK[b.loaderKey] ?? 99;
        if (rankA !== rankB) return rankA - rankB;
        return a.title.localeCompare(b.title);
    });

    return { majors, groups };
}

/** 内容详情页（Modrinth 风格双栏布局，自适应启动器窗口宽度）。 */
export default function ContentDetail({
    item,
    categoryLabel,
    scopedInstance,
    detail,
    detailLoading,
    detailError,
    onReloadDetail,
    bookmarked,
    onToggleBookmark,
    versions,
    versionsLoading,
    versionsExiting = false,
    versionsHint,
    versionId,
    onVersionChange,
    targetMode,
    onTargetModeChange,
    localOnly,
    onLoadVersions,
    onDownload,
    onQuickDownload,
    onBack,
}: ContentDetailProps) {
    const [activeTab, setActiveTab] = useState<DetailTab>('description');
    const [selectedMajor, setSelectedMajor] = useState<string>('all');
    const [openGroups, setOpenGroups] = useState<Record<string, boolean>>({});
    const [showAllCompatVersions, setShowAllCompatVersions] = useState(false);
    const [copiedId, setCopiedId] = useState(false);
    const [lightbox, setLightbox] = useState<LightboxState | null>(null);
    const [quickDownloadOpen, setQuickDownloadOpen] = useState(false);

    const { majors, groups } = useMemo(
        () => buildVersionGroups(versions?.items ?? []),
        [versions?.items],
    );

    const visibleGroups = useMemo(
        () => (selectedMajor === 'all' ? groups : groups.filter((group) => group.major === selectedMajor)),
        [groups, selectedMajor],
    );

    // 切换项目时重置 Tab、版本筛选和侧栏展开状态
    useEffect(() => {
        setActiveTab('description');
        setShowAllCompatVersions(false);
        setCopiedId(false);
        setLightbox(null);
        setQuickDownloadOpen(false);
    }, [item.id]);

    // 切换模组或重新加载版本时重置筛选并默认展开第一个抽屉
    useEffect(() => {
        setSelectedMajor('all');
        if (groups.length > 0) {
            setOpenGroups({ [groups[0].key]: true });
        } else {
            setOpenGroups({});
        }
    }, [item.id, versions?.requestId, groups.length > 0 ? groups[0].key : '']);

    // 切换大版本药丸时默认展开该筛选下的第一个抽屉
    useEffect(() => {
        if (visibleGroups.length === 0) return;
        const firstKey = visibleGroups[0].key;
        setOpenGroups((current) => {
            if (visibleGroups.some((group) => current[group.key])) return current;
            return { ...current, [firstKey]: true };
        });
    }, [selectedMajor, visibleGroups]);

    // 灯箱键盘支持
    useEffect(() => {
        if (!lightbox) return;
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key === 'Escape') {
                setLightbox(null);
            } else if (event.key === 'ArrowLeft' && lightbox.items.length > 1) {
                setLightbox((prev) =>
                    prev
                        ? { ...prev, index: (prev.index - 1 + prev.items.length) % prev.items.length }
                        : null,
                );
            } else if (event.key === 'ArrowRight' && lightbox.items.length > 1) {
                setLightbox((prev) =>
                    prev ? { ...prev, index: (prev.index + 1) % prev.items.length } : null,
                );
            }
        };
        window.addEventListener('keydown', onKeyDown);
        return () => window.removeEventListener('keydown', onKeyDown);
    }, [lightbox]);

    const toggleGroup = (key: string) => {
        setOpenGroups((current) => ({ ...current, [key]: !current[key] }));
    };

    const handleMarkdownImageClick = useCallback((src: string, alt: string) => {
        setLightbox({ items: [{ src, title: alt || undefined }], index: 0 });
    }, []);

    const displayTitle = detail?.title?.trim() || item.name;
    const displayDesc = detail?.description?.trim() || item.description;
    const displayIcon = detail?.iconUrl || item.icon;
    const displayDownloads =
        detail && detail.downloads > 0 ? formatCompactCount(detail.downloads) : item.downloads;
    const displayFollowers = detail && detail.followers > 0 ? formatCompactCount(detail.followers) : '';

    const rawLoaders = useMemo(() => {
        const list =
            detail && detail.loaders.length > 0
                ? detail.loaders
                : item.loaders.length > 0
                  ? item.loaders
                  : item.tags.filter(isModLoaderTag);
        return [...new Set(list.map((v) => v.trim().toLowerCase()).filter(Boolean))];
    }, [detail, item.loaders, item.tags]);

    const categoryTags = useMemo(() => {
        const raw =
            detail && (detail.categories.length > 0 || detail.additionalCategories.length > 0)
                ? [...detail.categories, ...detail.additionalCategories]
                : item.tags.filter((tag) => !isModLoaderTag(tag));
        return [...new Set(raw.map((v) => v.trim().toLowerCase()).filter((v) => v && !isModLoaderTag(v)))];
    }, [detail, item.tags]);

    const compatVersions = useMemo(() => {
        const source =
            detail && detail.gameVersions.length > 0 ? detail.gameVersions : item.gameVersions;
        return summarizeGameVersions(source);
    }, [detail, item.gameVersions]);

    const visibleCompatVersions = showAllCompatVersions
        ? compatVersions
        : compatVersions.slice(0, 10);

    const envPills = useMemo(
        () => formatEnvironmentPills(detail?.clientSide ?? '', detail?.serverSide ?? ''),
        [detail?.clientSide, detail?.serverSide],
    );

    const externalLinks = useMemo(() => {
        if (!detail) return [];
        const links: Array<{ label: string; url: string; kind: string }> = [];
        if (detail.issuesUrl) links.push({ label: '报告问题', url: detail.issuesUrl, kind: 'issues' });
        if (detail.sourceUrl) links.push({ label: '查看源代码', url: detail.sourceUrl, kind: 'source' });
        if (detail.wikiUrl) links.push({ label: '前往 Wiki', url: detail.wikiUrl, kind: 'wiki' });
        if (detail.discordUrl) {
            links.push({ label: '加入 Discord 服务器', url: detail.discordUrl, kind: 'discord' });
        }
        for (const donation of detail.donationUrls) {
            links.push({
                label: donation.platform ? `${donation.platform} 赞助` : '赞助作者',
                url: donation.url,
                kind: 'donate',
            });
        }
        if (detail.projectUrl) {
            links.push({ label: '在 Modrinth 查看', url: detail.projectUrl, kind: 'modrinth' });
        }
        return links;
    }, [detail]);

    const gallery = detail?.gallery ?? [];
    const hasSidebar =
        compatVersions.length > 0 ||
        rawLoaders.length > 0 ||
        envPills.length > 0 ||
        externalLinks.length > 0 ||
        categoryTags.length > 0 ||
        !!detail?.license ||
        !!detail?.updated;

    const projectShortId = item.id.replace(/^modrinth:/i, '');

    const handleCopyId = () => {
        if (!navigator.clipboard) return;
        void navigator.clipboard.writeText(projectShortId).then(() => {
            setCopiedId(true);
            window.setTimeout(() => setCopiedId(false), 1600);
        });
    };

    const handlePrimaryAction = () => {
        setQuickDownloadOpen(true);
    };

    const rowDownloadMode: 'instance' | 'local' =
        !localOnly && targetMode === 'instance' ? 'instance' : 'local';

    const handleRowDownload = (targetVersionId: string) => {
        onVersionChange(targetVersionId);
        if (!versions?.token) return;
        onQuickDownload(versions.token, targetVersionId, rowDownloadMode);
    };

    return (
        <section className="dl-detail dl-mr">
            <div className="dl-mr-topbar">
                <button type="button" className="vd-back" onClick={onBack}>
                    <SvgIcon src={chevronLeftIcon} />
                    {categoryLabel}
                </button>
            </div>

            {/* Modrinth 风格头部：大图标 + 标题/简介/统计 + 右侧下载/收藏/外链 */}
            <header className="dl-mr-header">
                <div className="dl-icon big dl-mr-icon" aria-hidden="true">
                    {displayIcon ? (
                        <img src={displayIcon} alt="" />
                    ) : (
                        <span>{displayTitle.slice(0, 1)}</span>
                    )}
                </div>

                <div className="dl-mr-head-main">
                    <div className="dl-mr-title-row">
                        <h2 className="dl-mr-title">{displayTitle}</h2>
                        {item.author ? <span className="dl-mr-author">by {item.author}</span> : null}
                    </div>
                    {displayDesc ? <p className="dl-mr-summary">{displayDesc}</p> : null}

                    <div className="dl-mr-meta-strip">
                        {displayDownloads ? (
                            <span className="dl-mr-stat">
                                <SvgIcon src={downloadIcon} className="dl-mr-stat-ico" />
                                <strong>{displayDownloads}</strong> 次下载
                            </span>
                        ) : null}
                        {displayFollowers ? (
                            <span className="dl-mr-stat">
                                <span className="dl-mr-heart" aria-hidden="true">
                                    ♥
                                </span>
                                <strong>{displayFollowers}</strong> 人关注
                            </span>
                        ) : null}
                        {categoryTags.slice(0, 3).map((tag) => {
                            const icon = getTagIcon(tag);
                            return (
                                <span key={tag} className="dl-tag dl-mr-head-tag">
                                    {icon ? (
                                        <span
                                            className="dl-tag-icon"
                                            style={icon.color ? { color: icon.color } : undefined}
                                        >
                                            <SvgIcon src={icon.src} />
                                        </span>
                                    ) : null}
                                    {formatTagLabel(tag)}
                                </span>
                            );
                        })}
                    </div>
                </div>

                <div className="dl-mr-head-actions">
                    <button
                        type="button"
                        className="btn primary dl-mr-dl-btn"
                        onClick={handlePrimaryAction}
                    >
                        <SvgIcon src={downloadIcon} className="dl-mr-btn-ico" />
                        下载
                    </button>
                    <button
                        type="button"
                        className={`dl-mr-ico-btn${bookmarked ? ' is-active' : ''}`}
                        aria-label={bookmarked ? '取消收藏' : '收藏'}
                        data-tip={bookmarked ? '取消收藏' : '收藏'}
                        onClick={onToggleBookmark}
                    >
                        <SvgIcon src={navBookmarks} />
                    </button>
                    {detail?.projectUrl ? (
                        <button
                            type="button"
                            className="dl-mr-ico-btn"
                            aria-label="在 Modrinth 打开"
                            data-tip="在 Modrinth 中查看"
                            onClick={() => void openExternalUrl(detail.projectUrl)}
                        >
                            <SvgIcon src={jumpIcon} />
                        </button>
                    ) : null}
                </div>
            </header>

            {/* Modrinth 风格胶囊导航栏 */}
            <nav className="dl-mr-tabs" role="tablist" aria-label="项目详情分区">
                <button
                    type="button"
                    role="tab"
                    aria-selected={activeTab === 'description'}
                    className={`dl-mr-tab${activeTab === 'description' ? ' is-active' : ''}`}
                    onClick={() => setActiveTab('description')}
                >
                    描述
                </button>
                {gallery.length > 0 ? (
                    <button
                        type="button"
                        role="tab"
                        aria-selected={activeTab === 'gallery'}
                        className={`dl-mr-tab${activeTab === 'gallery' ? ' is-active' : ''}`}
                        onClick={() => setActiveTab('gallery')}
                    >
                        图库
                        <span className="dl-mr-tab-count">{gallery.length}</span>
                    </button>
                ) : null}
                <button
                    type="button"
                    role="tab"
                    aria-selected={activeTab === 'versions'}
                    className={`dl-mr-tab${activeTab === 'versions' ? ' is-active' : ''}`}
                    onClick={() => setActiveTab('versions')}
                >
                    版本
                    {versions && versions.items.length > 0 ? (
                        <span className="dl-mr-tab-count">{versions.items.length}</span>
                    ) : null}
                </button>
            </nav>

            {/* Modrinth 双栏主体：左栏内容 + 右栏信息卡片（窄窗口自动折成单栏） */}
            <div className={`dl-mr-body${hasSidebar ? '' : ' is-single'}`}>
                <div className="dl-mr-main">
                    {activeTab === 'description' ? (
                        <div className="dl-mr-card dl-mr-desc-card">
                            {detailLoading ? (
                                <div className="dl-mr-skeleton" aria-label="正在加载项目描述">
                                    <div className="dl-mr-skel-line w-60" />
                                    <div className="dl-mr-skel-line w-95" />
                                    <div className="dl-mr-skel-line w-85" />
                                    <div className="dl-mr-skel-block" />
                                    <div className="dl-mr-skel-line w-90" />
                                    <div className="dl-mr-skel-line w-70" />
                                </div>
                            ) : detailError ? (
                                <div className="dl-mr-empty">
                                    <p className="muted">{detailError}</p>
                                    <button
                                        type="button"
                                        className="btn ghost"
                                        onClick={onReloadDetail}
                                    >
                                        重试加载描述
                                    </button>
                                </div>
                            ) : detail && detail.body.trim().length > 0 ? (
                                <MarkdownView
                                    markdown={detail.body}
                                    onImageClick={handleMarkdownImageClick}
                                />
                            ) : (
                                <div className="dl-mr-empty">
                                    <p className="dl-detail-desc">
                                        {displayDesc || '该项目暂未提供详细描述。'}
                                    </p>
                                </div>
                            )}
                        </div>
                    ) : null}

                    {activeTab === 'gallery' ? (
                        <div className="dl-mr-card dl-mr-gallery-card">
                            <div className="dl-mr-gallery-grid">
                                {gallery.map((photo, index) => (
                                    <button
                                        key={photo.url}
                                        type="button"
                                        className="dl-mr-gallery-item"
                                        onClick={() =>
                                            setLightbox({
                                                items: gallery.map((g) => ({
                                                    src: g.rawUrl || g.url,
                                                    title: g.title ?? undefined,
                                                    description: g.description ?? undefined,
                                                })),
                                                index,
                                            })
                                        }
                                    >
                                        <div className="dl-mr-gallery-thumb">
                                            <img
                                                src={photo.url}
                                                alt={photo.title ?? `${displayTitle} 预览 ${index + 1}`}
                                                loading="lazy"
                                            />
                                        </div>
                                        {photo.title || photo.description ? (
                                            <div className="dl-mr-gallery-caption">
                                                {photo.title ? (
                                                    <div className="dl-mr-gallery-title">
                                                        {photo.title}
                                                    </div>
                                                ) : null}
                                                {photo.description ? (
                                                    <div className="dl-mr-gallery-desc">
                                                        {photo.description}
                                                    </div>
                                                ) : null}
                                            </div>
                                        ) : null}
                                    </button>
                                ))}
                            </div>
                        </div>
                    ) : null}

                    {activeTab === 'versions' ? (
                        <div className="dl-mr-card dl-mr-versions-card">
                            <div className="dl-detail-status-row">
                                <p className="muted">{versionsHint}</p>
                                {!versionsLoading ? (
                                    <button
                                        type="button"
                                        className="btn link"
                                        onClick={onLoadVersions}
                                    >
                                        刷新版本
                                    </button>
                                ) : null}
                            </div>

                            {versions && versions.items.length > 0 ? (
                                scopedInstance ? (
                                    <div
                                        className={`version-list tall${versionsExiting ? ' is-exiting' : ''}`}
                                    >
                                        {versions.items.map((version, index) => {
                                            const badge = versionTypeBadge(version.versionType);
                                            const waveStyle = {
                                                '--wave-index': Math.min(index, 12),
                                            } as CSSProperties;
                                            return (
                                                <div
                                                    key={version.id}
                                                    style={waveStyle}
                                                    className={`dl-ver-row dl-wave-item${version.id === versionId ? ' is-selected' : ''}`}
                                                >
                                                    <button
                                                        type="button"
                                                        className="dl-ver-row-select"
                                                        onClick={() => onVersionChange(version.id)}
                                                    >
                                                        <span className="dl-ver-row-main">
                                                            <span className="dl-ver-row-name">
                                                                {version.name}
                                                            </span>
                                                            <span className="dl-ver-row-file">
                                                                {version.files.join(', ')}
                                                            </span>
                                                        </span>
                                                        {badge ? (
                                                            <span className="badge amber">
                                                                {badge}
                                                            </span>
                                                        ) : null}
                                                    </button>
                                                    <button
                                                        type="button"
                                                        className="dl-ver-row-dl"
                                                        data-tip={
                                                            rowDownloadMode === 'instance'
                                                                ? '安装到所选实例'
                                                                : '下载此版本'
                                                        }
                                                        aria-label={`下载 ${version.name}`}
                                                        onClick={() =>
                                                            handleRowDownload(version.id)
                                                        }
                                                    >
                                                        <SvgIcon src={downloadIcon} />
                                                        <span>下载</span>
                                                    </button>
                                                </div>
                                            );
                                        })}
                                    </div>
                                ) : (
                                    <div className="dl-ver-explorer">
                                        {majors.length > 0 ? (
                                            <div
                                                className="dl-ver-filter-bar"
                                                role="tablist"
                                                aria-label="按游戏版本筛选"
                                            >
                                                <button
                                                    type="button"
                                                    role="tab"
                                                    aria-selected={selectedMajor === 'all'}
                                                    className={`dl-ver-pill${selectedMajor === 'all' ? ' is-active' : ''}`}
                                                    onClick={() => setSelectedMajor('all')}
                                                >
                                                    全部
                                                </button>
                                                {majors.map((major) => (
                                                    <button
                                                        key={major}
                                                        type="button"
                                                        role="tab"
                                                        aria-selected={selectedMajor === major}
                                                        className={`dl-ver-pill${selectedMajor === major ? ' is-active' : ''}`}
                                                        onClick={() => setSelectedMajor(major)}
                                                    >
                                                        {major}
                                                    </button>
                                                ))}
                                            </div>
                                        ) : null}

                                        <div
                                            key={selectedMajor}
                                            className={`dl-ver-groups${versionsExiting ? ' is-exiting' : ''}`}
                                        >
                                            {visibleGroups.map((group, groupIndex) => {
                                                const isOpen = !!openGroups[group.key];
                                                const groupWaveStyle = {
                                                    '--wave-index': Math.min(groupIndex, 10),
                                                } as CSSProperties;
                                                const loaderIcon = getLoaderIcon(group.loaderKey);
                                                return (
                                                    <div
                                                        key={group.key}
                                                        style={groupWaveStyle}
                                                        className={`dl-ver-group dl-wave-item${isOpen ? ' is-open' : ''}`}
                                                    >
                                                        <button
                                                            type="button"
                                                            className="dl-ver-group-head"
                                                            aria-expanded={isOpen}
                                                            onClick={() => toggleGroup(group.key)}
                                                        >
                                                            {loaderIcon ? (
                                                                <span
                                                                    className="dl-ver-group-icon"
                                                                    style={
                                                                        loaderIcon.color
                                                                            ? { color: loaderIcon.color }
                                                                            : undefined
                                                                    }
                                                                >
                                                                    <SvgIcon src={loaderIcon.src} />
                                                                </span>
                                                            ) : null}
                                                            <span className="dl-ver-group-title">
                                                                {group.title}
                                                            </span>
                                                            <span className="dl-ver-group-count">
                                                                {group.items.length}
                                                            </span>
                                                            <SvgIcon
                                                                src={chevronDownIcon}
                                                                className="dl-ver-group-caret"
                                                            />
                                                        </button>
                                                        <div
                                                            className={`dl-ver-collapse${isOpen ? ' is-open' : ''}`}
                                                        >
                                                            <div className="dl-ver-collapse-inner">
                                                                <div className="dl-ver-group-body">
                                                                    {group.items.map((version) => {
                                                                        const badge = versionTypeBadge(
                                                                            version.versionType,
                                                                        );
                                                                        return (
                                                                            <div
                                                                                key={version.id}
                                                                                className={`dl-ver-row${version.id === versionId ? ' is-selected' : ''}`}
                                                                            >
                                                                                <button
                                                                                    type="button"
                                                                                    tabIndex={isOpen ? 0 : -1}
                                                                                    className="dl-ver-row-select"
                                                                                    onClick={() =>
                                                                                        onVersionChange(
                                                                                            version.id,
                                                                                        )
                                                                                    }
                                                                                >
                                                                                    <span className="dl-ver-row-main">
                                                                                        <span className="dl-ver-row-name">
                                                                                            {version.name}
                                                                                        </span>
                                                                                        <span className="dl-ver-row-file">
                                                                                            {version.files.join(
                                                                                                ', ',
                                                                                            )}
                                                                                        </span>
                                                                                    </span>
                                                                                    {badge ? (
                                                                                        <span className="badge amber">
                                                                                            {badge}
                                                                                        </span>
                                                                                    ) : null}
                                                                                </button>
                                                                                <button
                                                                                    type="button"
                                                                                    tabIndex={isOpen ? 0 : -1}
                                                                                    className="dl-ver-row-dl"
                                                                                    data-tip={
                                                                                        rowDownloadMode === 'instance'
                                                                                            ? '安装到所选实例'
                                                                                            : '下载此版本'
                                                                                    }
                                                                                    aria-label={`下载 ${version.name}`}
                                                                                    onClick={() =>
                                                                                        handleRowDownload(
                                                                                            version.id,
                                                                                        )
                                                                                    }
                                                                                >
                                                                                    <SvgIcon src={downloadIcon} />
                                                                                    <span>下载</span>
                                                                                </button>
                                                                            </div>
                                                                        );
                                                                    })}
                                                                </div>
                                                            </div>
                                                        </div>
                                                    </div>
                                                );
                                            })}
                                        </div>
                                    </div>
                                )
                            ) : null}

                            <div className="dl-detail-actions">
                                <AppSelect
                                    style={{ width: 170 }}
                                    value={localOnly ? 'local' : targetMode}
                                    onChange={(event) => onTargetModeChange(event.target.value)}
                                >
                                    {localOnly ? (
                                        <option value="local">下载到目录</option>
                                    ) : (
                                        <>
                                            <option value="instance">安装到所选实例</option>
                                            <option value="local">下载到目录</option>
                                        </>
                                    )}
                                </AppSelect>
                                <button
                                    type="button"
                                    className="btn primary"
                                    disabled={
                                        !versions ||
                                        versions.items.length === 0 ||
                                        versionId.length === 0
                                    }
                                    onClick={onDownload}
                                >
                                    开始下载
                                </button>
                            </div>
                        </div>
                    ) : null}
                </div>

                {/* 右侧 Modrinth 风格信息卡片栈 */}
                {hasSidebar ? (
                    <aside className="dl-mr-sidebar" aria-label="项目信息">
                        {compatVersions.length > 0 || rawLoaders.length > 0 || envPills.length > 0 ? (
                            <section className="dl-mr-side-card">
                                <h3 className="dl-mr-side-title">兼容性</h3>

                                {compatVersions.length > 0 ? (
                                    <div className="dl-mr-side-block">
                                        <div className="dl-mr-side-label">Minecraft: Java版</div>
                                        <div className="dl-mr-pills">
                                            {visibleCompatVersions.map((ver) => (
                                                <span key={ver} className="dl-mr-pill">
                                                    {ver}
                                                </span>
                                            ))}
                                            {compatVersions.length > 10 ? (
                                                <button
                                                    type="button"
                                                    className="dl-mr-pill dl-mr-pill-more"
                                                    onClick={() =>
                                                        setShowAllCompatVersions((prev) => !prev)
                                                    }
                                                >
                                                    {showAllCompatVersions
                                                        ? '收起'
                                                        : `+${compatVersions.length - 10}`}
                                                </button>
                                            ) : null}
                                        </div>
                                    </div>
                                ) : null}

                                {rawLoaders.length > 0 ? (
                                    <div className="dl-mr-side-block">
                                        <div className="dl-mr-side-label">平台</div>
                                        <div className="dl-mr-pills">
                                            {rawLoaders.map((loader) => {
                                                const icon = getLoaderIcon(loader);
                                                return (
                                                    <span key={loader} className="dl-mr-pill">
                                                        {icon ? (
                                                            <span
                                                                className="dl-tag-icon"
                                                                style={
                                                                    icon.color
                                                                        ? { color: icon.color }
                                                                        : undefined
                                                                }
                                                            >
                                                                <SvgIcon src={icon.src} />
                                                            </span>
                                                        ) : null}
                                                        {formatLoaderLabel(loader)}
                                                    </span>
                                                );
                                            })}
                                        </div>
                                    </div>
                                ) : null}

                                {envPills.length > 0 ? (
                                    <div className="dl-mr-side-block">
                                        <div className="dl-mr-side-label">支持的运行环境</div>
                                        <div className="dl-mr-pills">
                                            {envPills.map((env) => (
                                                <span key={env} className="dl-mr-pill">
                                                    {env}
                                                </span>
                                            ))}
                                        </div>
                                    </div>
                                ) : null}
                            </section>
                        ) : null}

                        {externalLinks.length > 0 ? (
                            <section className="dl-mr-side-card">
                                <h3 className="dl-mr-side-title">相关链接</h3>
                                <div className="dl-mr-links">
                                    {externalLinks.map((link) => (
                                        <button
                                            key={`${link.kind}-${link.url}`}
                                            type="button"
                                            className="dl-mr-ext-link"
                                            data-tip={link.url}
                                            onClick={() => void openExternalUrl(link.url)}
                                        >
                                            <span className="dl-mr-ext-text">{link.label}</span>
                                            <SvgIcon src={jumpIcon} className="dl-mr-ext-ico" />
                                        </button>
                                    ))}
                                </div>
                            </section>
                        ) : null}

                        {categoryTags.length > 0 ? (
                            <section className="dl-mr-side-card">
                                <h3 className="dl-mr-side-title">标签</h3>
                                <div className="dl-mr-pills">
                                    {categoryTags.map((tag) => {
                                        const icon = getTagIcon(tag);
                                        return (
                                            <span key={tag} className="dl-mr-pill">
                                                {icon ? (
                                                    <span
                                                        className="dl-tag-icon"
                                                        style={
                                                            icon.color
                                                                ? { color: icon.color }
                                                                : undefined
                                                        }
                                                    >
                                                        <SvgIcon src={icon.src} />
                                                    </span>
                                                ) : null}
                                                {formatTagLabel(tag)}
                                            </span>
                                        );
                                    })}
                                </div>
                            </section>
                        ) : null}

                        <section className="dl-mr-side-card">
                            <h3 className="dl-mr-side-title">详细信息</h3>
                            <dl className="dl-mr-info-list">
                                {detail?.license ? (
                                    <div className="dl-mr-info-row">
                                        <dt>许可证</dt>
                                        <dd>
                                            {detail.license.url ? (
                                                <button
                                                    type="button"
                                                    className="dl-mr-inline-link"
                                                    onClick={() =>
                                                        void openExternalUrl(detail.license!.url!)
                                                    }
                                                >
                                                    {detail.license.id || detail.license.name}
                                                </button>
                                            ) : (
                                                detail.license.id || detail.license.name
                                            )}
                                        </dd>
                                    </div>
                                ) : null}
                                {detail?.published ? (
                                    <div className="dl-mr-info-row">
                                        <dt>发布于</dt>
                                        <dd>{formatIsoDate(detail.published)}</dd>
                                    </div>
                                ) : null}
                                {detail?.updated ? (
                                    <div className="dl-mr-info-row">
                                        <dt>更新于</dt>
                                        <dd>{formatIsoDate(detail.updated)}</dd>
                                    </div>
                                ) : null}
                                <div className="dl-mr-info-row">
                                    <dt>项目 ID</dt>
                                    <dd>
                                        <button
                                            type="button"
                                            className="dl-mr-id-btn"
                                            data-tip={copiedId ? '已复制' : '点击复制项目 ID'}
                                            onClick={handleCopyId}
                                        >
                                            {copiedId ? '已复制' : projectShortId}
                                        </button>
                                    </dd>
                                </div>
                            </dl>
                        </section>
                    </aside>
                ) : null}
            </div>

            {/* 图片灯箱预览 */}
            {lightbox
                ? createPortal(
                      <div
                          className="dl-mr-lightbox"
                          role="dialog"
                          aria-modal="true"
                          aria-label="图片预览"
                          onClick={() => setLightbox(null)}
                      >
                          <div
                              className="dl-mr-lightbox-inner"
                              onClick={(event) => event.stopPropagation()}
                          >
                              <button
                                  type="button"
                                  className="dl-mr-lightbox-close"
                                  aria-label="关闭预览"
                                  onClick={() => setLightbox(null)}
                              >
                                  <SvgIcon src={closeIcon} />
                              </button>
                              {lightbox.items.length > 1 ? (
                                  <>
                                      <button
                                          type="button"
                                          className="dl-mr-lightbox-nav is-prev"
                                          aria-label="上一张"
                                          onClick={() =>
                                              setLightbox((prev) =>
                                                  prev
                                                      ? {
                                                            ...prev,
                                                            index:
                                                                (prev.index -
                                                                    1 +
                                                                    prev.items.length) %
                                                                prev.items.length,
                                                        }
                                                      : null,
                                              )
                                          }
                                      >
                                          <SvgIcon src={chevronLeftIcon} />
                                      </button>
                                      <button
                                          type="button"
                                          className="dl-mr-lightbox-nav is-next"
                                          aria-label="下一张"
                                          onClick={() =>
                                              setLightbox((prev) =>
                                                  prev
                                                      ? {
                                                            ...prev,
                                                            index:
                                                                (prev.index + 1) %
                                                                prev.items.length,
                                                        }
                                                      : null,
                                              )
                                          }
                                      >
                                          <SvgIcon src={chevronRightIcon} />
                                      </button>
                                  </>
                              ) : null}
                              <img
                                  src={lightbox.items[lightbox.index].src}
                                  alt={lightbox.items[lightbox.index].title ?? ''}
                                  className="dl-mr-lightbox-img"
                              />
                              {lightbox.items[lightbox.index].title ||
                              lightbox.items[lightbox.index].description ? (
                                  <div className="dl-mr-lightbox-cap">
                                      {lightbox.items[lightbox.index].title ? (
                                          <strong>{lightbox.items[lightbox.index].title}</strong>
                                      ) : null}
                                      {lightbox.items[lightbox.index].description ? (
                                          <span>{lightbox.items[lightbox.index].description}</span>
                                      ) : null}
                                  </div>
                              ) : null}
                          </div>
                      </div>,
                      document.body,
                  )
                : null}

            <QuickDownloadDialog
                open={quickDownloadOpen}
                item={item}
                scopedInstance={scopedInstance}
                localOnly={localOnly}
                currentVersions={versions}
                onDownloadVersion={onQuickDownload}
                onOpenAllVersions={() => setActiveTab('versions')}
                onClose={() => setQuickDownloadOpen(false)}
            />
        </section>
    );
}
