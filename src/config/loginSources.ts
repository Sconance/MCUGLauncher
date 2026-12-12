import type { ThirdPartySourceInput } from "@mcugl/frontpack-sdk";

export type LoginSource = ThirdPartySourceInput & { id: string };

export const LOGIN_SOURCES: readonly [LoginSource, ...LoginSource[]] = [
  { id: "mua", name: "MUA", apiUrl: "https://skin.mualliance.ltd/api/yggdrasil", authType: "yggdrasil" },
  { id: "littleskin", name: "LittleSkin", apiUrl: "https://littleskin.cn/api/yggdrasil", authType: "yggdrasil" },
];
