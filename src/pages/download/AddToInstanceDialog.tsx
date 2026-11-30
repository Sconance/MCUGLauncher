import { useEffect, useMemo, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { listContentVersions } from '../../api/commands/content';
import downloadIcon from '../../assets/icons/ui/download.svg';
import SvgIcon from '../../components/SvgIcon';
import {
    filterVersionsForInstance,
    normalizeVersionChannel,
    pickPreferredVersion,
    usePreferReleaseDownload,
} from '../../shell/downloadPrefs';
import { usePresence } from '../../shell/usePresence';
import type { ContentItem, InstanceInfo, ResourceVersionInfo, ResourceVersionsInfo } from '../../types/launcher';
import { getLoaderIcon } from './modIcons';
import { getCachedVersions, makeVersionsCacheKey, setCachedVersions } from './searchCache';

interface AddToInstanceDialogProps {
    open: boolean;
    item: ContentItem | null;
    instances: InstanceInfo[];
    onClose: () => void;
    onInstallToInstance: (
        instance: InstanceInfo,
        token: string,
        version: ResourceVersionInfo,
    ) => Promise<void>;
}

interface CompatibleInstanceEntry {
    instance: InstanceInfo;
    version: ResourceVersionInfo;
    channel: 'release' | 'beta' | 'alpha';
}

function channelLabel(channel: 'release' | 'beta' | 'alpha'): string {
    if (channel === 'alpha') return 'Alpha';
    if (channel === 'beta') return 'Beta';
    return '正式版';
}

/**
 * 模组下载页未选择实例时弹出的「添加到实例」窗口（参考 Modrinth App，不含新建实例）：
 * - 拉取该模组的全量版本并筛选出所有兼容实例；
 * - 每个兼容实例右侧提供一键安装按钮，按「下载偏好」安装最新正式版（或最新测试版）。
 */
export default function AddToInstanceDialog({
    open,
    item,
    instances,
    onClose,
    onInstallToInstance,
}: AddToInstanceDialogProps) {
    const preferRelease = usePreferReleaseDownload();
    const { mounted, closing } = usePresence(open && item !== null, 170);

    // 保留退场动画期间的 item 引用，避免关闭瞬间内容清空
    const lastItemRef = useRef<ContentItem | null>(item);
    if (item) lastItemRef.current = item;
    const displayItem = item ?? lastItemRef.current;

    const [versions, setVersions] = useState<ResourceVersionsInfo | null>(null);
    const [loading, setLoading] = useState(false);
    const [error, setError] = useState('');
    const [query, setQuery] = useState('');
    const [installingIds, setInstallingIds] = useState<Record<string, boolean>>({});
    const [installedIds, setInstalledIds] = useState<Record<string, boolean>>({});
    const [rowErrors, setRowErrors] = useState<Record<string, string>>({});

    // 打开弹窗时拉取该模组的全量版本列表（优先命中缓存）
    useEffect(() => {
        if (!open || !item) return;
        let cancelled = false;
        setQuery('');
        setError('');
        setInstallingIds({});
        setInstalledIds({});
        setRowErrors({});

        const cacheKey = makeVersionsCacheKey(item.id, '', '');
        const cached = getCachedVersions(cacheKey);
        if (cached) {
            setVersions(cached);
            setLoading(false);
            return;
        }

        setVersions(null);
        setLoading(true);
        void listContentVersions(item.id, {
            requestId: `${item.id}-add-inst`,
            game: '',
            loader: '',
        })
            .then((result) => {
                if (cancelled) return;
                setCachedVersions(cacheKey, result);
                setVersions(result);
            })
            .catch((err) => {
                if (cancelled) return;
                setError(err instanceof Error ? err.message : '读取模组版本失败。');
            })
            .finally(() => {
                if (!cancelled) setLoading(false);
            });

        return () => {
            cancelled = true;
        };
    }, [open, item]);

    // Esc 关闭
    useEffect(() => {
        if (!open) return;
        const onKey = (event: KeyboardEvent) => {
            if (event.key === 'Escape') {
                event.preventDefault();
                onClose();
            }
        };
        window.addEventListener('keydown', onKey);
        return () => window.removeEventListener('keydown', onKey);
    }, [open, onClose]);

    // 过滤出兼容当前模组的实例，并计算每个实例对应的默认版本
    const compatibleEntries = useMemo<CompatibleInstanceEntry[]>(() => {
        const allItems = versions?.items ?? [];
        if (allItems.length === 0) return [];
        const list: CompatibleInstanceEntry[] = [];
        for (const inst of instances) {
            const matched = filterVersionsForInstance(allItems, inst);
            if (matched.length === 0) continue;
            const picked = pickPreferredVersion(matched, preferRelease);
            if (!picked) continue;
            list.push({
                instance: inst,
                version: picked,
                channel: normalizeVersionChannel(picked.versionType),
            });
        }
        return list;
    }, [instances, versions, preferRelease]);

    // 按搜索词过滤兼容实例
    const visibleEntries = useMemo(() => {
        const kw = query.trim().toLowerCase();
        if (!kw) return compatibleEntries;
        return compatibleEntries.filter(({ instance }) => {
            const haystack = `${instance.displayName} ${instance.name} ${instance.minecraft} ${instance.loader}`.toLowerCase();
            return haystack.includes(kw);
        });
    }, [compatibleEntries, query]);

    const handleInstall = async (entry: CompatibleInstanceEntry) => {
        if (!versions?.token) return;
        const id = entry.instance.id;
        if (installingIds[id]) return;
        setInstallingIds((prev) => ({ ...prev, [id]: true }));
        setRowErrors((prev) => {
            if (!prev[id]) return prev;
            const next = { ...prev };
            delete next[id];
            return next;
        });
        try {
            await onInstallToInstance(entry.instance, versions.token, entry.version);
            setInstalledIds((prev) => ({ ...prev, [id]: true }));
        } catch (err) {
            setRowErrors((prev) => ({
                ...prev,
                [id]: err instanceof Error ? err.message : '安装失败。',
            }));
        } finally {
            setInstallingIds((prev) => ({ ...prev, [id]: false }));
        }
    };

    if (!mounted || !displayItem) return null;

    return createPortal(
        <div
            className={`dl-ai-backdrop${closing ? ' is-closing' : ''}`}
            role="presentation"
            onClick={(event) => {
                if (event.target === event.currentTarget) onClose();
            }}
        >
            <div
                className={`dl-ai-dialog${closing ? ' is-closing' : ''}`}
                role="dialog"
                aria-modal="true"
                aria-label={`将 ${displayItem.name} 添加到实例`}
            >
                <div className="dl-ai-head">
                    <div className="dl-ai-head-main">
                        <div className="dl-ai-mod-icon" aria-hidden="true">
                            {displayItem.icon ? (
                                <img src={displayItem.icon} alt="" />
                            ) : (
                                <span>{displayItem.name.slice(0, 1)}</span>
                            )}
                        </div>
                        <div className="dl-ai-head-text">
                            <h3 className="dl-ai-title">添加到实例</h3>
                            <p className="dl-ai-sub">
                                <span className="dl-ai-mod-name">{displayItem.name}</span>
                                <span className="dl-ai-dot" aria-hidden="true">
                                    ·
                                </span>
                                <span>{preferRelease ? '默认优先正式版' : '默认最新版本'}</span>
                            </p>
                        </div>
                    </div>
                    <button
                        type="button"
                        className="dl-qd-close"
                        aria-label="关闭"
                        onClick={onClose}
                    >
                        ×
                    </button>
                </div>

                <div className="dl-ai-body">
                    <div className="dl-gv-search-wrap dl-ai-search-wrap">
                        <svg
                            className="dl-gv-search-icon"
                            viewBox="0 0 16 16"
                            width="13"
                            height="13"
                            aria-hidden="true"
                        >
                            <circle
                                cx="7"
                                cy="7"
                                r="4.5"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="1.5"
                            />
                            <path
                                d="M10.4 10.4L13.5 13.5"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="1.5"
                                strokeLinecap="round"
                            />
                        </svg>
                        <input
                            type="search"
                            className="dl-gv-search"
                            placeholder="搜索实例…"
                            value={query}
                            onChange={(event) => setQuery(event.target.value)}
                        />
                    </div>

                    <div className="dl-ai-list" role="list">
                        {loading ? (
                            <p className="dl-ai-empty">正在检查兼容实例…</p>
                        ) : error ? (
                            <p className="dl-ai-empty is-error">{error}</p>
                        ) : instances.length === 0 ? (
                            <p className="dl-ai-empty">当前游戏目录还没有可用的实例。</p>
                        ) : compatibleEntries.length === 0 ? (
                            <p className="dl-ai-empty">没有兼容此模组的实例。</p>
                        ) : visibleEntries.length === 0 ? (
                            <p className="dl-ai-empty">没有匹配「{query}」的兼容实例。</p>
                        ) : (
                            visibleEntries.map((entry) => {
                                const { instance, version, channel } = entry;
                                const loaderIcon = getLoaderIcon(instance.loader);
                                const busy = !!installingIds[instance.id];
                                const done = !!installedIds[instance.id];
                                const rowError = rowErrors[instance.id];
                                return (
                                    <div key={instance.id} className="dl-ai-row" role="listitem">
                                        <div
                                            className="dl-ai-inst-icon"
                                            style={
                                                loaderIcon?.color
                                                    ? { color: loaderIcon.color }
                                                    : undefined
                                            }
                                            aria-hidden="true"
                                        >
                                            {loaderIcon ? (
                                                <SvgIcon src={loaderIcon.src} />
                                            ) : (
                                                <span>{instance.displayName.slice(0, 1)}</span>
                                            )}
                                        </div>

                                        <div className="dl-ai-inst-main">
                                            <span className="dl-ai-inst-name" data-tip={instance.displayName}>
                                                {instance.displayName}
                                            </span>
                                            <span className="dl-ai-inst-meta">
                                                <span>
                                                    {instance.minecraft} · {instance.loader}
                                                </span>
                                                <span className={`dl-ai-ch is-${channel}`}>
                                                    {channelLabel(channel)}
                                                </span>
                                                <span className="dl-ai-ver" data-tip={version.name}>
                                                    {version.name}
                                                </span>
                                            </span>
                                            {rowError ? (
                                                <span className="dl-ai-row-err">{rowError}</span>
                                            ) : null}
                                        </div>

                                        <button
                                            type="button"
                                            className={`dl-ai-install-btn${done ? ' is-done' : ''}`}
                                            disabled={busy}
                                            onClick={() => void handleInstall(entry)}
                                        >
                                            {!busy && !done ? <SvgIcon src={downloadIcon} /> : null}
                                            <span>{busy ? '安装中…' : done ? '已添加' : '安装'}</span>
                                        </button>
                                    </div>
                                );
                            })
                        )}
                    </div>
                </div>

                <div className="dl-ai-foot">
                    <span className="dl-ai-count">
                        <svg viewBox="0 0 16 16" width="14" height="14" aria-hidden="true">
                            <path
                                d="M8 1.8L13.4 4.9V11.1L8 14.2L2.6 11.1V4.9L8 1.8Z"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="1.35"
                                strokeLinejoin="round"
                            />
                            <path
                                d="M2.6 4.9L8 8L13.4 4.9M8 8V14.2"
                                fill="none"
                                stroke="currentColor"
                                strokeWidth="1.35"
                                strokeLinejoin="round"
                            />
                        </svg>
                        <span>
                            {loading
                                ? '正在检索兼容实例…'
                                : `${compatibleEntries.length} 个兼容实例`}
                        </span>
                    </span>
                    <button type="button" className="dl-ai-cancel" onClick={onClose}>
                        取消
                    </button>
                </div>
            </div>
        </div>,
        document.body,
    );
}
