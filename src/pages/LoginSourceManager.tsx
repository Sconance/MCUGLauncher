import { useState, type FormEvent } from "react";
import { addLoginSource, removeLoginSource } from "../api/commands/accounts";
import { AppInput } from "../components/AppInput";
import Modal from "../components/Modal";
import { LOGIN_SOURCES } from "../config/loginSources";
import type { LoginSourceInfo } from "../types/launcher";

export type LoginSourceLibrary =
  | { status: "loading" }
  | { status: "error"; message: string }
  | { status: "ready"; sources: LoginSourceInfo[] };

type SourceInput = Parameters<typeof addLoginSource>[0];
type View = { type: "list" } | { type: "add" } | { type: "delete"; source: LoginSourceInfo };

const AUTH_LABELS = { yggdrasil: "Yggdrasil", oauth: "OAuth" } as const;
const OAUTH_FIELDS = ["clientId", "scope", "deviceCodePath", "tokenPath"] as const;

function isApiUrl(value: string): boolean {
  try {
    const url = new URL(value);
    return (url.protocol === "https:" || url.protocol === "http:")
      && Boolean(url.hostname) && !url.username && !url.password && !/[?#]/.test(url.href);
  } catch {
    return false;
  }
}

interface LoginSourceManagerProps {
  library: LoginSourceLibrary;
  onReload: () => void;
  onClose: () => void;
}

export default function LoginSourceManager({ library, onReload, onClose }: LoginSourceManagerProps) {
  const [view, setView] = useState<View>({ type: "list" });
  const [authType, setAuthType] = useState<SourceInput["authType"]>("yggdrasil");
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState("");

  const changeView = (next: View) => {
    setMessage("");
    setView(next);
  };

  const save = async (operation: () => Promise<unknown>) => {
    if (busy) return;
    setBusy(true);
    setMessage("");
    try {
      await operation();
      onReload();
      changeView({ type: "list" });
    } catch (error) {
      setMessage(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  };

  const submitSource = (event: FormEvent<HTMLFormElement>) => {
    event.preventDefault();
    const data = new FormData(event.currentTarget);
    const name = String(data.get("name") ?? "").trim();
    const apiUrl = String(data.get("apiUrl") ?? "").trim();
    if (!name) {
      setMessage("请输入来源名称。");
      return;
    }
    if (!isApiUrl(apiUrl)) {
      setMessage("请输入有效的 HTTP 或 HTTPS API 地址，地址中不能包含凭据、查询参数或片段。");
      return;
    }
    const preset: NonNullable<SourceInput["preset"]> = {};
    if (authType === "oauth") {
      for (const field of OAUTH_FIELDS) {
        const value = String(data.get(field) ?? "").trim();
        if (value) preset[field] = value;
      }
    }
    void save(() => addLoginSource({
      name, apiUrl, authType, preset: Object.keys(preset).length > 0 ? preset : undefined,
    }));
  };

  if (view.type === "add") {
    return (
      <Modal
        key="add"
        title="添加来源"
        dismissOnEscape={!busy}
        onClose={() => changeView({ type: "list" })}
        footer={(close) => (
          <>
            <button type="button" className="btn ghost" disabled={busy} onClick={() => close()}>取消</button>
            <button type="submit" className="btn primary" form="login-source-form" disabled={busy}>
              {busy ? "添加中…" : "添加"}
            </button>
          </>
        )}
      >
        <form id="login-source-form" className="account-add-panel" onSubmit={submitSource} noValidate>
          <label className="account-add-field">
            <span className="account-add-label">名称</span>
            <AppInput name="name" required autoFocus disabled={busy} />
          </label>
          <label className="account-add-field">
            <span className="account-add-label">API 地址</span>
            <AppInput name="apiUrl" type="url" placeholder="https://example.com/api" required disabled={busy} />
          </label>
          <fieldset className="login-source-types" disabled={busy}>
            <legend className="account-add-label">类型</legend>
            {(["yggdrasil", "oauth"] as const).map((type) => (
              <label key={type}>
                <input type="radio" name="authType" checked={authType === type} onChange={() => setAuthType(type)} />
                {AUTH_LABELS[type]}
              </label>
            ))}
          </fieldset>
          {authType === "oauth" && OAUTH_FIELDS.map((field) => (
            <label key={field} className="account-add-field">
              <span className="account-add-label">{field}（可选）</span>
              <AppInput name={field} disabled={busy} />
            </label>
          ))}
          {message && <p className="status" role="alert">{message}</p>}
        </form>
      </Modal>
    );
  }

  if (view.type === "delete") {
    const { source } = view;
    return (
      <Modal
        key="delete"
        title="删除登录来源"
        width={380}
        dismissOnEscape={!busy}
        onClose={() => changeView({ type: "list" })}
        footer={(close) => (
          <>
            <button type="button" className="btn ghost" disabled={busy} onClick={() => close()}>取消</button>
            <button
              type="button"
              className="btn account-delete-confirm"
              disabled={busy}
              onClick={() => void save(() => removeLoginSource(source.id))}
            >
              {busy ? "删除中…" : "确认删除"}
            </button>
          </>
        )}
      >
        <p className="account-delete-copy">确定要删除登录来源「{source.name}」吗？</p>
        {message && <p className="status" role="alert">{message}</p>}
      </Modal>
    );
  }

  const sources = library.status === "ready" ? library.sources : [];
  const missingPresets = LOGIN_SOURCES.filter((preset) => !sources.some((source) =>
    source.authType === preset.authType && source.apiUrl.replace(/\/+$/, "") === preset.apiUrl,
  ));
  const renderRow = (source: LoginSourceInfo, action: string, onClick: () => void) => (
    <li key={source.id} className="login-source-row">
      <div className="login-source-details">
        <strong>{source.name}</strong>
        <span className="muted">{AUTH_LABELS[source.authType]}</span>
        <span className="muted">{source.apiUrl}</span>
      </div>
      <button
        type="button"
        className="btn ghost"
        aria-label={`${action} ${source.name}`}
        disabled={busy}
        onClick={onClick}
      >
        {action}
      </button>
    </li>
  );

  return (
    <Modal
      key="list"
      title="登录来源管理"
      width={560}
      dismissOnEscape={!busy}
      onClose={onClose}
      footer={(close) => (
        <>
          <button type="button" className="btn ghost" disabled={busy} onClick={() => close()}>返回登录</button>
          <button
            type="button"
            className="btn primary"
            disabled={busy || library.status !== "ready"}
            onClick={() => {
              setAuthType("yggdrasil");
              changeView({ type: "add" });
            }}
          >
            添加来源
          </button>
        </>
      )}
    >
      {library.status === "loading" && <p className="muted" role="status">正在读取登录来源…</p>}
      {library.status === "error" && (
        <div className="account-add-panel">
          <p className="status" role="alert">无法读取登录来源：{library.message}</p>
          <div className="account-add-actions">
            <button type="button" className="btn ghost" onClick={onReload}>重试</button>
          </div>
        </div>
      )}
      {library.status === "ready" && (
        <>
          {sources.length === 0 ? <p className="muted">尚未添加登录来源。</p> : (
            <ul className="login-source-list" aria-label="已保存的来源">
              {sources.map((source) => renderRow(source, "删除", () => changeView({ type: "delete", source })))}
            </ul>
          )}
          {missingPresets.length > 0 && (
            <section className="account-add-panel" aria-labelledby="login-source-presets">
              <h3 id="login-source-presets" className="account-add-label">预置来源</h3>
              <ul className="login-source-list">
                {missingPresets.map((source) => renderRow(source, "添加为来源", () => {
                  const { id: _id, name, apiUrl, authType, ...preset } = source;
                  void save(() => addLoginSource({ name, apiUrl, authType, preset }));
                }))}
              </ul>
            </section>
          )}
        </>
      )}
      {message && <p className="status" role="alert">{message}</p>}
    </Modal>
  );
}
