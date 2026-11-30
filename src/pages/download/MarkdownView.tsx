import { Fragment, useMemo, type ReactNode } from 'react';
import { openExternalUrl } from '../../api/shellBridge';

interface MarkdownViewProps {
    markdown: string;
    onImageClick?: (src: string, alt: string) => void;
}

const ALLOWED_TAGS = new Set([
    'a',
    'b',
    'blockquote',
    'br',
    'center',
    'code',
    'del',
    'details',
    'div',
    'em',
    'h1',
    'h2',
    'h3',
    'h4',
    'h5',
    'h6',
    'hr',
    'i',
    'img',
    'kbd',
    'li',
    'ol',
    'p',
    'pre',
    's',
    'span',
    'strong',
    'sub',
    'summary',
    'sup',
    'table',
    'tbody',
    'td',
    'th',
    'thead',
    'tr',
    'u',
    'ul',
]);

const DROP_WITH_CONTENT_TAGS = new Set([
    'script',
    'style',
    'iframe',
    'object',
    'embed',
    'noscript',
    'template',
    'svg',
    'math',
    'form',
    'input',
    'button',
    'textarea',
    'select',
]);

function isSafeHttpUrl(raw: string | null | undefined): string | null {
    if (!raw) return null;
    const trimmed = raw.trim();
    if (!trimmed) return null;
    try {
        const parsed = new URL(trimmed);
        if (parsed.protocol === 'https:' || parsed.protocol === 'http:') {
            return parsed.toString();
        }
    } catch {
        return null;
    }
    return null;
}

function escapeHtml(text: string): string {
    return text
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/"/g, '&quot;');
}

function escapeAttr(text: string): string {
    return text.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
}

function parseInline(text: string): string {
    const tokens: string[] = [];
    const stash = (html: string) => {
        const idx = tokens.length;
        tokens.push(html);
        return `\u0000T${idx}\u0000`;
    };

    let out = text;

    // 1. 行内代码 `...`
    out = out.replace(/`([^`\n]+)`/g, (_, code: string) => stash(`<code>${escapeHtml(code)}</code>`));

    // 2. 保护已有的白名单 HTML 标签，防止其属性中的下划线/星号/URL 被 Markdown 语法破坏
    out = out.replace(/<\/?[a-zA-Z][a-zA-Z0-9-]*(?:\s+[^<>]*)?\/?>/g, (tag) => stash(tag));

    // 3. 可点击图片徽章 [![alt](img)](href)
    out = out.replace(
        /\[\s*!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)\s*\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g,
        (_, alt: string, img: string, href: string) =>
            stash(`<a href="${escapeAttr(href)}"><img src="${escapeAttr(img)}" alt="${escapeAttr(alt)}" /></a>`),
    );

    // 4. 图片 ![alt](src)
    out = out.replace(/!\[([^\]]*)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g, (_, alt: string, src: string) =>
        stash(`<img src="${escapeAttr(src)}" alt="${escapeAttr(alt)}" />`),
    );

    // 5. 链接 [label](href)
    out = out.replace(/\[([^\]]+)\]\(([^)\s]+)(?:\s+"[^"]*")?\)/g, (_, label: string, href: string) =>
        stash(`<a href="${escapeAttr(href)}">${parseInline(label)}</a>`),
    );

    // 6. 尖括号自动链接 <https://...>
    out = out.replace(/<(https?:\/\/[^\s<>]+)>/g, (_, href: string) =>
        stash(`<a href="${escapeAttr(href)}">${escapeHtml(href)}</a>`),
    );

    // 7. 粗斜体 / 粗体 / 斜体 / 删除线
    out = out.replace(/\*\*\*([^*\n]+)\*\*\*/g, '<strong><em>$1</em></strong>');
    out = out.replace(/\*\*([^*\n]+)\*\*/g, '<strong>$1</strong>');
    out = out.replace(/__([^_\n]+)__/g, '<strong>$1</strong>');
    out = out.replace(/~~([^~\n]+)~~/g, '<del>$1</del>');
    out = out.replace(/(^|[\s(])\*([^*\n]+)\*(?=[\s).,!?:;]|$)/g, '$1<em>$2</em>');
    out = out.replace(/(^|[\s(])_([^_\n]+)_(?=[\s).,!?:;]|$)/g, '$1<em>$2</em>');

    // 8. 裸 URL 自动链接
    out = out.replace(/(^|[\s(])(https?:\/\/[^\s<>"')]+)/g, (_, lead: string, href: string) => {
        const clean = href.replace(/[.,;:!?]+$/, '');
        const trailing = href.slice(clean.length);
        return `${lead}${stash(`<a href="${escapeAttr(clean)}">${escapeHtml(clean)}</a>`)}${trailing}`;
    });

    // 9. 还原占位符
    let prev = '';
    while (out !== prev) {
        prev = out;
        out = out.replace(/\u0000T(\d+)\u0000/g, (_, idx: string) => tokens[Number(idx)] ?? '');
    }
    return out;
}

function splitTableRow(line: string): string[] {
    const trimmed = line.trim().replace(/^\|/, '').replace(/\|$/, '');
    return trimmed.split('|').map((cell) => cell.trim());
}

function isTableSeparator(line: string): boolean {
    const trimmed = line.trim();
    if (!trimmed.includes('|')) return false;
    const cells = splitTableRow(trimmed);
    return cells.length > 0 && cells.every((cell) => /^:?-{3,}:?$/.test(cell));
}

function isBlockStart(line: string): boolean {
    const trimmed = line.trim();
    if (!trimmed) return true;
    if (/^```/.test(trimmed)) return true;
    if (/^#{1,6}\s+/.test(trimmed)) return true;
    if (/^(?:---+|\*\*\*+|___+)$/.test(trimmed)) return true;
    if (/^>\s?/.test(trimmed)) return true;
    if (/^[-*+]\s+/.test(trimmed)) return true;
    if (/^\d+\.\s+/.test(trimmed)) return true;
    if (/^<\/?(?:div|p|center|details|summary|table|thead|tbody|tr|td|th|ul|ol|li|blockquote|hr|h[1-6]|pre)\b/i.test(trimmed)) {
        return true;
    }
    return false;
}

function markdownToHtml(source: string): string {
    const normalized = source.replace(/\r\n?/g, '\n');
    const lines = normalized.split('\n');
    const blocks: string[] = [];
    let i = 0;

    while (i < lines.length) {
        const line = lines[i];
        const trimmed = line.trim();

        if (!trimmed) {
            i += 1;
            continue;
        }

        // 1. 围栏代码块
        const fence = /^```([a-zA-Z0-9_-]*)/.exec(trimmed);
        if (fence) {
            i += 1;
            const codeLines: string[] = [];
            while (i < lines.length && !/^```/.test(lines[i].trim())) {
                codeLines.push(lines[i]);
                i += 1;
            }
            if (i < lines.length) i += 1;
            blocks.push(`<pre><code>${escapeHtml(codeLines.join('\n'))}</code></pre>`);
            continue;
        }

        // 2. 标题 # ~ ######
        const heading = /^(#{1,6})\s+(.+?)\s*#*$/.exec(trimmed);
        if (heading) {
            const level = heading[1].length;
            blocks.push(`<h${level}>${parseInline(heading[2])}</h${level}>`);
            i += 1;
            continue;
        }

        // 3. 水平分隔线
        if (/^(?:---+|\*\*\*+|___+)$/.test(trimmed)) {
            blocks.push('<hr />');
            i += 1;
            continue;
        }

        // 4. 引用块
        if (/^>\s?/.test(trimmed)) {
            const quoteLines: string[] = [];
            while (i < lines.length && /^>\s?/.test(lines[i].trim())) {
                quoteLines.push(lines[i].trim().replace(/^>\s?/, ''));
                i += 1;
            }
            blocks.push(`<blockquote>${markdownToHtml(quoteLines.join('\n'))}</blockquote>`);
            continue;
        }

        // 5. GFM 表格
        if (line.includes('|') && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
            const headerCells = splitTableRow(line);
            i += 2;
            const bodyRows: string[][] = [];
            while (i < lines.length && lines[i].trim().length > 0 && lines[i].includes('|')) {
                bodyRows.push(splitTableRow(lines[i]));
                i += 1;
            }
            const thead = `<thead><tr>${headerCells.map((c) => `<th>${parseInline(c)}</th>`).join('')}</tr></thead>`;
            const tbody =
                bodyRows.length > 0
                    ? `<tbody>${bodyRows
                          .map(
                              (row) =>
                                  `<tr>${headerCells
                                      .map((_, idx) => `<td>${parseInline(row[idx] ?? '')}</td>`)
                                      .join('')}</tr>`,
                          )
                          .join('')}</tbody>`
                    : '';
            blocks.push(`<table>${thead}${tbody}</table>`);
            continue;
        }

        // 6. 无序列表
        if (/^\s*[-*+]\s+/.test(line)) {
            const items: string[] = [];
            while (i < lines.length && /^\s*[-*+]\s+/.test(lines[i])) {
                items.push(`<li>${parseInline(lines[i].replace(/^\s*[-*+]\s+/, ''))}</li>`);
                i += 1;
            }
            blocks.push(`<ul>${items.join('')}</ul>`);
            continue;
        }

        // 7. 有序列表
        if (/^\s*\d+\.\s+/.test(line)) {
            const items: string[] = [];
            while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
                items.push(`<li>${parseInline(lines[i].replace(/^\s*\d+\.\s+/, ''))}</li>`);
                i += 1;
            }
            blocks.push(`<ol>${items.join('')}</ol>`);
            continue;
        }

        // 8. 块级 HTML 行（如 <center>、<div align="center">、<details> 等）
        if (/^<\/?(?:div|p|center|details|summary|table|thead|tbody|tr|td|th|ul|ol|li|blockquote|hr|h[1-6]|pre)\b/i.test(trimmed)) {
            blocks.push(parseInline(line));
            i += 1;
            continue;
        }

        // 9. 普通段落（合并连续文本行）
        const paraLines: string[] = [];
        while (i < lines.length && !isBlockStart(lines[i])) {
            paraLines.push(lines[i].trim());
            i += 1;
        }
        if (paraLines.length > 0) {
            blocks.push(`<p>${paraLines.map((l) => parseInline(l)).join('<br />')}</p>`);
        } else {
            blocks.push(`<p>${parseInline(trimmed)}</p>`);
            i += 1;
        }
    }

    return blocks.join('\n');
}

function renderDomNode(
    node: Node,
    key: string,
    onImageClick?: (src: string, alt: string) => void,
): ReactNode {
    if (node.nodeType === Node.TEXT_NODE) {
        return node.textContent;
    }
    if (node.nodeType !== Node.ELEMENT_NODE) {
        return null;
    }

    const el = node as Element;
    const tag = el.tagName.toLowerCase();

    if (DROP_WITH_CONTENT_TAGS.has(tag)) {
        return null;
    }

    const children = Array.from(el.childNodes).map((child, idx) =>
        renderDomNode(child, `${key}-${idx}`, onImageClick),
    );

    if (!ALLOWED_TAGS.has(tag)) {
        return <Fragment key={key}>{children}</Fragment>;
    }

    if (tag === 'br') return <br key={key} />;
    if (tag === 'hr') return <hr key={key} />;

    if (tag === 'a') {
        const href = isSafeHttpUrl(el.getAttribute('href'));
        if (!href) return <Fragment key={key}>{children}</Fragment>;
        const onlyImages =
            el.childNodes.length > 0 &&
            Array.from(el.childNodes).every(
                (child) =>
                    (child.nodeType === Node.ELEMENT_NODE &&
                        (child as Element).tagName.toLowerCase() === 'img') ||
                    (child.nodeType === Node.TEXT_NODE && (child.textContent ?? '').trim() === ''),
            );
        return (
            <a
                key={key}
                href={href}
                className={onlyImages ? 'dl-md-badge-link' : 'dl-md-link'}
                data-tip={href}
                onClick={(event) => {
                    event.preventDefault();
                    void openExternalUrl(href);
                }}
            >
                {children}
            </a>
        );
    }

    if (tag === 'img') {
        const src = isSafeHttpUrl(el.getAttribute('src'));
        if (!src) return null;
        const alt = el.getAttribute('alt') ?? '';
        const widthAttr = el.getAttribute('width');
        const heightAttr = el.getAttribute('height');
        const widthNum = widthAttr ? Number.parseInt(widthAttr, 10) : NaN;
        const heightNum = heightAttr ? Number.parseInt(heightAttr, 10) : NaN;
        const isInLink = el.parentElement?.tagName.toLowerCase() === 'a';
        const isSmallBadge =
            isInLink ||
            (Number.isFinite(heightNum) && heightNum > 0 && heightNum <= 64) ||
            /shields\.io|devins-badges|badge|ko-fi|discord|curseforge|modrinth\.svg/i.test(src);

        return (
            <img
                key={key}
                src={src}
                alt={alt}
                loading="lazy"
                className={isSmallBadge ? 'dl-md-badge-img' : 'dl-md-img'}
                style={
                    Number.isFinite(widthNum) && widthNum > 0
                        ? { maxWidth: `min(100%, ${widthNum}px)` }
                        : undefined
                }
                onClick={
                    !isInLink && onImageClick
                        ? () => onImageClick(src, alt)
                        : undefined
                }
            />
        );
    }

    const align = el.getAttribute('align')?.toLowerCase();
    const alignStyle =
        tag === 'center' || align === 'center'
            ? ({ textAlign: 'center' } as const)
            : align === 'right'
              ? ({ textAlign: 'right' } as const)
              : undefined;

    if (tag === 'center') {
        return (
            <div key={key} className="dl-md-center">
                {children}
            </div>
        );
    }

    if (tag === 'table') {
        return (
            <div key={key} className="dl-md-table-wrap">
                <table>{children}</table>
            </div>
        );
    }

    if (tag === 'details') {
        return (
            <details key={key} className="dl-md-details" open={el.hasAttribute('open')}>
                {children}
            </details>
        );
    }

    const TagName = tag as keyof React.JSX.IntrinsicElements;
    return (
        <TagName key={key} style={alignStyle}>
            {children}
        </TagName>
    );
}

/** 安全渲染 Modrinth 项目 Markdown 描述（零 dangerouslySetInnerHTML，外链统一走系统浏览器）。 */
export default function MarkdownView({ markdown, onImageClick }: MarkdownViewProps) {
    const rendered = useMemo(() => {
        if (!markdown.trim()) return null;
        const html = markdownToHtml(markdown);
        const parser = new DOMParser();
        const doc = parser.parseFromString(`<div>${html}</div>`, 'text/html');
        const root = doc.body.firstElementChild;
        if (!root) return null;
        return Array.from(root.childNodes).map((child, idx) =>
            renderDomNode(child, `md-${idx}`, onImageClick),
        );
    }, [markdown, onImageClick]);

    if (!rendered) return null;
    return <div className="dl-md">{rendered}</div>;
}
