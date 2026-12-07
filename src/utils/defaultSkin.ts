/**
 * 生成内置的 64×64 Minecraft 默认皮肤贴图（Steve / Alex），
 * 供 `skinview3d` 在账号尚未配置自定义皮肤时渲染标准的 3D 玩家头像。
 */

export type DefaultSkinVariant = "steve" | "alex";

const cachedSkinUrls: Partial<Record<DefaultSkinVariant, string>> = {};

/** 按账号 ID 或玩家名稳定选择默认皮肤变体（类似 Minecraft 按 UUID 奇偶分配 Steve / Alex）。 */
export function pickDefaultSkinVariant(seed: string): DefaultSkinVariant {
  let hash = 0;
  for (let i = 0; i < seed.length; i += 1) {
    hash = (hash * 31 + seed.charCodeAt(i)) | 0;
  }
  return (hash & 1) === 0 ? "steve" : "alex";
}

function fillGrid(
  ctx: CanvasRenderingContext2D,
  ox: number,
  oy: number,
  rows: readonly string[],
  palette: Record<string, string>,
): void {
  for (let y = 0; y < rows.length; y += 1) {
    const row = rows[y];
    for (let x = 0; x < row.length; x += 1) {
      const color = palette[row[x]];
      if (!color) continue;
      ctx.fillStyle = color;
      ctx.fillRect(ox + x, oy + y, 1, 1);
    }
  }
}

function drawSteveSkin(ctx: CanvasRenderingContext2D): void {
  const P: Record<string, string> = {
    h: "#2b1d12", // 深棕头发
    H: "#3b2718", // 头发高光
    s: "#c69674", // 肤色
    S: "#b98664", // 肤色阴影
    w: "#ffffff", // 眼白
    e: "#4f3fa8", // 紫蓝瞳孔
    n: "#9b6b4f", // 鼻子
    b: "#4c2c1b", // 胡须/嘴部
    t: "#00a8a8", // 经典青色上衣
    p: "#3b4799", // 经典蓝色裤子
  };

  // 头部顶面 (8, 0) & 背面 (24, 8)
  ctx.fillStyle = P.h;
  ctx.fillRect(8, 0, 8, 8);
  ctx.fillRect(24, 8, 8, 8);
  ctx.fillStyle = P.H;
  ctx.fillRect(9, 1, 6, 5);
  ctx.fillRect(25, 9, 6, 4);
  ctx.fillStyle = P.s;
  ctx.fillRect(24, 14, 8, 2);

  // 头部底面 (16, 0)
  ctx.fillStyle = P.S;
  ctx.fillRect(16, 0, 8, 8);

  // 头部正面 (8, 8)
  fillGrid(
    ctx,
    8,
    8,
    [
      "hHHhhHHh",
      "hhHHHHhh",
      "hssssssh",
      "ssssssss",
      "sweSSews",
      "sssSSsss",
      "ssbnnbss",
      "ssbbbbss",
    ],
    P,
  );

  // 头部左侧 (16, 8) & 右侧 (0, 8)
  const side = [
    "hHHhhHHh",
    "hHHHHHHh",
    "hhHhhsss",
    "hhssssss",
    "hsssssss",
    "ssssssss",
    "ssssssSS",
    "ssssssSS",
  ];
  fillGrid(ctx, 0, 8, side, P);
  fillGrid(
    ctx,
    16,
    8,
    side.map((row) => [...row].reverse().join("")),
    P,
  );

  // 躯干与四肢基础色（即使仅显示头部，也保持贴图完整合规）
  ctx.fillStyle = P.t;
  ctx.fillRect(16, 16, 24, 16);
  ctx.fillRect(40, 16, 16, 16);
  ctx.fillRect(32, 48, 16, 16);
  ctx.fillStyle = P.p;
  ctx.fillRect(0, 16, 16, 16);
  ctx.fillRect(16, 48, 16, 16);
}

function drawAlexSkin(ctx: CanvasRenderingContext2D): void {
  const P: Record<string, string> = {
    h: "#c76827", // 姜橘色头发
    H: "#df8139", // 头发亮部
    d: "#9e4c19", // 头发暗部
    s: "#f0c6a4", // 偏白肤色
    S: "#e2b38f", // 肤色阴影
    w: "#ffffff", // 眼白
    e: "#4c8a3b", // 绿瞳
    m: "#cf8b77", // 唇色
    t: "#598c3a", // 绿色上衣
    p: "#4c4338", // 棕色裤子
  };

  // 头部顶面 (8, 0) & 背面 (24, 8)
  ctx.fillStyle = P.h;
  ctx.fillRect(8, 0, 8, 8);
  ctx.fillRect(24, 8, 8, 8);
  ctx.fillStyle = P.H;
  ctx.fillRect(9, 1, 6, 5);
  ctx.fillRect(25, 9, 6, 5);
  ctx.fillStyle = P.d;
  ctx.fillRect(24, 14, 8, 2);

  // 头部底面 (16, 0)
  ctx.fillStyle = P.S;
  ctx.fillRect(16, 0, 8, 8);

  // 头部正面 (8, 8)
  fillGrid(
    ctx,
    8,
    8,
    [
      "hHHhhHHh",
      "HHHhhHhd",
      "HHhssssd",
      "Hssssssd",
      "sweSSews",
      "ssssssss",
      "sssmmsss",
      "ssssssss",
    ],
    P,
  );

  // 头部左右侧面 (0, 8) & (16, 8)
  const leftSide = [
    "hHHhhHHh",
    "hHHHHHHh",
    "hhHHHHdd",
    "hhhHhhss",
    "hhHhhsss",
    "hhssssss",
    "hsssssss",
    "hsssssss",
  ];
  fillGrid(ctx, 0, 8, leftSide, P);
  fillGrid(
    ctx,
    16,
    8,
    leftSide.map((row) => [...row].reverse().join("")),
    P,
  );

  // 外层刘海点缀 (40, 8) 让 3D 渲染呈现经典层次感
  fillGrid(
    ctx,
    40,
    8,
    [
      "........",
      "..HHh...",
      ".H......",
      "........",
      "........",
      "........",
      "........",
      "........",
    ],
    P,
  );

  // 躯干与四肢基础色
  ctx.fillStyle = P.t;
  ctx.fillRect(16, 16, 24, 16);
  ctx.fillRect(40, 16, 16, 16);
  ctx.fillRect(32, 48, 16, 16);
  ctx.fillStyle = P.p;
  ctx.fillRect(0, 16, 16, 16);
  ctx.fillRect(16, 48, 16, 16);
}

/** 返回内置 64×64 默认皮肤的 PNG data URL（同会话内只生成一次）。 */
export function getDefaultSkinUrl(variant: DefaultSkinVariant = "steve"): string {
  const existing = cachedSkinUrls[variant];
  if (existing) return existing;

  const canvas = document.createElement("canvas");
  canvas.width = 64;
  canvas.height = 64;
  const ctx = canvas.getContext("2d");
  if (!ctx) return "";

  ctx.clearRect(0, 0, 64, 64);
  if (variant === "alex") {
    drawAlexSkin(ctx);
  } else {
    drawSteveSkin(ctx);
  }

  const url = canvas.toDataURL("image/png");
  cachedSkinUrls[variant] = url;
  return url;
}
