import type { CSSProperties } from 'react';
import downloadIcon from '../../assets/icons/ui/download.svg';
import SvgIcon from '../../components/SvgIcon';
import type { ContentItem } from '../../types/launcher';
import { formatTagLabel, getTagIcon } from './modIcons';

interface ContentCardProps {
    item: ContentItem;
    bookmarked: boolean;
    /** 列表中的序号，用于自上而下波状显现的错峰延迟 */
    waveIndex?: number;
    /** 模组下载页提供的「添加到实例」动作（仅模组分区传入） */
    onAddToInstance?: () => void;
    /** 当前卡片「添加到实例」的即时状态 */
    addState?: 'idle' | 'loading' | 'done';
    /** 按钮提示文案（如已选实例名） */
    addTooltip?: string;
    onOpen: () => void;
    onToggleBookmark: () => void;
}

/** 列表 / 网格里的一张资源卡：整卡可点进详情，右侧操作按钮单独拦事件。 */
export default function ContentCard({
    item,
    bookmarked,
    waveIndex = 0,
    onAddToInstance,
    addState = 'idle',
    addTooltip,
    onOpen,
    onToggleBookmark,
}: ContentCardProps) {
    const waveStyle = { '--wave-index': Math.min(waveIndex, 12) } as CSSProperties;
    return (
        <article
            className="dl-card dl-wave-item"
            style={waveStyle}
            role="button"
            tabIndex={0}
            onClick={onOpen}
            onKeyDown={(event) => {
                if (event.key === 'Enter' || event.key === ' ') {
                    event.preventDefault();
                    onOpen();
                }
            }}
        >
            <div className="dl-icon" aria-hidden="true">
                {item.icon ? <img src={item.icon} alt="" /> : <span>{item.name.slice(0, 1)}</span>}
            </div>

            <div className="dl-card-main">
                <h3 className="dl-card-title">
                    <button
                        type="button"
                        className="dl-link"
                        onClick={(event) => {
                            event.stopPropagation();
                            onOpen();
                        }}
                    >
                        {item.name}
                    </button>
                    {item.author.length > 0 ? <span className="dl-by">by {item.author}</span> : null}
                </h3>
                <p className="dl-desc">{item.description}</p>
                {item.tags.length > 0 ? (
                    <div className="dl-tags">
                        {item.tags.slice(0, 3).map((tag) => {
                            const icon = getTagIcon(tag);
                            return (
                                <span key={tag} className="dl-tag">
                                    {icon ? (
                                        <span className="dl-tag-icon" style={icon.color ? { color: icon.color } : undefined}>
                                            <SvgIcon src={icon.src} />
                                        </span>
                                    ) : null}
                                    {formatTagLabel(tag)}
                                </span>
                            );
                        })}
                        {item.tags.length > 3 ? <span className="dl-tag more">+{item.tags.length - 3}</span> : null}
                    </div>
                ) : null}
            </div>

            <div className="dl-stats">
                <span className="dl-stat" data-tip="下载量">
                    <SvgIcon src={downloadIcon} />
                    {item.downloads.length > 0 ? item.downloads : '—'}
                </span>
                {onAddToInstance ? (
                    <button
                        type="button"
                        className={`dl-add-inst${addState === 'done' ? ' is-done' : ''}`}
                        disabled={addState === 'loading'}
                        data-tip={addTooltip}
                        onClick={(event) => {
                            event.stopPropagation();
                            onAddToInstance();
                        }}
                    >
                        {addState === 'idle' ? <SvgIcon src={downloadIcon} /> : null}
                        <span>
                            {addState === 'loading'
                                ? '安装中…'
                                : addState === 'done'
                                  ? '已添加'
                                  : '添加到实例'}
                        </span>
                    </button>
                ) : null}
                <div className="dl-card-subactions">
                    <button
                        type="button"
                        className={`dl-fav${bookmarked ? ' on' : ''}`}
                        onClick={(event) => {
                            event.stopPropagation();
                            onToggleBookmark();
                        }}
                    >
                        {bookmarked ? '已收藏' : '收藏'}
                    </button>
                    <button
                        type="button"
                        className="dl-more"
                        onClick={(event) => {
                            event.stopPropagation();
                            onOpen();
                        }}
                    >
                        详情
                    </button>
                </div>
            </div>
        </article>
    );
}
