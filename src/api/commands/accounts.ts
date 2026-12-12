import type { CommandArgs, ThirdPartySourceInput } from "@mcugl/frontpack-sdk";
import { call } from "../invoke";
import type {
  AvatarInfo,
  LoginSessionInfo,
  LoginSourceInfo,
  SavedInfo,
} from "../../types/launcher";

/** 读取当前或指定账号头像（data URL）与展示标签；`refresh = true` 时强制绕过缓存重新拉取。 */
export const readAvatar = (options?: { accountId?: string; refresh?: boolean }) =>
  call<AvatarInfo>("read_avatar", options);

/** 读取当前或指定账号的披风图片地址。 */
export const readCape = (accountId?: string, refresh?: boolean) =>
  call<string | null>("read_cape", { accountId, refresh });

/** 将皮肤 PNG data URL 保存到用户指定的本地路径。 */
export const exportSkin = (path: string, dataUrl: string) =>
  call<string>("export_skin", { path, dataUrl });

/** 创建登录会话；凭据仅传给后端认证适配器。 */
export const startLogin = (provider: "microsoft" | "mua", account?: string, password?: string) =>
  call<LoginSessionInfo>("start_login", { provider, account, password });

/** 查询登录会话的当前阶段。 */
export const startThirdPartyLogin = (source: ThirdPartySourceInput, account?: string, password?: string) =>
  call<LoginSessionInfo>("start_third_party_login", { source, account, password });

export const listLoginSources = () =>
  call<LoginSourceInfo[]>("list_login_sources");

export const addLoginSource = (args: CommandArgs<"add_login_source">) =>
  call<LoginSourceInfo>("add_login_source", args);

export const updateLoginSource = (args: CommandArgs<"update_login_source">) =>
  call<LoginSourceInfo>("update_login_source", args);

export const removeLoginSource = (id: string) =>
  call<SavedInfo>("remove_login_source", { id });

export const getLoginSession = (authSessionId: string) =>
  call<LoginSessionInfo>("get_login_session", { authSessionId });

/** 为等待角色选择的登录会话选择角色。 */
export const selectLoginProfile = (authSessionId: string, profileId?: string) =>
  call<LoginSessionInfo>("select_login_profile", { authSessionId, profileId });

/** 取消登录会话。 */
export const cancelLogin = (authSessionId: string) =>
  call<LoginSessionInfo>("cancel_login", { authSessionId });

/** 新建并选中一个离线账号。 */
export const addOfflineAccount = (player: string) =>
  call<SavedInfo>("add_offline_account", { player });

/** 按稳定 ID 切换当前账号。 */
export const selectAccount = (accountId: string) => call<SavedInfo>("select_account", { accountId });

/** 按稳定 ID 移除本机保存的账号。 */
export const forgetAccount = (accountId: string) => call<SavedInfo>("forget_account", { accountId });

/** 设置离线皮肤；`path` 为空字符串表示清除。 */
export const setOfflineSkin = (path: string) => call<AvatarInfo>("set_offline_skin", { path });
