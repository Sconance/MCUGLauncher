import { useEffect, useState } from "react";
import { getCachedJava, scanJava as scanJavaCommand } from "../api/commands/settings";
import { AppInput } from "./AppInput";
import Field from "./Field";
import Modal from "./Modal";
import { cleanJavaPath, formatJavaLabel, useJavaArchShown } from "../shell/javaDisplayPreference";
import "./JavaPrompt.css";

interface JavaPromptProps {
  initial?: string;
  onCancel: () => void;
  onConfirm: (path: string) => void;
}

/**
 * 选择 Java 的弹层：可手填路径，也可扫描本机并直接使用扫描结果。
 * 原先独立「Java 管理」页里的扫描列表已并到这里。
 */
export default function JavaPrompt({ initial, onCancel, onConfirm }: JavaPromptProps) {
  const showJavaArch = useJavaArchShown();
  const [value, setValue] = useState(() => cleanJavaPath(initial ?? ""));
  const [items, setItems] = useState<Awaited<ReturnType<typeof scanJavaCommand>>>(
    () => getCachedJava() ?? [],
  );
  const [scanning, setScanning] = useState(false);
  const [message, setMessage] = useState(() => {
    const cached = getCachedJava();
    if (!cached) return "";
    return cached.length === 0 ? "没有找到可用的 Java。" : `找到 ${cached.length} 个 Java。`;
  });

  const scan = async (refresh = false) => {
    setScanning(true);
    setMessage(refresh ? "正在重新扫描本机 Java…" : "正在读取本机 Java…");
    try {
      const found = await scanJavaCommand(refresh);
      setItems(found);
      setMessage(found.length === 0 ? "没有找到可用的 Java。" : `找到 ${found.length} 个 Java。`);
    } catch (error) {
      setMessage(error instanceof Error ? error.message : "扫描失败。");
    } finally {
      setScanning(false);
    }
  };

  // 打开弹层就优先读取缓存，避免列表空着或反复全盘扫描。
  useEffect(() => {
    void scan(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <Modal
      title="选择 Java"
      width={560}
      onClose={onCancel}
      footer={(close) => (
        <>
          <button type="button" className="btn ghost" onClick={() => close()}>
            取消
          </button>
          <button
            type="button"
            className="btn primary"
            disabled={value.trim().length === 0}
            onClick={() => close(() => onConfirm(value.trim()))}
          >
            确定
          </button>
        </>
      )}
    >
      {(close) => (
        <div className="stack" style={{ gap: 12 }}>
          <Field label="javaw.exe 路径" hint="可手动填写，或从下方扫描结果中选择。">
            <AppInput
              placeholder="例如 C:\\Program Files\\Java\\bin\\javaw.exe"
              value={value}
              autoFocus
              onChange={(event) => setValue(event.target.value)}
              onKeyDown={(event) => {
                if (event.key === "Enter" && value.trim().length > 0) {
                  close(() => onConfirm(value.trim()));
                }
              }}
            />
          </Field>

          <div className="row" style={{ gap: 8 }}>
            <button type="button" className="btn ghost" disabled={scanning} onClick={() => void scan(true)}>
              {scanning ? "正在扫描…" : "重新扫描 Java"}
            </button>
            <span className="muted">{message}</span>
          </div>

          <div className="stack java-prompt-results">
            <span className="field-label">扫描结果</span>
            {items.length === 0 ? (
              <p className="muted">{scanning ? "正在查找可用的 Java…" : "还没有扫描结果。"}</p>
            ) : (
              <div className="section-group java-prompt-group">
                {items.map((item) => {
                  const displayPath = cleanJavaPath(item.path);
                  const selected = cleanJavaPath(value) === displayPath;
                  return (
                    <button
                      type="button"
                      key={item.path}
                      className={`section-item java-prompt-item${selected ? " selected" : ""}`}
                      onClick={() => setValue(displayPath)}
                    >
                      <div className="java-prompt-copy">
                        <span className="java-prompt-title">{formatJavaLabel(item, showJavaArch)}</span>
                        <span className="muted java-prompt-path">{displayPath}</span>
                        {item.error.length > 0 ? <span className="badge red">{item.error}</span> : null}
                      </div>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        </div>
      )}
    </Modal>
  );
}
