import { useEffect, useMemo, useRef, useState } from "react";
import { SkinViewer, WalkingAnimation } from "skinview3d";
import closeIcon from "../assets/icons/ui/close.svg";
import pauseIcon from "../assets/icons/ui/pause.svg";
import playIcon from "../assets/icons/ui/play.svg";
import rotateIcon from "../assets/icons/ui/rotate.svg";
import rotateOffIcon from "../assets/icons/ui/rotate-off.svg";
import saveIcon from "../assets/icons/ui/save.svg";
import walkIcon from "../assets/icons/ui/walk.svg";
import { exportSkin } from "../api/commands/accounts";
import { pickSave } from "../api/commands/pathPicker";
import { useToast } from "../shell/toast";
import { getDefaultSkinUrl, pickDefaultSkinVariant } from "../utils/defaultSkin";
import { isSkinTextureUrl } from "../utils/skinAvatar";
import Modal from "./Modal";
import SvgIcon from "./SvgIcon";
import "./SkinPreviewModal.css";

interface SkinPreviewModalProps {
  title: string;
  playerName: string;
  skin?: string | null;
  cape?: string | null;
  fallback?: boolean;
  seed: string;
  loading?: boolean;
  /** 离线账号管理模式：提供更换与清除本地皮肤回调 */
  manageable?: boolean;
  onChooseSkin?: () => Promise<void> | void;
  onClearSkin?: () => Promise<void> | void;
  onClose: () => void;
}

function safeSkinFileName(playerName: string): string {
  const cleaned = (playerName || "skin").trim().replace(/[\\/:*?"<>|]/g, "_");
  return `${cleaned || "skin"}.png`;
}

/** 基于 `skinview3d` 的交互式 3D 皮肤查看 / 管理弹窗。 */
export default function SkinPreviewModal({
  title,
  playerName,
  skin,
  cape = null,
  fallback = false,
  seed,
  loading = false,
  manageable = false,
  onChooseSkin,
  onClearSkin,
  onClose,
}: SkinPreviewModalProps) {
  const { notify } = useToast();
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const viewerRef = useRef<SkinViewer | null>(null);
  const pausedRef = useRef(false);
  const [walking, setWalking] = useState(true);
  const [autoRotate, setAutoRotate] = useState(false);
  const [paused, setPaused] = useState(false);
  const [showCape, setShowCape] = useState(true);
  const [busy, setBusy] = useState(false);
  const [saving, setSaving] = useState(false);
  pausedRef.current = paused;

  const skinSource = useMemo(() => {
    if (!fallback && isSkinTextureUrl(skin)) return skin;
    return getDefaultSkinUrl(pickDefaultSkinVariant(seed));
  }, [skin, fallback, seed]);

  const capeSource = useMemo(
    () => (isSkinTextureUrl(cape) ? cape : null),
    [cape],
  );
  const hasCape = capeSource !== null;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;
    let viewer: SkinViewer | null = null;
    try {
      viewer = new SkinViewer({
        canvas,
        width: 440,
        height: 340,
        pixelRatio: Math.min(window.devicePixelRatio || 1, 2),
        enableControls: true,
        zoom: 0.86,
      });
      viewer.autoRotate = false;
      viewer.autoRotateSpeed = 0.6;
      viewer.controls.enableZoom = true;
      viewer.controls.enablePan = false;
      viewer.playerWrapper.rotation.y = 0.36;
      viewer.animation = new WalkingAnimation();
      viewerRef.current = viewer;
    } catch {
      viewerRef.current = null;
    }
    return () => {
      viewer?.dispose();
      viewerRef.current = null;
    };
  }, []);

  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed || !skinSource) return;
    void viewer.loadSkin(skinSource, { model: "auto-detect" }).catch(() => {
      const defaultUrl = getDefaultSkinUrl(pickDefaultSkinVariant(seed));
      if (defaultUrl && defaultUrl !== skinSource && !viewer.disposed) {
        void viewer.loadSkin(defaultUrl, { model: "auto-detect" });
      }
    });
  }, [skinSource, seed]);

  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed) return;
    if (capeSource && showCape) {
      void viewer.loadCape(capeSource).catch(() => {
        if (!viewer.disposed) viewer.resetCape();
      });
    } else {
      viewer.resetCape();
    }
  }, [capeSource, showCape]);

  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed) return;
    if (walking) {
      const animation = new WalkingAnimation();
      animation.paused = pausedRef.current;
      viewer.animation = animation;
    } else {
      viewer.animation = null;
    }
  }, [walking]);

  useEffect(() => {
    const viewer = viewerRef.current;
    if (!viewer || viewer.disposed) return;
    if (viewer.animation) {
      viewer.animation.paused = paused;
    }
    viewer.autoRotate = autoRotate && !paused;
  }, [autoRotate, paused]);

  const runAction = async (fn?: () => Promise<void> | void) => {
    if (!fn || busy) return;
    setBusy(true);
    try {
      await fn();
    } finally {
      setBusy(false);
    }
  };

  const saveSkinToLocal = async () => {
    if (saving || !skinSource) return;
    setSaving(true);
    const fileName = safeSkinFileName(playerName);
    try {
      const targetPath = await pickSave({
        title: "保存皮肤到本地",
        defaultPath: fileName,
        filters: [{ name: "PNG 图像", extensions: ["png"] }],
      });
      if (!targetPath) return;
      const message = await exportSkin(targetPath, skinSource);
      notify(message);
    } catch {
      try {
        const link = document.createElement("a");
        link.href = skinSource;
        link.download = fileName;
        document.body.appendChild(link);
        link.click();
        document.body.removeChild(link);
        notify("皮肤已保存到本地。");
      } catch {
        notify("保存皮肤失败，请稍后重试。");
      }
    } finally {
      setSaving(false);
    }
  };

  return (
    <Modal width={500} onClose={onClose} dismissOnOverlay>
      {(close) => (
        <div className="skin-modal">
          <div className="skin-modal-head">
            <h2 className="skin-modal-title">{title}</h2>
            <button
              type="button"
              className="skin-modal-close"
              aria-label="关闭"
              onClick={() => close()}
            >
              <SvgIcon src={closeIcon} />
            </button>
          </div>

          <div className="skin-modal-stage">
            <canvas ref={canvasRef} className="skin-modal-canvas" />
            {loading ? <div className="skin-modal-loading">正在加载皮肤…</div> : null}
          </div>

          <div className="skin-modal-toolbar">
            <div className="skin-modal-controls">
              <button
                type="button"
                className={`skin-modal-icon-btn${walking ? " is-active" : ""}`}
                aria-label="步行"
                aria-pressed={walking}
                data-tip={walking ? "关闭步行" : "步行"}
                onClick={() => setWalking((prev) => !prev)}
              >
                <SvgIcon src={walkIcon} />
              </button>
              <button
                type="button"
                className={`skin-modal-icon-btn${autoRotate ? " is-active" : ""}`}
                aria-label={autoRotate ? "停止旋转" : "启动旋转"}
                aria-pressed={autoRotate}
                data-tip={autoRotate ? "停止旋转" : "启动旋转"}
                onClick={() => setAutoRotate((prev) => !prev)}
              >
                <SvgIcon src={autoRotate ? rotateIcon : rotateOffIcon} />
              </button>
              <button
                type="button"
                className={`skin-modal-icon-btn${paused ? " is-active" : ""}`}
                aria-label={paused ? "继续" : "暂停"}
                aria-pressed={paused}
                data-tip={paused ? "继续" : "暂停"}
                onClick={() => setPaused((prev) => !prev)}
              >
                <SvgIcon src={paused ? playIcon : pauseIcon} />
              </button>
            </div>

            <div className="skin-modal-right">
              <div
                className={`skin-modal-cape${!hasCape ? " is-disabled" : ""}`}
                data-tip={hasCape ? "切换披风显示" : "当前账号未装备披风"}
              >
                <span className="skin-modal-cape-label">披风</span>
                <button
                  type="button"
                  role="switch"
                  aria-label="披风"
                  aria-checked={hasCape && showCape}
                  disabled={!hasCape}
                  className={`switch${hasCape && showCape ? " on" : ""}`}
                  onClick={() => setShowCape((prev) => !prev)}
                >
                  <span className="switch-thumb" />
                </button>
              </div>
              <button
                type="button"
                className="skin-modal-icon-btn"
                aria-label="保存到本地"
                data-tip="保存到本地"
                disabled={saving || loading}
                onClick={() => void saveSkinToLocal()}
              >
                <SvgIcon src={saveIcon} />
              </button>
            </div>
          </div>

          {manageable ? (
            <div className="skin-modal-manage">
              <button
                type="button"
                className="btn primary"
                disabled={busy || loading}
                onClick={() => void runAction(onChooseSkin)}
              >
                选择本地皮肤
              </button>
              <button
                type="button"
                className="btn ghost"
                disabled={busy || loading || fallback}
                onClick={() => void runAction(onClearSkin)}
              >
                恢复默认
              </button>
            </div>
          ) : null}
        </div>
      )}
    </Modal>
  );
}
