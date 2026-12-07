import { useEffect, useMemo, useState } from "react";
import { getDefaultSkinUrl, pickDefaultSkinVariant } from "../utils/defaultSkin";
import {
  getCachedSkinHeadAvatar,
  isSkinTextureUrl,
  renderSkinHeadAvatar,
} from "../utils/skinAvatar";

interface SkinAvatarProps {
  /** 原始皮肤贴图（data URL 或图片地址）；为空或占位图时自动用内置 Steve/Alex 皮肤渲染 */
  skin?: string | null;
  /** 是否为后端回退占位图 */
  fallback?: boolean;
  /** 账号 ID 或玩家名，用于稳定决定默认皮肤（Steve / Alex） */
  seed?: string;
  className?: string;
  alt?: string;
}

/** 基于 `skinview3d` 渲染的玩家 3D 皮肤头像。 */
export default function SkinAvatar({
  skin,
  fallback = false,
  seed = "",
  className,
  alt = "",
}: SkinAvatarProps) {
  const skinSource = useMemo(() => {
    if (!fallback && isSkinTextureUrl(skin)) return skin;
    return getDefaultSkinUrl(pickDefaultSkinVariant(seed));
  }, [skin, fallback, seed]);

  const [rendered, setRendered] = useState<string>(() =>
    skinSource ? (getCachedSkinHeadAvatar(skinSource) ?? "") : "",
  );

  useEffect(() => {
    if (!skinSource) return;
    const hit = getCachedSkinHeadAvatar(skinSource);
    if (hit) {
      setRendered(hit);
      return;
    }
    let cancelled = false;
    void renderSkinHeadAvatar(skinSource)
      .then((url) => {
        if (!cancelled) setRendered(url);
      })
      .catch(() => {
        // 自定义皮肤加载失败时退回默认 Steve/Alex 皮肤再渲染一次
        const defaultUrl = getDefaultSkinUrl(pickDefaultSkinVariant(seed));
        if (!defaultUrl || defaultUrl === skinSource) return;
        return renderSkinHeadAvatar(defaultUrl).then((url) => {
          if (!cancelled) setRendered(url);
        });
      });
    return () => {
      cancelled = true;
    };
  }, [skinSource, seed]);

  if (!rendered) {
    return <span className={className} aria-hidden="true" />;
  }

  return <img className={className} src={rendered} alt={alt} draggable={false} />;
}
