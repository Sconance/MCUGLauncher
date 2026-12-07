import { SkinViewer } from "skinview3d";

const HEAD_SIZE = 96;
const HEAD_PIXEL_RATIO = 2;

const avatarCache = new Map<string, string>();
let sharedViewer: SkinViewer | null = null;
let webglUnavailable = false;
let renderQueue: Promise<void> = Promise.resolve();

/** 判断字符串是否为可用于皮肤渲染的位图地址（排除空串与内置 SVG 占位图）。 */
export function isSkinTextureUrl(src?: string | null): src is string {
  if (!src) return false;
  const trimmed = src.trim();
  if (trimmed.length === 0) return false;
  if (trimmed.startsWith("data:image/svg")) return false;
  if (trimmed.toLowerCase().endsWith(".svg")) return false;
  return true;
}

function getSharedViewer(): SkinViewer | null {
  if (webglUnavailable) return null;
  if (sharedViewer && !sharedViewer.disposed) return sharedViewer;

  try {
    const viewer = new SkinViewer({
      width: HEAD_SIZE,
      height: HEAD_SIZE,
      pixelRatio: HEAD_PIXEL_RATIO,
      preserveDrawingBuffer: true,
      renderPaused: true,
      enableControls: false,
    });

    // 只保留玩家头部（含外层帽子/头发层），隐藏身体与四肢
    const { skin } = viewer.playerObject;
    skin.body.visible = false;
    skin.rightArm.visible = false;
    skin.leftArm.visible = false;
    skin.rightLeg.visible = false;
    skin.leftLeg.visible = false;
    viewer.playerObject.cape.visible = false;
    viewer.playerObject.elytra.visible = false;

    // 头部网格本地 y = 4，下移 4 让 8×8×8 内层与 9×9×9 外层帽子几何中心落在原点 (0, 0, 0)
    skin.position.y = -4;
    skin.head.innerLayer.visible = true;
    skin.head.outerLayer.visible = true;

    // 正前方平视机位（低 FOV 减少透视畸变，同时让 9×9×9 外层双层皮肤自然包覆内层脸部）
    viewer.camera.fov = 22;
    viewer.camera.aspect = 1;
    viewer.camera.position.set(0, 0, 29.5);
    viewer.camera.lookAt(0, 0, 0);
    viewer.camera.updateProjectionMatrix();

    // 正面均匀补光，还原皮肤原色并保留外层边缘层次
    viewer.globalLight.intensity = 3.0;
    viewer.cameraLight.intensity = 0.25;

    sharedViewer = viewer;
    return viewer;
  } catch {
    webglUnavailable = true;
    return null;
  }
}

/** WebGL 不可用时的 2D Canvas 兜底：裁出皮肤正面 8×8 脸部并叠加外层帽子。 */
function renderFace2dFallback(skinSource: string): Promise<string> {
  return new Promise((resolve, reject) => {
    const image = new Image();
    image.crossOrigin = "anonymous";
    image.onload = () => {
      const unit = Math.max(1, Math.floor(image.naturalWidth / 64));
      const faceSize = 8 * unit;
      const canvas = document.createElement("canvas");
      canvas.width = 64;
      canvas.height = 64;
      const ctx = canvas.getContext("2d");
      if (!ctx) {
        reject(new Error("Canvas 2D context unavailable"));
        return;
      }
      ctx.imageSmoothingEnabled = false;
      ctx.drawImage(image, faceSize, faceSize, faceSize, faceSize, 4, 4, 56, 56);
      if (image.naturalWidth >= 64 * unit && image.naturalHeight >= 32 * unit) {
        ctx.drawImage(image, 40 * unit, faceSize, faceSize, faceSize, 1, 1, 62, 62);
      }
      resolve(canvas.toDataURL("image/png"));
    };
    image.onerror = () => reject(new Error("Failed to load skin image"));
    image.src = skinSource;
  });
}

/** 同步读取已缓存的 3D 头像 data URL（用于组件首帧无闪烁展示）。 */
export function getCachedSkinHeadAvatar(skinSource: string): string | null {
  return avatarCache.get(skinSource) ?? null;
}

/**
 * 使用 `skinview3d` 将皮肤贴图离线渲染为透明背景的 3D 玩家头部 PNG data URL，
 * 通过单一共享 WebGL 上下文串行渲染并按皮肤 URL 缓存。
 */
export function renderSkinHeadAvatar(skinSource: string): Promise<string> {
  const cached = avatarCache.get(skinSource);
  if (cached) return Promise.resolve(cached);

  const task = renderQueue.then(async () => {
    const recheck = avatarCache.get(skinSource);
    if (recheck) return recheck;

    const viewer = getSharedViewer();
    if (viewer) {
      try {
        await viewer.loadSkin(skinSource, { model: "auto-detect" });
        viewer.render();
        const dataUrl = viewer.canvas.toDataURL("image/png");
        avatarCache.set(skinSource, dataUrl);
        return dataUrl;
      } catch {
        // 单张皮肤渲染异常时退回 2D 头像裁切
      }
    }

    const fallbackUrl = await renderFace2dFallback(skinSource);
    avatarCache.set(skinSource, fallbackUrl);
    return fallbackUrl;
  });

  renderQueue = task.then(
    () => undefined,
    () => undefined,
  );
  return task;
}
