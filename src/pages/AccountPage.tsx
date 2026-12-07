import { useEffect, useRef, useState } from "react";
import navAccount from "../assets/icons/nav/nav-account.svg";
import navMicrosoft from "../assets/icons/nav/nav-microsoft.svg";
import navMua from "../assets/icons/nav/nav-mua.svg";
import navOffline from "../assets/icons/nav/nav-offline.svg";
import * as accounts from "../api/commands/accounts";
import { pickFile } from "../api/commands/pathPicker";
import { openExternalUrl } from "../api/shellBridge";
import { AppInput } from "../components/AppInput";
import Modal from "../components/Modal";
import SplitPage from "../components/SplitPage";
import type { NavItem } from "../components/SectionNav";
import { useToast } from "../shell/toast";
import { useLauncher } from "../state/launcher";
import type { AccountInfo, LoginSessionInfo } from "../types/launcher";
import "./AccountPage.css";

type AccountSource = "all" | "microsoft" | "offline" | "mua";
type AccountView = "grid" | "list";
type MicrosoftAttempt = { sessionId?: string };
type DeviceCode = Extract<LoginSessionInfo, { state: "awaitingAuthorization" }>;

const SOURCES: { key: AccountSource; label: string; icon: string }[] = [
  { key: "all", label: "全部来源", icon: navAccount },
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
  const [offlinePlayer, setOfflinePlayer] = useState("");
  const [offlineBusy, setOfflineBusy] = useState(false);
  const [muaAccount, setMuaAccount] = useState("");
  const [muaPassword, setMuaPassword] = useState("");
  const [deviceCode, setDeviceCode] = useState<DeviceCode | null>(null);
  const [microsoftBusy, setMicrosoftBusy] = useState(false);
  const attempt = useRef<MicrosoftAttempt | null>(null);

  useEffect(() => () => {
    const sessionId = attempt.current?.sessionId;
    attempt.current = null;
    if (sessionId) void accounts.cancelLogin(sessionId).catch(() => {});
  }, []);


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

  const forget = async (account: AccountInfo) => {
    notify(`正在移除 ${account.player || "该账号"}…`);
    try {
      const result = await accounts.forgetAccount(account.id);
      await Promise.all([refreshState(), refreshAvatar()]);
      notify(result.message);
    } catch (error) {
      notify(errorText(error));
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

  const createOffline = async (close: () => void) => {
    setOfflineBusy(true);
    setModalStatus("");
    try {
      const result = await accounts.addOfflineAccount(offlinePlayer);
      await refreshState();
      setSource("offline");
      setOfflinePlayer("");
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
      await accounts.setOfflineSkin(path);
      await refreshAvatar();
      notify(path.length === 0 ? "已清除本地皮肤。" : "已应用本地皮肤。");
    } catch (error) {
      notify(errorText(error));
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
                    return (
                      <article key={account.id} className={`card account-card${isActive ? " is-active" : ""}`}>
                        <div className="account-card-top">
                          <img
                            className="account-card-avatar"
                            src={isActive ? (avatar?.image ?? "/MCUGLogo.svg") : "/MCUGLogo.svg"}
                            alt=""
                          />
                          {isActive ? <span className="account-card-current">当前</span> : null}
                        </div>
                        <div className="account-card-info">
                          <span className="account-card-name">{account.player || "未命名"}</span>
                          <span className="muted">{modeLabel(account.kind)}</span>
                        </div>
                        <div className="account-card-actions">
                          {!isActive ? (
                            <button type="button" className="btn ghost" onClick={() => void selectAccount(account)}>
                              使用
                            </button>
                          ) : null}
                          <button type="button" className="btn ghost" onClick={() => void forget(account)}>
                            忘记
                          </button>
                          {isActive && account.kind === "offline" ? (
                            <>
                              <button type="button" className="btn ghost" onClick={() => void chooseSkin()}>
                                选择皮肤
                              </button>
                              <button type="button" className="btn ghost" onClick={() => void applySkin("")}>
                                清除皮肤
                              </button>
                            </>
                          ) : null}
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
        <Modal
          title={deviceCode ? "微软设备码登录" : "添加账号"}
          width={480}
          onClose={closeAdd}
          footer={(close) => (
            <button type="button" className="btn ghost" onClick={() => close()}>
              关闭
            </button>
          )}
        >
          {(close) => (
            <div className="account-add-form">
              {deviceCode ? (
                <section className="account-add-section">
                  <p className="muted">在浏览器中输入设备码并完成授权，然后返回启动器。</p>
                  <p><strong><code>{deviceCode.userCode}</code></strong></p>
                  <div className="account-add-actions">
                    <button type="button" className="btn ghost" onClick={() => {
                      void Promise.resolve().then(() => navigator.clipboard.writeText(deviceCode.userCode))
                        .then(() => notify("设备码已复制。"))
                        .catch(() => notify("无法复制设备码，请手动选择并复制。"));
                    }}>
                      复制设备码
                    </button>
                    <button type="button" className="btn primary" onClick={() => {
                      void openExternalUrl(deviceCode.authorizationUrl)
                        .then((opened) => { if (!opened) notify("无法打开微软登录页。"); })
                        .catch((error: unknown) => notify(errorText(error)));
                    }}>
                      打开浏览器
                    </button>
                  </div>
                </section>
              ) : (
                <>
                  <section className="account-add-section">
                    <h3 className="account-add-title">微软账户</h3>
                    <p className="muted">在浏览器中完成微软登录，返回后账号会出现在列表中。</p>
                    <div className="account-add-actions">
                      <button type="button" className="btn primary" disabled={microsoftBusy} onClick={() => void loginMicrosoft(close)}>
                        登录微软账号
                      </button>
                    </div>
                  </section>
                  <section className="account-add-section">
                    <h3 className="account-add-title">离线模式</h3>
                    <AppInput
                      aria-label="离线用户名"
                      placeholder="1–16 位英文字母、数字或下划线"
                      value={offlinePlayer}
                      onChange={(event) => setOfflinePlayer(event.target.value)}
                    />
                    <div className="account-add-actions">
                      <button type="button" className="btn ghost" disabled={microsoftBusy || offlineBusy || !offlinePlayer} onClick={() => void createOffline(close)}>
                        新建离线账号
                      </button>
                    </div>
                  </section>
                  <section className="account-add-section">
                    <h3 className="account-add-title">MUA 账户</h3>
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
                      <button type="button" className="btn primary" disabled={microsoftBusy} onClick={() => void loginMua(close)}>
                        登录 MUA
                      </button>
                    </div>
                  </section>
                </>
              )}
              {modalStatus ? <p className="status">{modalStatus}</p> : null}
            </div>
          )}
        </Modal>
      ) : null}

    </>
  );
}
