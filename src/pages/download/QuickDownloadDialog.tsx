import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { listContentVersions } from '../../api/commands/content';
import SvgIcon from '../../components/SvgIcon';
import checkIcon from '../../assets/icons/ui/check.svg';
import chevronDownIcon from '../../assets/icons/ui/chevron-down.svg';
import closeIcon from '../../assets/icons/ui/close.svg';
import downloadIcon from '../../assets/icons/ui/download.svg';
import { pickPreferredVersion, usePreferReleaseDownload } from '../../shell/downloadPrefs';
import { usePresence } from '../../shell/usePresence';
import type {
    ContentItem,
    InstanceInfo,
    ResourceVersionInfo,
    ResourceVersionsInfo,
} from '../../types/launcher';
import { getLoaderIcon } from './modIcons';
import { getCachedVersions, makeVersionsCacheKey, setCachedVersions } from './searchCache';

interface QuickDownloadDialogProps {
    open: boolean;
    item: ContentItem;
    scopedInstance?: InstanceInfo;
    localOnly: boolean;
    /** 当前页面已加载的版本列表（未选实例时已经是全量） */
    currentVersions: ResourceVersionsInfo | null;
    onDownloadVersion: (token: string, versionId: string, mode: 'instance' | 'local') => void;
    onOpenAllVersions: () => void;
    onClose: () => void;
}

type ReleaseChannel = 'release' | 'beta' | 'alpha';

interface ChannelEntry {
    channel: ReleaseChannel;
    label: string;
    version: ResourceVersionInfo;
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
    fabric: 0,
    neoforge: 1,
    forge: 2,
    quilt: 3,
    iris: 4,
    optifine: 5,
};

function formatLoaderLabel(raw: string): string {
    const key = raw.trim().toLowerCase();
    return LOADER_DISPLAY[key] ?? (raw.length > 0 ? raw[0].toUpperCase() + raw.slice(1) : '通用');
}

function isPureReleaseVersion(gameVersion: string): boolean {
    return /^\d+\.\d+(?:\.\d+)?$/.test(gameVersion.trim());
}

function compareSemverDesc(a: string, b: string): number {
    const pa = a.split('.').map((n) => Number.parseInt(n, 10));
    const pb = b.split('.').map((n) => Number.parseInt(n, 10));
    const len = Math.max(pa.length, pb.length);
    for (let i = 0; i < len; i += 1) {
        const na = Number.isFinite(pa[i]) ? pa[i] : 0;
        const nb = Number.isFinite(pb[i]) ? pb[i] : 0;
        if (na !== nb) return nb - na;
    }
    return b.localeCompare(a, undefined, { numeric: true });
}

function normalizeChannel(versionType?: string): ReleaseChannel {
    const t = (versionType ?? 'release').toLowerCase();
    if (t === 'alpha') return 'alpha';
    if (t === 'beta') return 'beta';
    return 'release';
}

function channelBadgeLabel(channel: ReleaseChannel): string {
    if (channel === 'alpha') return 'Alpha 版';
    if (channel === 'beta') return 'Beta 版';
    return '正式版';
}

/** 提取指定游戏版本 + 加载器下，每个发布通道（正式 / Beta / Alpha）的最新文件。 */
function pickLatestPerChannel(
    items: ResourceVersionInfo[],
    gameVersion: string,
    loader: string,
): ChannelEntry[] {
    const matched = items.filter((v) => {
        const gvs = v.gameVersions ?? [];
        const lds = v.loaders ?? [];
        const gameOk = !gameVersion || gvs.length === 0 || gvs.includes(gameVersion);
        const loaderOk =
            !loader ||
            lds.length === 0 ||
            lds.some((entry) => entry.trim().toLowerCase() === loader.toLowerCase());
        return gameOk && loaderOk;
    });

    const latestByChannel = new Map<ReleaseChannel, ResourceVersionInfo>();
    for (const v of matched) {
        const ch = normalizeChannel(v.versionType);
        if (!latestByChannel.has(ch)) {
            latestByChannel.set(ch, v);
        }
    }

    const order: ReleaseChannel[] = ['release', 'beta', 'alpha'];
    const entries: ChannelEntry[] = [];
    for (const ch of order) {
        const version = latestByChannel.get(ch);
        if (version) {
            entries.push({ channel: ch, label: channelBadgeLabel(ch), version });
        }
    }
    return entries;
}

/**
 * Modrinth 风格快速下载弹窗：
 * - 若已选择实例且兼容，顶部提供一键「安装到实例」主按钮；
 * - 下方「手动下载」区支持按「游戏版本（与下载-模组页过滤器同款搜索/列表/列出所有版本勾选）」+「加载器」
 *   快速定位任意游戏版本的最新正式版及 Beta / Alpha 测试版文件并下载。
 */
export default function QuickDownloadDialog({
    open,
    item,
    scopedInstance,
    localOnly,
    currentVersions,
    onDownloadVersion,
    onOpenAllVersions,
    onClose,
}: QuickDownloadDialogProps) {
    const presence = usePresence(open, 180);
    const [allVersions, setAllVersions] = useState<ResourceVersionsInfo | null>(null);
    const [loadingAll, setLoadingAll] = useState(false);
    const [loadError, setLoadError] = useState('');

    const [selectedGame, setSelectedGame] = useState('');
    const [selectedLoader, setSelectedLoader] = useState('');
    const [gameMenuOpen, setGameMenuOpen] = useState(false);
    const [loaderMenuOpen, setLoaderMenuOpen] = useState(false);
    const [gameSearch, setGameSearch] = useState('');
    const [showAllGames, setShowAllGames] = useState(false);

    const gameDropRef = useRef<HTMLDivElement>(null);
    const loaderDropRef = useRef<HTMLDivElement>(null);
    const gamePopPresence = usePresence(gameMenuOpen, 150);
    const loaderPopPresence = usePresence(loaderMenuOpen, 150);
    const preferRelease = usePreferReleaseDownload();

    // 打开弹窗时确保拿到全量版本列表（未选实例时直接复用 currentVersions，选了实例时单独拉全量并缓存）
    useEffect(() => {
        if (!open) return;
        let cancelled = false;
        setLoadError('');

        if (!scopedInstance && currentVersions && currentVersions.items.length > 0) {
            setAllVersions(currentVersions);
            setLoadingAll(false);
            return;
        }

        const cacheKey = makeVersionsCacheKey(item.id, '', '');
        const cached = getCachedVersions(cacheKey);
        if (cached) {
            setAllVersions(cached);
            setLoadingAll(false);
            return;
        }

        setLoadingAll(true);
        void listContentVersions(item.id, {
            requestId: `quick-${item.id}-${Date.now()}`,
            game: '',
            loader: '',
        })
            .then((result) => {
                if (cancelled) return;
                setCachedVersions(cacheKey, result);
                setAllVersions(result);
            })
            .catch((error) => {
                if (cancelled) return;
                setLoadError(error instanceof Error ? error.message : '读取版本列表失败。');
            })
            .finally(() => {
                if (!cancelled) setLoadingAll(false);
            });

        return () => {
            cancelled = true;
        };
    }, [open, item.id, scopedInstance, currentVersions]);

    // 关闭弹窗时重置下拉状态
    useEffect(() => {
        if (!open) {
            setGameMenuOpen(false);
            setLoaderMenuOpen(false);
            setGameSearch('');
        }
    }, [open]);

    // Esc 关闭：优先关闭已展开的下拉浮层，否则关闭整个弹窗
    useEffect(() => {
        if (!open) return;
        const onKeyDown = (event: KeyboardEvent) => {
            if (event.key !== 'Escape') return;
            if (gameMenuOpen || loaderMenuOpen) {
                event.stopPropagation();
                setGameMenuOpen(false);
                setLoaderMenuOpen(false);
                return;
            }
            onClose();
        };
        window.addEventListener('keydown', onKeyDown);
        return () => window.removeEventListener('keydown', onKeyDown);
    }, [open, gameMenuOpen, loaderMenuOpen, onClose]);

    // 点击下拉浮层外部收起
    useEffect(() => {
        if (!gameMenuOpen && !loaderMenuOpen) return;
        const onMouseDown = (event: MouseEvent) => {
            const target = event.target as Node;
            if (gameMenuOpen && gameDropRef.current && !gameDropRef.current.contains(target)) {
                setGameMenuOpen(false);
            }
            if (loaderMenuOpen && loaderDropRef.current && !loaderDropRef.current.contains(target)) {
                setLoaderMenuOpen(false);
            }
        };
        window.addEventListener('mousedown', onMouseDown);
        return () => window.removeEventListener('mousedown', onMouseDown);
    }, [gameMenuOpen, loaderMenuOpen]);

    const versionItems = allVersions?.items ?? [];

    /** 该项目所有出现过的游戏版本（保持：先正式版降序，快照/预览按首次出现顺序穿插或紧跟）。 */
    const allGameOptions = useMemo(() => {
        const seen = new Set<string>();
        const ordered: Array<{ id: string; isRelease: boolean }> = [];
        for (const v of versionItems) {
            for (const raw of v.gameVersions ?? []) {
                const gv = raw.trim();
                if (!gv || seen.has(gv)) continue;
                seen.add(gv);
                ordered.push({ id: gv, isRelease: isPureReleaseVersion(gv) });
            }
        }
        const releases = ordered.filter((g) => g.isRelease).sort((a, b) => compareSemverDesc(a.id, b.id));
        const others = ordered.filter((g) => !g.isRelease);
        return [...releases, ...others];
    }, [versionItems]);

    const hasReleaseGames = useMemo(() => allGameOptions.some((g) => g.isRelease), [allGameOptions]);

    /** 根据「列出所有版本」勾选与搜索关键字过滤后的游戏版本列表。 */
    const visibleGameOptions = useMemo(() => {
        const keyword = gameSearch.trim().toLowerCase();
        const base =
            showAllGames || !hasReleaseGames
                ? allGameOptions
                : allGameOptions.filter((g) => g.isRelease);
        if (!keyword) return base;
        return base.filter((g) => g.id.toLowerCase().includes(keyword));
    }, [allGameOptions, showAllGames, hasReleaseGames, gameSearch]);

    /** 当版本数据就绪时，初始化默认选中的游戏版本。 */
    useEffect(() => {
        if (!open || allGameOptions.length === 0) return;
        setSelectedGame((prev) => {
            if (prev && allGameOptions.some((g) => g.id === prev)) return prev;
            if (scopedInstance?.minecraft) {
                const match = allGameOptions.find((g) => g.id === scopedInstance.minecraft);
                if (match) {
                    if (!match.isRelease) setShowAllGames(true);
                    return match.id;
                }
            }
            const firstRelease = allGameOptions.find((g) => g.isRelease);
            if (firstRelease) return firstRelease.id;
            setShowAllGames(true);
            return allGameOptions[0].id;
        });
    }, [open, allGameOptions, scopedInstance?.minecraft]);

    /** 当前所选游戏版本支持的加载器列表。 */
    const availableLoaders = useMemo(() => {
        const set = new Set<string>();
        for (const v of versionItems) {
            const gvs = v.gameVersions ?? [];
            if (selectedGame && gvs.length > 0 && !gvs.includes(selectedGame)) continue;
            for (const raw of v.loaders ?? []) {
                const key = raw.trim().toLowerCase();
                if (!key || key === 'minecraft' || key === 'vanilla' || key === 'datapack') continue;
                set.add(key);
            }
        }
        return [...set].sort(
            (a, b) => (LOADER_RANK[a] ?? 99) - (LOADER_RANK[b] ?? 99) || a.localeCompare(b),
        );
    }, [versionItems, selectedGame]);

    /** 游戏版本变更后，确保当前加载器有效。 */
    useEffect(() => {
        if (availableLoaders.length === 0) {
            setSelectedLoader('');
            return;
        }
        setSelectedLoader((prev) => {
            if (prev && availableLoaders.includes(prev)) return prev;
            const instLoader =
                scopedInstance?.loader
                    ?.trim()
                    .split(/[\s_/]+/)[0]
                    ?.toLowerCase() ?? '';
            if (instLoader && availableLoaders.includes(instLoader)) return instLoader;
            return availableLoaders[0];
        });
    }, [availableLoaders, scopedInstance?.loader]);

    /** 所选游戏版本 + 加载器下，各通道（正式版 / Beta / Alpha）的最新文件。 */
    const compatibleEntries = useMemo(
        () => pickLatestPerChannel(versionItems, selectedGame, selectedLoader),
        [versionItems, selectedGame, selectedLoader],
    );

    /** 当前选中实例的一键安装推荐版本（遵循设置页「下载偏好」）。 */
    const instanceQuickTarget = useMemo(() => {
        if (!scopedInstance || localOnly || !currentVersions || currentVersions.items.length === 0) {
            return null;
        }
        const preferred = pickPreferredVersion(currentVersions.items, preferRelease);
        return preferred ? { token: currentVersions.token, version: preferred } : null;
    }, [scopedInstance, localOnly, currentVersions, preferRelease]);

    if (!presence.mounted) return null;

    const selectedLoaderIcon = selectedLoader ? getLoaderIcon(selectedLoader) : undefined;

    return createPortal(
        <div
            className={`dl-qd-backdrop${presence.closing ? ' is-closing' : ''}`}
            role="presentation"
            onClick={onClose}
        >
            <div
                className={`dl-qd-dialog${presence.closing ? ' is-closing' : ''}`}
                role="dialog"
                aria-modal="true"
                aria-label={`下载 ${item.name}`}
                onClick={(event) => event.stopPropagation()}
            >
                <div className="dl-qd-head">
                    <div className="dl-qd-head-id">
                        <div className="dl-icon dl-qd-icon" aria-hidden="true">
                            {item.icon ? (
                                <img src={item.icon} alt="" />
                            ) : (
                                item.name.slice(0, 1).toUpperCase()
                            )}
                        </div>
                        <h3 className="dl-qd-title">下载 {item.name}</h3>
                    </div>
                    <button
                        type="button"
                        className="dl-qd-close"
                        aria-label="关闭"
                        onClick={onClose}
                    >
                        <SvgIcon src={closeIcon} />
                    </button>
                </div>

                <div className="dl-qd-body">
                    {scopedInstance && !localOnly && instanceQuickTarget ? (
                        <>
                            <div className="dl-qd-quick-install">
                                <button
                                    type="button"
                                    className="btn primary dl-qd-install-btn"
                                    onClick={() => {
                                        onDownloadVersion(
                                            instanceQuickTarget.token,
                                            instanceQuickTarget.version.id,
                                            'instance',
                                        );
                                        onClose();
                                    }}
                                >
                                    <SvgIcon src={downloadIcon} className="dl-mr-btn-ico" />
                                    安装到实例「{scopedInstance.name}」
                                </button>
                                <span className="dl-qd-install-meta">
                                    {scopedInstance.minecraft} · {scopedInstance.loader || '原版'} ·{' '}
                                    {instanceQuickTarget.version.name}
                                </span>
                            </div>
                            <div className="dl-qd-divider">
                                <span>手动下载</span>
                            </div>
                        </>
                    ) : null}

                    {loadingAll ? (
                        <div className="dl-qd-loading">正在加载全部版本信息…</div>
                    ) : loadError ? (
                        <div className="dl-qd-loading">{loadError}</div>
                    ) : versionItems.length === 0 ? (
                        <div className="dl-qd-loading">暂无可下载的文件。</div>
                    ) : (
                        <>
                            <div
                                className={`dl-qd-pickers${availableLoaders.length === 0 ? ' is-single' : ''}`}
                            >
                                {/* 游戏版本选择器（展开后与下载-模组页过滤器的版本选择一致） */}
                                <div className="dl-qd-drop" ref={gameDropRef}>
                                    <button
                                        type="button"
                                        className={`dl-qd-trigger${gameMenuOpen ? ' is-open' : ''}`}
                                        aria-haspopup="listbox"
                                        aria-expanded={gameMenuOpen}
                                        onClick={() => {
                                            setLoaderMenuOpen(false);
                                            setGameMenuOpen((cur) => !cur);
                                        }}
                                    >
                                        <span className="dl-qd-trigger-text">
                                            {selectedGame || '选择游戏版本'}
                                        </span>
                                        <SvgIcon
                                            src={chevronDownIcon}
                                            className={`dl-qd-caret${gameMenuOpen ? ' is-open' : ''}`}
                                        />
                                    </button>

                                    {gamePopPresence.mounted ? (
                                        <div
                                            className={`dl-qd-pop dl-qd-gv-pop${gamePopPresence.closing ? ' is-closing' : ''}`}
                                            role="listbox"
                                            aria-label="选择游戏版本"
                                        >
                                            <div className="dl-gv-body">
                                                <div className="dl-gv-search-wrap">
                                                    <svg
                                                        className="dl-gv-search-icon"
                                                        viewBox="0 0 20 20"
                                                        fill="none"
                                                        stroke="currentColor"
                                                        strokeWidth="1.8"
                                                        strokeLinecap="round"
                                                        strokeLinejoin="round"
                                                        aria-hidden="true"
                                                    >
                                                        <circle cx="9" cy="9" r="5.5" />
                                                        <path d="M13.5 13.5L17 17" />
                                                    </svg>
                                                    <input
                                                        type="text"
                                                        className="dl-gv-search"
                                                        placeholder="搜索..."
                                                        value={gameSearch}
                                                        onChange={(event) => setGameSearch(event.target.value)}
                                                    />
                                                </div>

                                                <div className="dl-gv-list-wrap">
                                                    <div className="dl-gv-list">
                                                        {visibleGameOptions.length === 0 ? (
                                                            <span className="dl-gv-empty">无匹配版本</span>
                                                        ) : (
                                                            visibleGameOptions.map((g) => {
                                                                const active = g.id === selectedGame;
                                                                return (
                                                                    <button
                                                                        key={g.id}
                                                                        type="button"
                                                                        role="option"
                                                                        aria-selected={active}
                                                                        className={`dl-gv-item${active ? ' is-selected' : ''}`}
                                                                        onClick={() => {
                                                                            setSelectedGame(g.id);
                                                                            setGameMenuOpen(false);
                                                                        }}
                                                                    >
                                                                        <span className="dl-gv-item-label">
                                                                            {g.id}
                                                                        </span>
                                                                        {active ? (
                                                                            <span
                                                                                className="dl-filter-row-check"
                                                                                aria-hidden="true"
                                                                            >
                                                                                <SvgIcon src={checkIcon} />
                                                                            </span>
                                                                        ) : null}
                                                                    </button>
                                                                );
                                                            })
                                                        )}
                                                    </div>
                                                </div>

                                                {hasReleaseGames ? (
                                                    <label className="dl-gv-all">
                                                        <input
                                                            type="checkbox"
                                                            className="dl-gv-checkbox"
                                                            checked={showAllGames}
                                                            onChange={(event) =>
                                                                setShowAllGames(event.target.checked)
                                                            }
                                                        />
                                                        <span>列出所有版本</span>
                                                    </label>
                                                ) : null}
                                            </div>
                                        </div>
                                    ) : null}
                                </div>

                                {/* 加载器选择器 */}
                                {availableLoaders.length > 0 ? (
                                    <div className="dl-qd-drop" ref={loaderDropRef}>
                                        <button
                                            type="button"
                                            className={`dl-qd-trigger${loaderMenuOpen ? ' is-open' : ''}`}
                                            aria-haspopup="listbox"
                                            aria-expanded={loaderMenuOpen}
                                            onClick={() => {
                                                setGameMenuOpen(false);
                                                setLoaderMenuOpen((cur) => !cur);
                                            }}
                                        >
                                            <span className="dl-qd-trigger-loader">
                                                {selectedLoaderIcon ? (
                                                    <span
                                                        className="dl-tag-icon"
                                                        style={
                                                            selectedLoaderIcon.color
                                                                ? { color: selectedLoaderIcon.color }
                                                                : undefined
                                                        }
                                                    >
                                                        <SvgIcon src={selectedLoaderIcon.src} />
                                                    </span>
                                                ) : null}
                                                <span className="dl-qd-trigger-text">
                                                    {selectedLoader ? formatLoaderLabel(selectedLoader) : '选择加载器'}
                                                </span>
                                            </span>
                                            <SvgIcon
                                                src={chevronDownIcon}
                                                className={`dl-qd-caret${loaderMenuOpen ? ' is-open' : ''}`}
                                            />
                                        </button>

                                        {loaderPopPresence.mounted ? (
                                            <div
                                                className={`dl-qd-pop dl-qd-loader-pop${loaderPopPresence.closing ? ' is-closing' : ''}`}
                                                role="listbox"
                                                aria-label="选择加载器"
                                            >
                                                {availableLoaders.map((loader) => {
                                                    const active = loader === selectedLoader;
                                                    const icon = getLoaderIcon(loader);
                                                    return (
                                                        <button
                                                            key={loader}
                                                            type="button"
                                                            role="option"
                                                            aria-selected={active}
                                                            className={`dl-gv-item${active ? ' is-selected' : ''}`}
                                                            onClick={() => {
                                                                setSelectedLoader(loader);
                                                                setLoaderMenuOpen(false);
                                                            }}
                                                        >
                                                            <span className="dl-qd-loader-opt">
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
                                                                <span>{formatLoaderLabel(loader)}</span>
                                                            </span>
                                                            {active ? (
                                                                <span
                                                                    className="dl-filter-row-check"
                                                                    aria-hidden="true"
                                                                >
                                                                    <SvgIcon src={checkIcon} />
                                                                </span>
                                                            ) : null}
                                                        </button>
                                                    );
                                                })}
                                            </div>
                                        ) : null}
                                    </div>
                                ) : null}
                            </div>

                            <div className="dl-qd-section-title">兼容版本</div>

                            {compatibleEntries.length === 0 ? (
                                <div className="dl-qd-empty">该游戏版本与加载器下暂无可下载文件。</div>
                            ) : (
                                <div className="dl-qd-list">
                                    {compatibleEntries.map((entry, idx) => {
                                        const primary = idx === 0;
                                        return (
                                            <div key={entry.version.id} className="dl-qd-row">
                                                <div className="dl-qd-row-main">
                                                    <div className="dl-qd-row-head">
                                                        <span className="dl-qd-row-name">
                                                            {entry.version.name}
                                                        </span>
                                                        <span
                                                            className={`dl-qd-badge is-${entry.channel}`}
                                                        >
                                                            {entry.label}
                                                        </span>
                                                    </div>
                                                    <div className="dl-qd-row-sub">
                                                        {entry.version.files.join(', ')}
                                                    </div>
                                                </div>

                                                {primary ? (
                                                    <button
                                                        type="button"
                                                        className="btn primary dl-qd-row-dl-primary"
                                                        onClick={() => {
                                                            if (!allVersions) return;
                                                            onDownloadVersion(
                                                                allVersions.token,
                                                                entry.version.id,
                                                                'local',
                                                            );
                                                            onClose();
                                                        }}
                                                    >
                                                        <SvgIcon src={downloadIcon} className="dl-mr-btn-ico" />
                                                        下载
                                                    </button>
                                                ) : (
                                                    <button
                                                        type="button"
                                                        className="dl-qd-row-dl-icon"
                                                        aria-label={`下载 ${entry.version.name}`}
                                                        data-tip={`下载 ${entry.label}`}
                                                        onClick={() => {
                                                            if (!allVersions) return;
                                                            onDownloadVersion(
                                                                allVersions.token,
                                                                entry.version.id,
                                                                'local',
                                                            );
                                                            onClose();
                                                        }}
                                                    >
                                                        <SvgIcon src={downloadIcon} />
                                                    </button>
                                                )}
                                            </div>
                                        );
                                    })}
                                </div>
                            )}

                            <div className="dl-qd-footer">
                                <button
                                    type="button"
                                    className="dl-qd-all-btn"
                                    onClick={() => {
                                        onClose();
                                        onOpenAllVersions();
                                    }}
                                >
                                    查看全部历史版本
                                </button>
                            </div>
                        </>
                    )}
                </div>
            </div>
        </div>,
        document.body,
    );
}
