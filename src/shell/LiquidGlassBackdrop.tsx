import { useEffect, useRef } from "react";
import {
  createLiquidGlassSurface,
  isLiquidGlassAvailable,
  renderBackgroundToBitmap,
  type LiquidGlassBackgroundSource,
  type LiquidGlassRect,
  type LiquidGlassSurface,
} from "@mcugl/frontpack-sdk";

export interface LiquidGlassBackdropProps {
  /** 当前壁纸（图片 URL 或纯色）。 */
  wallpaper: { kind: "image"; url: string } | { kind: "solid" };
  /** 顶部悬浮导航胶囊的窗口坐标矩形（CSS 像素）。 */
  navBarRect: LiquidGlassRect | null;
  /** 顶部导航选中项滑块的窗口坐标矩形（CSS 像素）。 */
  indicatorRect: LiquidGlassRect | null;
  /** 非「启动」页时的大圆角内容面板矩形；主页为 null。 */
  panelRect: LiquidGlassRect | null;
  /** GPU 引擎就绪状态变化回调，用于控制 CSS 降级层显隐。 */
  onReadyChange?: (ready: boolean) => void;
}

function toBackgroundSource(
  wallpaper: LiquidGlassBackdropProps["wallpaper"],
): LiquidGlassBackgroundSource {
  if (wallpaper.kind === "image") {
    return { kind: "image", url: wallpaper.url };
  }
  const bg = getComputedStyle(document.documentElement).getPropertyValue("--app-bg").trim();
  return { kind: "solid", color: bg || "#f3f7f6" };
}

function validRect(rect: LiquidGlassRect | null): rect is LiquidGlassRect {
  return rect !== null && rect.width > 1 && rect.height > 1;
}

/**
 * 基于宿主 `liquid-rust` WebGPU 运行时的全窗液态玻璃层。
 *
 * 通过 `@mcugl/frontpack-sdk` 统一驱动，仅在宿主注入运行时且 WebGPU 可用时激活；
 * 不可用或初始化失败时静默保持 CSS 磨砂降级，不阻塞页面交互。
 */
export default function LiquidGlassBackdrop({
  wallpaper,
  navBarRect,
  indicatorRect,
  panelRect,
  onReadyChange,
}: LiquidGlassBackdropProps) {
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const surfaceRef = useRef<LiquidGlassSurface | null>(null);
  const navBarIdRef = useRef<number | null>(null);
  const indicatorIdRef = useRef<number | null>(null);
  const panelIdRef = useRef<number | null>(null);
  const wallpaperRef = useRef(wallpaper);
  const navBarRectRef = useRef(navBarRect);
  const indicatorRectRef = useRef(indicatorRect);
  const panelRectRef = useRef(panelRect);

  wallpaperRef.current = wallpaper;
  navBarRectRef.current = navBarRect;
  indicatorRectRef.current = indicatorRect;
  panelRectRef.current = panelRect;

  // 1. 初始化 WebGPU + liquid-rust 渲染器，并监听窗口 resize 与导航指针交互
  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas || !isLiquidGlassAvailable()) {
      onReadyChange?.(false);
      return;
    }

    let cancelled = false;
    let resizeTimer: number | null = null;
    let currentBitmap: ImageBitmap | null = null;

    const getCanvasMetrics = () => {
      const dpr = Math.min(window.devicePixelRatio || 1, 2);
      const cssW = Math.max(1, Math.round(window.innerWidth));
      const cssH = Math.max(1, Math.round(window.innerHeight));
      return {
        dpr,
        width: Math.max(1, Math.round(cssW * dpr)),
        height: Math.max(1, Math.round(cssH * dpr)),
      };
    };

    const syncShapesImmediate = (surface: LiquidGlassSurface) => {
      const nav = navBarRectRef.current;
      if (validRect(nav)) {
        if (navBarIdRef.current === null) {
          navBarIdRef.current = surface.add({
            ...nav,
            radius: -1,
            material: "clear-bar",
            z: 2,
          });
        } else {
          surface.place(navBarIdRef.current, nav);
        }
      }

      const ind = indicatorRectRef.current;
      if (validRect(ind)) {
        if (indicatorIdRef.current === null) {
          indicatorIdRef.current = surface.add({
            ...ind,
            radius: -1,
            material: "clear",
            interactive: true,
            lens: true,
            z: 3,
          });
        } else {
          surface.place(indicatorIdRef.current, ind);
        }
      }

      const panel = panelRectRef.current;
      if (validRect(panel)) {
        if (panelIdRef.current === null) {
          panelIdRef.current = surface.add({
            ...panel,
            radius: 18,
            material: "regular",
            z: 1,
          });
        } else {
          surface.place(panelIdRef.current, panel);
        }
      }
    };

    const init = async () => {
      try {
        const { dpr, width, height } = getCanvasMetrics();
        canvas.width = width;
        canvas.height = height;
        const bitmap = await renderBackgroundToBitmap(
          toBackgroundSource(wallpaperRef.current),
          width,
          height,
        );
        if (cancelled) {
          bitmap.close();
          return;
        }
        currentBitmap = bitmap;
        const reduceMotion = window.matchMedia?.("(prefers-reduced-motion: reduce)").matches ?? false;
        const surface = await createLiquidGlassSurface({
          canvas,
          background: bitmap,
          scale: dpr,
          glassOnGlass: false,
          appearance: {
            transparency: 0.45,
            dark: false,
            reduceTransparency: false,
            increaseContrast: false,
            reduceMotion,
            adaptToContent: false,
          },
        });
        if (cancelled) {
          surface.dispose();
          return;
        }
        surfaceRef.current = surface;
        syncShapesImmediate(surface);
        onReadyChange?.(true);
      } catch (error) {
        console.warn("[mcugl] liquid-rust WebGPU 初始化失败，回退至磨砂样式：", error);
        onReadyChange?.(false);
      }
    };

    void init();

    const handleResize = () => {
      if (resizeTimer !== null) window.clearTimeout(resizeTimer);
      resizeTimer = window.setTimeout(() => {
        resizeTimer = null;
        const surface = surfaceRef.current;
        if (!surface || surface.isDisposed || cancelled) return;
        const { dpr, width, height } = getCanvasMetrics();
        canvas.width = width;
        canvas.height = height;
        void renderBackgroundToBitmap(toBackgroundSource(wallpaperRef.current), width, height)
          .then((bitmap) => {
            if (cancelled || surface.isDisposed) {
              bitmap.close();
              return;
            }
            currentBitmap?.close();
            currentBitmap = bitmap;
            surface.resize(width, height, dpr, bitmap);
            syncShapesImmediate(surface);
          })
          .catch(() => {
            // 壁纸重绘失败时保持当前纹理
          });
      }, 48);
    };

    const handlePointerDown = (event: PointerEvent) => {
      const surface = surfaceRef.current;
      const nav = navBarRectRef.current;
      if (!surface || !validRect(nav)) return;
      if (
        event.clientX >= nav.x - 8 &&
        event.clientX <= nav.x + nav.width + 8 &&
        event.clientY >= nav.y - 8 &&
        event.clientY <= nav.y + nav.height + 8
      ) {
        surface.pointerDown(event.clientX, event.clientY);
      }
    };

    const handlePointerMove = (event: PointerEvent) => {
      if (event.buttons === 0) return;
      surfaceRef.current?.pointerMove(event.clientX, event.clientY);
    };

    const handlePointerUp = () => {
      surfaceRef.current?.pointerUp();
    };

    window.addEventListener("resize", handleResize);
    window.addEventListener("pointerdown", handlePointerDown, true);
    window.addEventListener("pointermove", handlePointerMove, true);
    window.addEventListener("pointerup", handlePointerUp, true);
    window.addEventListener("pointercancel", handlePointerUp, true);

    return () => {
      cancelled = true;
      if (resizeTimer !== null) window.clearTimeout(resizeTimer);
      window.removeEventListener("resize", handleResize);
      window.removeEventListener("pointerdown", handlePointerDown, true);
      window.removeEventListener("pointermove", handlePointerMove, true);
      window.removeEventListener("pointerup", handlePointerUp, true);
      window.removeEventListener("pointercancel", handlePointerUp, true);
      surfaceRef.current?.dispose();
      surfaceRef.current = null;
      navBarIdRef.current = null;
      indicatorIdRef.current = null;
      panelIdRef.current = null;
      currentBitmap?.close();
      currentBitmap = null;
      onReadyChange?.(false);
    };
  }, [onReadyChange]);

  // 2. 壁纸切换时刷新内容纹理
  const wallpaperKey = wallpaper.kind === "image" ? wallpaper.url : "solid";
  useEffect(() => {
    const surface = surfaceRef.current;
    const canvas = canvasRef.current;
    if (!surface || !canvas || surface.isDisposed) return;
    let cancelled = false;
    void renderBackgroundToBitmap(toBackgroundSource(wallpaper), canvas.width, canvas.height)
      .then((bitmap) => {
        if (cancelled || surface.isDisposed) {
          bitmap.close();
          return;
        }
        surface.updateContent(bitmap);
        bitmap.close();
      })
      .catch(() => {
        // 忽略壁纸加载失败
      });
    return () => {
      cancelled = true;
    };
  }, [wallpaper, wallpaperKey]);

  // 3. 同步顶部导航胶囊底栏位置
  useEffect(() => {
    const surface = surfaceRef.current;
    if (!surface || surface.isDisposed || !validRect(navBarRect)) return;
    if (navBarIdRef.current === null) {
      navBarIdRef.current = surface.add({
        ...navBarRect,
        radius: -1,
        material: "clear-bar",
        z: 2,
      });
    } else {
      surface.place(navBarIdRef.current, navBarRect);
    }
  }, [navBarRect]);

  // 4. 同步顶部导航选中项液态透镜滑块（使用弹簧动画平滑滑动）
  useEffect(() => {
    const surface = surfaceRef.current;
    if (!surface || surface.isDisposed || !validRect(indicatorRect)) return;
    if (indicatorIdRef.current === null) {
      indicatorIdRef.current = surface.add({
        ...indicatorRect,
        radius: -1,
        material: "clear",
        interactive: true,
        lens: true,
        z: 3,
      });
    } else {
      surface.setFrame(indicatorIdRef.current, indicatorRect);
    }
  }, [indicatorRect]);

  // 5. 同步非「启动」页大圆角面板玻璃的显隐与尺寸
  useEffect(() => {
    const surface = surfaceRef.current;
    if (!surface || surface.isDisposed) return;
    if (validRect(panelRect)) {
      if (panelIdRef.current === null) {
        panelIdRef.current = surface.add({
          ...panelRect,
          radius: 18,
          material: "regular",
          z: 1,
        });
      } else {
        surface.place(panelIdRef.current, panelRect);
      }
    } else if (panelIdRef.current !== null) {
      surface.remove(panelIdRef.current);
      panelIdRef.current = null;
    }
  }, [panelRect]);

  return <canvas ref={canvasRef} className="liquid-glass-canvas" aria-hidden="true" />;
}
