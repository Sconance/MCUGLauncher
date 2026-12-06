import { createContext, useCallback, useContext, useEffect, useRef, useState, type ReactNode } from "react";

interface ToastApi {
  notify: (message: string) => void;
}

const ToastContext = createContext<ToastApi>({ notify: () => {} });

/** 停留时长与滑出动画时长：较长错误/诊断文案适当延长停留，滑出结束后再摘掉节点 */
const HOLD_MS = 3000;
const LONG_HOLD_MS = 5500;
const LEAVE_MS = 180;

/** 全局提示：后端事件与页面操作共用同一个出口，固定在左下角。 */
export function ToastProvider({ children }: { children: ReactNode }) {
  const [message, setMessage] = useState("");
  const [toastKey, setToastKey] = useState(0);
  /** 滑出中：节点还挂着，等动画播完再移除 */
  const [leaving, setLeaving] = useState(false);
  const leavingRef = useRef(false);
  const timers = useRef<number[]>([]);

  const clearTimers = useCallback(() => {
    timers.current.forEach((timer) => window.clearTimeout(timer));
    timers.current = [];
  }, []);

  const notify = useCallback(
    (next: string) => {
      const text = next.trim();
      if (text.length === 0) return;
      clearTimers();
      if (leavingRef.current) {
        leavingRef.current = false;
        setLeaving(false);
        setToastKey((current) => current + 1);
      }
      setMessage(text);
      const holdMs = text.length > 42 ? LONG_HOLD_MS : HOLD_MS;
      timers.current.push(
        window.setTimeout(() => {
          leavingRef.current = true;
          setLeaving(true);
          timers.current.push(
            window.setTimeout(() => {
              leavingRef.current = false;
              setMessage("");
              setLeaving(false);
            }, LEAVE_MS),
          );
        }, holdMs),
      );
    },
    [clearTimers],
  );

  useEffect(() => clearTimers, [clearTimers]);

  return (
    <ToastContext.Provider value={{ notify }}>
      {children}
      {message.length > 0 ? (
        <div
          key={toastKey}
          className={`toast${leaving ? " is-leaving" : ""}`}
          role="status"
          aria-live="polite"
        >
          {message}
        </div>
      ) : null}
    </ToastContext.Provider>
  );
}

export const useToast = () => useContext(ToastContext);
