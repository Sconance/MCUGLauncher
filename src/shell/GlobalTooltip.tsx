import { useEffect, useLayoutEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";

type TipSide = "top" | "bottom" | "left" | "right";

interface ActiveTip {
  el: HTMLElement;
  text: string;
  preferredSide: TipSide;
}

interface TipLayout {
  left: number;
  top: number;
  side: TipSide;
}

const GAP = 7;
const VIEWPORT_MARGIN = 8;
const NATIVE_TITLE_ATTR = "data-mcugl-native-title";

function parseSide(value: string | null): TipSide {
  if (value === "bottom" || value === "left" || value === "right" || value === "top") {
    return value;
  }
  return "top";
}

function readTipText(el: HTMLElement): string {
  const dataTip = el.getAttribute("data-tip");
  if (dataTip && dataTip.trim().length > 0) return dataTip;
  const savedTitle = el.getAttribute(NATIVE_TITLE_ATTR);
  if (savedTitle && savedTitle.trim().length > 0) return savedTitle;
  const nativeTitle = el.getAttribute("title");
  if (nativeTitle && nativeTitle.trim().length > 0) return nativeTitle;
  return "";
}

function hasTip(el: Element): el is HTMLElement {
  if (!(el instanceof HTMLElement)) return false;
  return readTipText(el).length > 0;
}

function findTipElementFromEvent(target: EventTarget | null, clientX?: number, clientY?: number): HTMLElement | null {
  // 优先用 elementsFromPoint，可同时命中 disabled 按钮（浏览器不会对 disabled 元素派发 mouseover/pointermove target）
  if (typeof clientX === "number" && typeof clientY === "number" && typeof document.elementsFromPoint === "function") {
    const stack = document.elementsFromPoint(clientX, clientY);
    for (const node of stack) {
      if (hasTip(node)) return node;
    }
  }
  if (target instanceof Element) {
    let cur: Element | null = target;
    while (cur) {
      if (hasTip(cur)) return cur;
      cur = cur.parentElement;
    }
  }
  return null;
}

function suppressNativeTitle(el: HTMLElement) {
  const title = el.getAttribute("title");
  if (title !== null) {
    el.setAttribute(NATIVE_TITLE_ATTR, title);
    el.removeAttribute("title");
  }
}

function restoreNativeTitle(el: HTMLElement | null) {
  if (!el) return;
  const saved = el.getAttribute(NATIVE_TITLE_ATTR);
  if (saved !== null) {
    if (!el.hasAttribute("title")) {
      el.setAttribute("title", saved);
    }
    el.removeAttribute(NATIVE_TITLE_ATTR);
  }
}

function clamp(value: number, min: number, max: number): number {
  if (max < min) return min;
  return Math.min(Math.max(value, min), max);
}

function computeLayout(anchor: DOMRect, tipWidth: number, tipHeight: number, preferred: TipSide): TipLayout {
  const vw = window.innerWidth;
  const vh = window.innerHeight;

  const orderMap: Record<TipSide, TipSide[]> = {
    top: ["top", "bottom", "left", "right"],
    bottom: ["bottom", "top", "left", "right"],
    right: ["right", "left", "top", "bottom"],
    left: ["left", "right", "top", "bottom"],
  };

  const space: Record<TipSide, number> = {
    top: anchor.top - VIEWPORT_MARGIN,
    bottom: vh - anchor.bottom - VIEWPORT_MARGIN,
    left: anchor.left - VIEWPORT_MARGIN,
    right: vw - anchor.right - VIEWPORT_MARGIN,
  };

  const fits = (side: TipSide): boolean => {
    if (side === "top" || side === "bottom") {
      return space[side] >= tipHeight + GAP;
    }
    return space[side] >= tipWidth + GAP;
  };

  const candidates = orderMap[preferred];
  let chosen = candidates.find(fits);
  if (!chosen) {
    // 四个方向都略挤时，选择可用空间相对最充裕的方向
    chosen = candidates.reduce((best, side) => (space[side] > space[best] ? side : best), candidates[0]);
  }

  let left = 0;
  let top = 0;
  if (chosen === "top") {
    left = clamp(anchor.left + anchor.width / 2 - tipWidth / 2, VIEWPORT_MARGIN, vw - tipWidth - VIEWPORT_MARGIN);
    top = clamp(anchor.top - GAP - tipHeight, VIEWPORT_MARGIN, vh - tipHeight - VIEWPORT_MARGIN);
  } else if (chosen === "bottom") {
    left = clamp(anchor.left + anchor.width / 2 - tipWidth / 2, VIEWPORT_MARGIN, vw - tipWidth - VIEWPORT_MARGIN);
    top = clamp(anchor.bottom + GAP, VIEWPORT_MARGIN, vh - tipHeight - VIEWPORT_MARGIN);
  } else if (chosen === "right") {
    left = clamp(anchor.right + GAP, VIEWPORT_MARGIN, vw - tipWidth - VIEWPORT_MARGIN);
    top = clamp(anchor.top + anchor.height / 2 - tipHeight / 2, VIEWPORT_MARGIN, vh - tipHeight - VIEWPORT_MARGIN);
  } else {
    left = clamp(anchor.left - GAP - tipWidth, VIEWPORT_MARGIN, vw - tipWidth - VIEWPORT_MARGIN);
    top = clamp(anchor.top + anchor.height / 2 - tipHeight / 2, VIEWPORT_MARGIN, vh - tipHeight - VIEWPORT_MARGIN);
  }

  return { left, top, side: chosen };
}

/**
 * 全局悬停说明浮层：
 * - 统一以深色圆角胶囊样式渲染所有 `[data-tip]`（以及兜底拦截原生 `[title]`）；
 * - 渲染在 body 顶层，不会被 `overflow: hidden` / 滚动容器裁切；
 * - 支持 `disabled` 按钮悬停；
 * - 尊重 `data-tip-side` 并在视口边界不足时自动翻转与钳位。
 */
export default function GlobalTooltip() {
  const [active, setActive] = useState<ActiveTip | null>(null);
  const [layout, setLayout] = useState<TipLayout | null>(null);
  const [visible, setVisible] = useState(false);

  const activeElRef = useRef<HTMLElement | null>(null);
  const tipRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const clear = () => {
      if (!activeElRef.current) return;
      restoreNativeTitle(activeElRef.current);
      activeElRef.current = null;
      setVisible(false);
      setActive(null);
      setLayout(null);
    };

    const activate = (el: HTMLElement) => {
      suppressNativeTitle(el);
      const text = readTipText(el);
      if (!text) {
        clear();
        return;
      }
      const preferredSide = parseSide(el.getAttribute("data-tip-side"));
      if (activeElRef.current === el) {
        setActive((prev) =>
          prev && prev.text === text && prev.preferredSide === preferredSide
            ? prev
            : { el, text, preferredSide },
        );
        return;
      }
      if (activeElRef.current) {
        restoreNativeTitle(activeElRef.current);
      }
      activeElRef.current = el;
      setVisible(false);
      setLayout(null);
      setActive({ el, text, preferredSide });
    };

    const onPointerMove = (e: PointerEvent) => {
      if (e.pointerType === "touch") return;
      const hit = findTipElementFromEvent(e.target, e.clientX, e.clientY);
      if (hit) {
        activate(hit);
      } else {
        clear();
      }
    };

    const onFocusIn = (e: FocusEvent) => {
      const target = e.target instanceof HTMLElement ? e.target : null;
      if (!target) return;
      try {
        if (!target.matches(":focus-visible")) return;
      } catch {
        return;
      }
      const hit = findTipElementFromEvent(target);
      if (hit) activate(hit);
    };

    const onFocusOut = () => clear();
    const onPointerDown = () => clear();
    const onScroll = () => clear();
    const onBlur = () => clear();
    const onDocLeave = () => clear();

    document.addEventListener("pointermove", onPointerMove, { passive: true });
    document.addEventListener("focusin", onFocusIn);
    document.addEventListener("focusout", onFocusOut);
    document.addEventListener("pointerdown", onPointerDown, true);
    document.addEventListener("scroll", onScroll, true);
    document.addEventListener("mouseleave", onDocLeave);
    window.addEventListener("blur", onBlur);

    return () => {
      document.removeEventListener("pointermove", onPointerMove);
      document.removeEventListener("focusin", onFocusIn);
      document.removeEventListener("focusout", onFocusOut);
      document.removeEventListener("pointerdown", onPointerDown, true);
      document.removeEventListener("scroll", onScroll, true);
      document.removeEventListener("mouseleave", onDocLeave);
      window.removeEventListener("blur", onBlur);
      restoreNativeTitle(activeElRef.current);
      activeElRef.current = null;
    };
  }, []);

  // 监听当前激活元素的属性变化（例如点击按钮后 data-tip 文案更新或移除）
  useEffect(() => {
    if (!active) return;
    const el = active.el;
    const observer = new MutationObserver(() => {
      if (!el.isConnected) {
        restoreNativeTitle(el);
        activeElRef.current = null;
        setVisible(false);
        setActive(null);
        setLayout(null);
        return;
      }
      const nextText = readTipText(el);
      if (!nextText) {
        restoreNativeTitle(el);
        activeElRef.current = null;
        setVisible(false);
        setActive(null);
        setLayout(null);
        return;
      }
      const nextSide = parseSide(el.getAttribute("data-tip-side"));
      setActive((prev) =>
        prev && prev.el === el && prev.text === nextText && prev.preferredSide === nextSide
          ? prev
          : { el, text: nextText, preferredSide: nextSide },
      );
    });

    observer.observe(el, {
      attributes: true,
      attributeFilter: ["data-tip", "data-tip-side", "title"],
    });
    return () => observer.disconnect();
  }, [active?.el]);

  // 测量浮层尺寸并计算视口内最佳落点
  useLayoutEffect(() => {
    if (!active || !tipRef.current) return;
    if (!active.el.isConnected) {
      setActive(null);
      return;
    }
    const anchorRect = active.el.getBoundingClientRect();
    const tipRect = tipRef.current.getBoundingClientRect();
    const nextLayout = computeLayout(anchorRect, tipRect.width, tipRect.height, active.preferredSide);
    setLayout(nextLayout);
    const raf = window.requestAnimationFrame(() => {
      setVisible(true);
    });
    return () => window.cancelAnimationFrame(raf);
  }, [active]);

  if (!active || typeof document === "undefined") return null;

  return createPortal(
    <div
      ref={tipRef}
      role="tooltip"
      className={`app-tooltip${visible ? " is-visible" : ""}`}
      data-side={layout?.side ?? active.preferredSide}
      style={
        layout
          ? { left: `${Math.round(layout.left)}px`, top: `${Math.round(layout.top)}px` }
          : { left: "-9999px", top: "-9999px" }
      }
    >
      {active.text}
    </div>,
    document.body,
  );
}
