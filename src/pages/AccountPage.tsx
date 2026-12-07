import { useEffect, useRef, useState } from "react";
import navAccount from "../assets/icons/nav/nav-account.svg";
import navMicrosoft from "../assets/icons/nav/nav-microsoft.svg";
import navMua from "../assets/icons/nav/nav-mua.svg";
import navOffline from "../assets/icons/nav/nav-offline.svg";
import closeIcon from "../assets/icons/ui/close.svg";
import copyIcon from "../assets/icons/ui/copy.svg";
import eyeIcon from "../assets/icons/ui/eye.svg";
import refreshIcon from "../assets/icons/ui/refresh.svg";
import shirtIcon from "../assets/icons/ui/shirt.svg";
import trashIcon from "../assets/icons/ui/trash.svg";
import * as accounts from "../api/commands/accounts";
import { pickFile } from "../api/commands/pathPicker";
import { openExternalUrl } from "../api/shellBridge";
import { AppInput } from "../components/AppInput";
import Modal from "../components/Modal";
import SkinAvatar from "../components/SkinAvatar";
import SkinPreviewModal from "../components/SkinPreviewModal";
import SplitPage from "../components/SplitPage";
import SvgIcon from "../components/SvgIcon";
import type { NavItem } from "../components/SectionNav";
import { useToast } from "../shell/toast";
import { useLauncher } from "../state/launcher";
import type { AccountInfo, AvatarInfo, LoginSessionInfo } from "../types/launcher";
import { resolveAccountUuid } from "../utils/playerUuid";
import {
  getAllCachedAccountAvatars,
  loadAccountAvatar,
  setCachedAccountAvatar,
} from "../utils/accountAvatarCache";
import "./AccountPage.css";

type AccountSource = "all" | "microsoft" | "offline" | "mua";
type AddAccountTab = "offline" | "microsoft" | "mua";
type AccountView = "grid" | "list";
type MicrosoftAttempt = { sessionId?: string };
type DeviceCode = Extract<LoginSessionInfo, { state: "awaitingAuthorization" }>;

const SOURCES: { key: AccountSource; label: string; icon: string }[] = [
  { key: "all", label: "全部来源", icon: navAccount },
  { key: "offline", label: "离线模式", icon: navOffline },
  { key: "microsoft", label: "微软账户", icon: navMicrosoft },
  { key: "mua", label: "MUA 账户", icon: navMua },
];

const ADD_TABS: { key: AddAccountTab; label: string; icon: string }[] = [
  { key: "offline", label: "离线模式", icon: navOffline },
  { key: "microsoft", label: "微软账户", icon: navMicrosoft },
  { key: "mua", label: "MUA 账户", icon: navMua },
];

const NAV_GROUPS: NavItem[][] = [
  SOURCES.map(({ key, label, icon }) => ({ key, label, icon })),
];

function isAccountSource(value: string): value is AccountSource {
  return SOURCES.some((source) => source.key === value);
}

function sourceLabel(source: AccountSource): string {
  return SOURCES.find((item) => item.key === source)?.label ?? "全部来源";
}

function modeLabel(mode: string): string {
  if (mode === "microsoft") return "正版账号 · 在线验证";
  if (mode === "mua") return "MUA 账号 · 外置登录";
  return "离线账号 · 本地启动";
}

function errorText(error: unknown): string {
  return error instanceof Error ? error.message : String(error);
}

/** 账户页：左侧按来源筛选，右侧以网格/列表管理本机保存的账号。 */
export default function AccountPage() {
  const { overview, accounts: accountList, avatar, refreshState, refreshAvatar } = useLauncher();
  const { notify } = useToast();
  const [source, setSource] = useState<AccountSource>("all");
  const [view, setView] = useState<AccountView>("grid");
  const [modalStatus, setModalStatus] = useState("");
  const [addOpen, setAddOpen] = useState(false);
  const [addTab, setAddTab] = useState<AddAccountTab>("offline");
  const [offlinePlayer, setOfflinePlayer] = useState("");
  const [offlineBusy, setOfflineBusy] = useState(false);
  const [muaAccount, setMuaAccount] = useState("");
  const [muaPassword, setMuaPassword] = useState("");
  const [deviceCode, setDeviceCode] = useState<DeviceCode | null>(null);
  const [microsoftBusy, setMicrosoftBusy] = useState(false);
  const [refreshingId, setRefreshingId] = useState<string | null>(null);
  const [accountAvatars, setAccountAvatars] = useState<Record<string, AvatarInfo>>(() =>
    getAllCachedAccountAvatars(),
  );
  const [deleteTarget, setDeleteTarget] = useState<AccountInfo | null>(null);
  const [deleting, setDeleting] = useState(false);
  const [skinModal, setSkinModal] = useState<{
    account: AccountInfo;
    avatar: AvatarInfo | null;
    cape: string | null;
    loading: boolean;
  } | null>(null);
  const attempt = useRef<MicrosoftAttempt | null>(null);

  const storeAccountAvatar = (accountId: string, info: AvatarInfo) => {
    setCachedAccountAvatar(accountId, info);
    setAccountAvatars((previous) =>
      previous[accountId]?.image === info.image && previous[accountId]?.fallback === info.fallback
        ? previous
        : { ...previous, [accountId]: info },
    );
  };

  useEffect(() => () => {
    const sessionId = attempt.current?.sessionId;
    attempt.current = null;
    if (sessionId) void accounts.cancelLogin(sessionId).catch(() => {});
  }, []);

  // 将当前激活账号的头像同步写入共享缓存，切走当前账号时不会丢失其皮肤。
  useEffect(() => {
    if (!overview || !accountList || !avatar) return;
    const active = accountList.find((account) => account.id === overview.activeAccountId);
    if (!active) return;
    if (avatar.account !== active.kind || avatar.player !== active.player) return;
    setCachedAccountAvatar(active.id, avatar);
    setAccountAvatars((previous) =>
      previous[active.id]?.image === avatar.image && previous[active.id]?.fallback === avatar.fallback
        ? previous
        : { ...previous, [active.id]: avatar },
    );
  }, [overview, accountList, avatar]);

  // 自动从后端缓存读取尚未缓存头像的账号（包括非当前激活的微软/离线账号）。
  useEffect(() => {
    if (!accountList || accountList.length === 0) return;
    let cancelled = false;
    for (const account of accountList) {
      void loadAccountAvatar(account.id)
        .then((info) => {
          if (!cancelled) {
            setAccountAvatars((previous) =>
              previous[account.id]?.image === info.image && previous[account.id]?.fallback === info.fallback
                ? previous
                : { ...previous, [account.id]: info },
            );
          }
        })
        .catch(() => {});
    }
    return () => {
      cancelled = true;
    };
  }, [accountList]);


  if (!overview || !accountList) {
    return (
      <div className="subpage">
        <div className="empty">正在读取账号…</div>
      </div>
    );
  }

  const activeAccount = accountList.find((account) => account.id === overview.activeAccountId) ?? null;

  const openAdd = () => {
    setModalStatus("");
    setOfflinePlayer("");
    setAddTab(source === "all" ? "offline" : source);
    setAddOpen(true);
  };

  const selectAccount = async (account: AccountInfo): Promise<boolean> => {
    notify(`正在切换到 ${account.player || "该账号"}…`);
    try {
      const result = await accounts.selectAccount(account.id);
      await Promise.all([refreshState(), refreshAvatar()]);
      notify(result.message);
      return true;
    } catch (error) {
      notify(errorText(error));
      return false;
    }
  };

  const forget = async (account: AccountInfo): Promise<boolean> => {
    notify(`正在移除 ${account.player || "该账号"}…`);
    try {
      const result = await accounts.forgetAccount(account.id);
      await Promise.all([refreshState(), refreshAvatar()]);
      notify(result.message);
      return true;
    } catch (error) {
      notify(errorText(error));
      return false;
    }
  };

  const confirmDeleteAccount = async (close: () => void) => {
    if (!deleteTarget || deleting) return;
    setDeleting(true);
    try {
      const removed = await forget(deleteTarget);
      if (removed) close();
    } finally {
      setDeleting(false);
    }
  };

  const closeAdd = () => {
    const sessionId = attempt.current?.sessionId;
    attempt.current = null;
    setAddOpen(false);
    setDeviceCode(null);
    setMicrosoftBusy(false);
    if (sessionId) {
      void accounts.cancelLogin(sessionId).then(async (session) => {
        if (session.state === "cancelled") notify("微软登录已取消。");
        if (session.state === "succeeded") await refreshState();
      }).catch((error: unknown) => notify(errorText(error)));
    }
  };

  const loginMicrosoft = async (close: () => void) => {
    if (attempt.current) return;
    const current: MicrosoftAttempt = {};
    attempt.current = current;
    setMicrosoftBusy(true);
    setModalStatus("正在向微软申请设备码…");
    try {
      let session = await accounts.startLogin("microsoft");
      const sessionId = session.authSessionId;
      if (attempt.current !== current) {
        await accounts.cancelLogin(sessionId);
        return;
      }
      current.sessionId = sessionId;
      if (session.state === "awaitingAuthorization") {
        setDeviceCode(session);
        setModalStatus("正在等待浏览器授权…");
      }
      while (session.state === "awaitingAuthorization" || session.state === "awaitingProfile") {
        await new Promise<void>((resolve) => window.setTimeout(resolve, 3000));
        if (attempt.current !== current) return;
        session = await accounts.getLoginSession(sessionId);
        if (attempt.current !== current) return;
      }

      current.sessionId = undefined;
      setDeviceCode(null);
      switch (session.state) {
        case "succeeded":
          try {
            await accounts.selectAccount(session.accountId);
          } finally {
            await Promise.all([refreshState(), refreshAvatar()]);
          }
          if (attempt.current !== current) return;
          setSource("microsoft");
          notify("微软账号已添加并选中。");
          close();
          break;
        case "failed":
          setModalStatus(session.error.message);
          break;
        case "cancelled":
          setModalStatus("微软登录已取消。");
          break;
        case "expired":
          setModalStatus("微软设备码已过期，请重新登录。");
          break;
      }
    } catch (error) {
      if (attempt.current !== current) return;
      if (current.sessionId) void accounts.cancelLogin(current.sessionId).catch(() => {});
      setDeviceCode(null);
      setModalStatus(errorText(error));
    } finally {
      if (attempt.current === current) {
        attempt.current = null;
        setMicrosoftBusy(false);
      }
    }
  };

  const loginMua = async (close: () => void) => {
    if (muaAccount.trim().length === 0 || muaPassword.length === 0) {
      setModalStatus("请填写 MUA 账号和密码。");
      return;
    }
    setModalStatus("正在登录 MUA…");
    try {
      await accounts.startLogin("mua", muaAccount.trim(), muaPassword);
      notify("登录会话已创建。");
      setSource("mua");
      close();
    } catch (error) {
      setModalStatus(errorText(error));
    }
  };

  const createOfflineAccount = async (close: () => void) => {
    const trimmed = offlinePlayer.trim();
    if (trimmed.length === 0) {
      setModalStatus("请输入账户名。");
      return;
    }
    if (offlineBusy) return;
    setOfflineBusy(true);
    setModalStatus("正在创建离线账号…");
    try {
      const result = await accounts.addOfflineAccount(trimmed);
      await Promise.all([refreshState(), refreshAvatar()]);
      setSource("offline");
      notify(result.message);
      close();
    } catch (error) {
      setModalStatus(errorText(error));
    } finally {
      setOfflineBusy(false);
    }
  };

  const chooseSkin = async () => {
    try {
      const path = await pickFile({ title: "选择本地 PNG 皮肤" });
      if (path) await applySkin(path);
    } catch (error) {
      notify(errorText(error));
    }
  };

  const applySkin = async (path: string) => {
    notify("正在应用本地皮肤…");
    try {
      const updated = await accounts.setOfflineSkin(path);
      await refreshAvatar();
      setSkinModal((previous) =>
        previous && previous.account.kind === "offline"
          ? { ...previous, avatar: updated, loading: false }
          : previous,
      );
      setAccountAvatars((previous) => {
        const next = { ...previous };
        for (const item of accountList) {
          if (item.kind === "offline") {
            setCachedAccountAvatar(item.id, updated);
            next[item.id] = updated;
          }
        }
        return next;
      });
      notify(path.length === 0 ? "已恢复默认皮肤。" : "已应用本地皮肤。");
    } catch (error) {
      notify(errorText(error));
    }
  };

  const copyUuid = async (account: AccountInfo) => {
    const uuid = resolveAccountUuid(account);
    if (!uuid) {
      notify("当前账号没有可复制的 UUID。");
      return;
    }
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(uuid);
      } else {
        const textarea = document.createElement("textarea");
        textarea.value = uuid;
        textarea.style.position = "fixed";
        textarea.style.opacity = "0";
        document.body.appendChild(textarea);
        textarea.select();
        document.execCommand("copy");
        document.body.removeChild(textarea);
      }
      notify(`已复制 UUID：${uuid}`);
    } catch {
      notify("无法写入剪贴板，请稍后重试。");
    }
  };

  const refreshAccountSkin = async (account: AccountInfo) => {
    if (refreshingId) return;
    setRefreshingId(account.id);
    try {
      const updated = await accounts.readAvatar({ accountId: account.id, refresh: true });
      const updatedCape =
        account.kind === "microsoft"
          ? await accounts.readCape({ accountId: account.id }).catch(() => null)
          : null;
      storeAccountAvatar(account.id, updated);
      if (account.id === activeAccount?.id) {
        await refreshAvatar();
      }
      setSkinModal((previous) =>
        previous && previous.account.id === account.id
          ? { ...previous, avatar: updated, cape: updatedCape, loading: false }
          : previous,
      );
      notify(updated.fallback ? "未获取到自定义皮肤，已使用默认皮肤。" : "已刷新账户皮肤。");
    } catch (error) {
      notify(errorText(error));
    } finally {
      setRefreshingId(null);
    }
  };

  const openSkinModal = async (account: AccountInfo) => {
    const initial =
      accountAvatars[account.id] ?? (account.id === activeAccount?.id ? avatar : null);
    setSkinModal({ account, avatar: initial, cape: null, loading: !initial });
    try {
      const [latest, cape] = await Promise.all([
        accounts.readAvatar({ accountId: account.id }),
        account.kind === "microsoft"
          ? accounts.readCape({ accountId: account.id }).catch(() => null)
          : Promise.resolve(null),
      ]);
      storeAccountAvatar(account.id, latest);
      setSkinModal((previous) =>
        previous && previous.account.id === account.id
          ? { ...previous, avatar: latest, cape, loading: false }
          : previous,
      );
    } catch {
      setSkinModal((previous) =>
        previous && previous.account.id === account.id
          ? { ...previous, loading: false }
          : previous,
      );
    }
  };

  const currentSource = source;

  return (
    <>
      <SplitPage
        title="账户"
        navLabel="账户来源"
        groups={NAV_GROUPS}
        active={source}
        onSelect={(key) => {
          if (isAccountSource(key)) setSource(key);
        }}
        contentClassName="account-scroll"
      >
        {(shown) => {
          const shownSource = isAccountSource(shown) ? shown : currentSource;
          const list = accountList.filter((account) => shownSource === "all" || account.kind === shownSource);
          const empty = shownSource === "all" ? "还没有保存的账号。" : "这个分类下还没有账号。";
          return (
            <div className="account-page">
              <header className="account-head">
                <div className="account-head-copy">
                  <h2 className="h2">{sourceLabel(shownSource)}</h2>
                  <span className="muted">{list.length} 个账号</span>
                </div>
                <div className="account-head-actions">
                  <div className="account-view-toggle" role="group" aria-label="显示方式">
                    <button
                      type="button"
                      className={view === "grid" ? "is-active" : ""}
                      aria-pressed={view === "grid"}
                      onClick={() => setView("grid")}
                    >
                      网格
                    </button>
                    <button
                      type="button"
                      className={view === "list" ? "is-active" : ""}
                      aria-pressed={view === "list"}
                      onClick={() => setView("list")}
                    >
                      列表
                    </button>
                  </div>
                  <button type="button" className="btn primary" onClick={openAdd}>
                    + 添加账号
                  </button>
                </div>
              </header>

              {list.length === 0 ? (
                <div className="empty account-empty">
                  <span>{empty}</span>
                  <button type="button" className="btn ghost" onClick={openAdd}>
                    添加账号
                  </button>
                </div>
              ) : (
                <div className={`account-list is-${view}`}>
                  {list.map((account) => {
                    const isActive = account.id === activeAccount?.id;
                    const cardAvatar = accountAvatars[account.id] ?? (isActive ? avatar : null);
                    const isRefreshing = refreshingId === account.id;
                    return (
                      <article
                        key={account.id}
                        role="button"
                        tabIndex={0}
                        aria-pressed={isActive}
                        className={`card account-card${isActive ? " is-active" : ""}`}
                        onClick={() => {
                          if (!isActive) void selectAccount(account);
                        }}
                        onKeyDown={(event) => {
                          if (event.target !== event.currentTarget) return;
                          if (event.key === "Enter" || event.key === " ") {
                            event.preventDefault();
                            if (!isActive) void selectAccount(account);
                          }
                        }}
                      >
                        <div className="account-card-top">
                          <SkinAvatar
                            className="account-card-avatar"
                            skin={cardAvatar?.image}
                            fallback={cardAvatar ? cardAvatar.fallback : true}
                            seed={account.id || account.player}
                          />
                          {isActive ? <span className="account-card-current">当前</span> : null}
                        </div>
                        <div className="account-card-info">
                          <span className="account-card-name">{account.player || "未命名"}</span>
                          <span className="muted">{modeLabel(account.kind)}</span>
                        </div>
                        <div className="account-card-actions" onClick={(event) => event.stopPropagation()}>
                          <div className="account-card-icon-actions">
                            {account.kind === "microsoft" ? (
                              <>
                                <button
                                  type="button"
                                  className={`account-icon-btn${isRefreshing ? " is-spinning" : ""}`}
                                  data-tip="刷新皮肤"
                                  aria-label="刷新皮肤"
                                  disabled={refreshingId !== null}
                                  onClick={() => void refreshAccountSkin(account)}
                                >
                                  <SvgIcon src={refreshIcon} />
                                </button>
                                <button
                                  type="button"
                                  className="account-icon-btn"
                                  data-tip="复制 UUID"
                                  aria-label="复制 UUID"
                                  onClick={() => void copyUuid(account)}
                                >
                                  <SvgIcon src={copyIcon} />
                                </button>
                                <button
                                  type="button"
                                  className="account-icon-btn"
                                  data-tip="查看皮肤"
                                  aria-label="查看皮肤"
                                  onClick={() => void openSkinModal(account)}
                                >
                                  <SvgIcon src={eyeIcon} />
                                </button>
                              </>
                            ) : null}
                            {account.kind === "offline" ? (
                              <>
                                <button
                                  type="button"
                                  className="account-icon-btn"
                                  data-tip="复制 UUID"
                                  aria-label="复制 UUID"
                                  onClick={() => void copyUuid(account)}
                                >
                                  <SvgIcon src={copyIcon} />
                                </button>
                                <button
                                  type="button"
                                  className="account-icon-btn"
                                  data-tip="管理皮肤"
                                  aria-label="管理皮肤"
                                  onClick={() => void openSkinModal(account)}
                                >
                                  <SvgIcon src={shirtIcon} />
                                </button>
                              </>
                            ) : null}
                            <button
                              type="button"
                              className="account-icon-btn is-danger"
                              data-tip="删除账号"
                              aria-label="删除账号"
                              onClick={() => setDeleteTarget(account)}
                            >
                              <SvgIcon src={trashIcon} />
                            </button>
                          </div>
                        </div>
                      </article>
                    );
                  })}
                </div>
              )}
            </div>
          );
        }}
      </SplitPage>

      {addOpen ? (
        <Modal width={460} onClose={closeAdd}>
          {(close) => (
            <div className="account-add-modal">
              <div className="account-add-head">
                <h2 className="account-add-heading">{deviceCode ? "微软设备码登录" : "添加账号"}</h2>
                <button
                  type="button"
                  className="account-add-close"
                  aria-label="关闭"
                  onClick={() => close()}
                >
                  <SvgIcon src={closeIcon} />
                </button>
              </div>

              {deviceCode ? (
                <section className="account-add-panel">
                  <p className="muted">在浏览器中输入设备码并完成授权，然后返回启动器。</p>
                  <p className="account-add-code">
                    <strong><code>{deviceCode.userCode}</code></strong>
                  </p>
                  <div className="account-add-actions">
                    <button
                      type="button"
                      className="btn ghost"
                      onClick={() => {
                        void Promise.resolve()
                          .then(() => navigator.clipboard.writeText(deviceCode.userCode))
                          .then(() => notify("设备码已复制。"))
                          .catch(() => notify("无法复制设备码，请手动选择并复制。"));
                      }}
                    >
                      复制设备码
                    </button>
                    <button
                      type="button"
                      className="btn primary"
                      onClick={() => {
                        void openExternalUrl(deviceCode.authorizationUrl)
                          .then((opened) => {
                            if (!opened) notify("无法打开微软登录页。");
                          })
                          .catch((error: unknown) => notify(errorText(error)));
                      }}
                    >
                      打开浏览器
                    </button>
                  </div>
                </section>
              ) : (
                <div className="account-add-form">
                  <div className="account-add-field">
                    <span className="account-add-label">账号类型</span>
                    <div className="account-add-tabs" role="tablist" aria-label="账号类型">
                      {ADD_TABS.map((tab) => (
                        <button
                          key={tab.key}
                          type="button"
                          role="tab"
                          aria-selected={addTab === tab.key}
                          className={`account-add-tab${addTab === tab.key ? " is-active" : ""}`}
                          disabled={microsoftBusy}
                          onClick={() => {
                            setAddTab(tab.key);
                            setModalStatus("");
                          }}
                        >
                          <SvgIcon src={tab.icon} />
                          <span>{tab.label}</span>
                        </button>
                      ))}
                    </div>
                  </div>

                  {addTab === "offline" ? (
                    <section className="account-add-panel" role="tabpanel">
                      <div className="account-add-field">
                        <label className="account-add-label" htmlFor="offline-account-name">
                          账户名 <span className="account-add-required">*</span>
                        </label>
                        <AppInput
                          id="offline-account-name"
                          placeholder="请输入账户名"
                          value={offlinePlayer}
                          maxLength={32}
                          autoFocus
                          onChange={(event) => setOfflinePlayer(event.target.value)}
                          onKeyDown={(event) => {
                            if (event.key === "Enter") {
                              event.preventDefault();
                              void createOfflineAccount(close);
                            }
                          }}
                        />
                      </div>
                      <p className="muted">离线账号不依赖网络，仅用于本地单人或离线模式服务器。</p>
                      <div className="account-add-actions">
                        <button
                          type="button"
                          className="btn primary"
                          disabled={microsoftBusy || offlineBusy}
                          onClick={() => void createOfflineAccount(close)}
                        >
                          {offlineBusy ? "正在创建…" : "添加离线账号"}
                        </button>
                      </div>
                    </section>
                  ) : null}

                  {addTab === "microsoft" ? (
                    <section className="account-add-panel" role="tabpanel">
                      <p className="muted">在浏览器中完成微软登录，返回后账号会出现在列表中。</p>
                      <div className="account-add-actions">
                        <button
                          type="button"
                          className="btn primary"
                          disabled={microsoftBusy}
                          onClick={() => void loginMicrosoft(close)}
                        >
                          {microsoftBusy ? "正在申请设备码…" : "登录微软账号"}
                        </button>
                      </div>
                    </section>
                  ) : null}

                  {addTab === "mua" ? (
                    <section className="account-add-panel" role="tabpanel">
                      <p className="muted">使用外置登录账号；存在多个角色时会显示角色选择。</p>
                      <AppInput
                        placeholder="MUA 账号"
                        value={muaAccount}
                        onChange={(event) => setMuaAccount(event.target.value)}
                      />
                      <AppInput
                        type="password"
                        placeholder="密码"
                        value={muaPassword}
                        onChange={(event) => setMuaPassword(event.target.value)}
                      />
                      <div className="account-add-actions">
                        <button
                          type="button"
                          className="btn primary"
                          disabled={microsoftBusy}
                          onClick={() => void loginMua(close)}
                        >
                          登录 MUA
                        </button>
                      </div>
                    </section>
                  ) : null}
                </div>
              )}

              {modalStatus ? <p className="status">{modalStatus}</p> : null}
            </div>
          )}
        </Modal>
      ) : null}

      {deleteTarget ? (
        <Modal
          title="删除账号"
          width={380}
          onClose={() => {
            if (!deleting) setDeleteTarget(null);
          }}
          footer={(close) => (
            <>
              <button
                type="button"
                className="btn ghost"
                disabled={deleting}
                onClick={() => close()}
              >
                取消
              </button>
              <button
                type="button"
                className="btn account-delete-confirm"
                disabled={deleting}
                onClick={() => void confirmDeleteAccount(close)}
              >
                {deleting ? "删除中…" : "确认删除"}
              </button>
            </>
          )}
        >
          <p className="account-delete-copy">
            {deleteTarget.kind === "offline"
              ? `确定要删除离线账号「${deleteTarget.player || "未命名"}」吗？之后仍可在「添加账号」中重新新建。`
              : `确定要删除账号「${deleteTarget.player || "未命名"}」吗？删除后将从本机移除该账号的登录信息。`}
          </p>
        </Modal>
      ) : null}

      {skinModal ? (
        <SkinPreviewModal
          title={skinModal.account.kind === "offline" ? "管理皮肤" : "查看皮肤"}
          playerName={skinModal.account.player || "未命名"}
          skin={skinModal.avatar?.image}
          cape={skinModal.cape}
          fallback={skinModal.avatar ? skinModal.avatar.fallback : true}
          seed={skinModal.account.id || skinModal.account.player}
          loading={skinModal.loading}
          manageable={skinModal.account.kind === "offline"}
          onChooseSkin={skinModal.account.kind === "offline" ? chooseSkin : undefined}
          onClearSkin={skinModal.account.kind === "offline" ? () => applySkin("") : undefined}
          onClose={() => setSkinModal(null)}
        />
      ) : null}
    </>
  );
}
