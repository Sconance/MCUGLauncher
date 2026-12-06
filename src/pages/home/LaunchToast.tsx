import { useEffect, useRef, useState } from "react";
import type { LaunchToastOutcome } from "./launchFeedback";
import "./LaunchToast.css";

/** 补满、终态停留与滑出动画时长（滑出时长与 LaunchToast.css 一致） */
const FULL_MS = 240;
const DONE_HOLD_MS = 420;
const FAIL_HOLD_MS = 1600;
const CANCEL_HOLD_MS = 300;
const EXIT_MS = 180;

interface LaunchToastProps {
  /** 实例名，显示在标题里 */
  name: string;
  /** 当前启动结果态 */
  outcome: LaunchToastOutcome;
  /** 当前阶段或结果说明 */
  detail: string;
  /** 后端阶段映射出的目标进度（0–100） */
  targetProgress: number;
  /** 滑出动画播完后卸载 */
  onExit: () => void;
}

function titleFor(name: string, outcome: LaunchToastOutcome): string {
  switch (outcome) {
    case "cancelling":
      return "正在取消启动";
    case "cancelled":
      return "已取消启动";
    case "succeeded":
      return `已启动 ${name}`;
    case "failed":
      return "启动失败";
    default:
      return `正在启动 ${name}`;
  }
}

/**
 * 启动进度的特殊 toast：浮在底部按钮栏上方，
 * 展示真实启动阶段与进度；靠右时从右侧横向进出，居中时从启动图标正上方纵向进出。
 */
export default function LaunchToast({
  name,
  outcome,
  detail,
  targetProgress,
  onExit,
}: LaunchToastProps) {
  const [progress, setProgress] = useState(() => Math.min(96, Math.max(8, targetProgress)));
  const [leaving, setLeaving] = useState(false);

  const progressRef = useRef(progress);
  progressRef.current = progress;
  const targetRef = useRef(targetProgress);
  targetRef.current = targetProgress;
  const outcomeRef = useRef(outcome);
  outcomeRef.current = outcome;
  const exitRef = useRef(onExit);
  exitRef.current = onExit;

  // 活跃阶段：平滑逼近后端阶段目标进度，并在长耗时阶段缓慢蠕动避免假死感
  useEffect(() => {
    if (outcome !== "active") return;
    let frame = 0;
    let lastTime = performance.now();

    const tick = (now: number) => {
      if (outcomeRef.current !== "active") return;
      const dt = Math.min(0.1, Math.max(0, (now - lastTime) / 1000));
      lastTime = now;

      const current = progressRef.current;
      const target = Math.min(96, Math.max(current, targetRef.current));
      const creepCeiling = Math.min(96, target + 6);
      let next = current;

      if (current < target - 0.15) {
        const factor = 1 - Math.exp(-7 * dt);
        next = current + (target - current) * factor;
      } else if (current < creepCeiling) {
        next = Math.min(creepCeiling, current + 1.8 * dt);
      }

      if (Math.abs(next - current) > 0.02) {
        progressRef.current = next;
        setProgress(next);
      }
      frame = window.requestAnimationFrame(tick);
    };

    frame = window.requestAnimationFrame(tick);
    return () => window.cancelAnimationFrame(frame);
  }, [outcome]);

  // 成功态：快速补满至 100%，短暂停留后滑出
  useEffect(() => {
    if (outcome !== "succeeded") return;
    let frame = 0;
    let holdTimer: number | null = null;
    const startValue = progressRef.current;
    const startTime = performance.now();

    const tick = (now: number) => {
      const ratio = Math.min(1, (now - startTime) / FULL_MS);
      const next = startValue + (100 - startValue) * ratio;
      progressRef.current = next;
      setProgress(next);
      if (ratio < 1) {
        frame = window.requestAnimationFrame(tick);
      } else {
        holdTimer = window.setTimeout(() => setLeaving(true), DONE_HOLD_MS);
      }
    };

    frame = window.requestAnimationFrame(tick);
    return () => {
      window.cancelAnimationFrame(frame);
      if (holdTimer !== null) window.clearTimeout(holdTimer);
    };
  }, [outcome]);

  // 失败 / 取消终态：短暂停留后滑出
  useEffect(() => {
    if (outcome !== "failed" && outcome !== "cancelled") return;
    const delay = outcome === "failed" ? FAIL_HOLD_MS : CANCEL_HOLD_MS;
    const timer = window.setTimeout(() => setLeaving(true), delay);
    return () => window.clearTimeout(timer);
  }, [outcome]);

  // 滑出动画播完再通知父组件卸载
  useEffect(() => {
    if (!leaving) return;
    const timer = window.setTimeout(() => exitRef.current(), EXIT_MS);
    return () => window.clearTimeout(timer);
  }, [leaving]);

  const statusLabel =
    outcome === "failed" ? "失败" : outcome === "cancelled" ? "已取消" : `${Math.round(progress)}%`;

  return (
    <div
      className={`launch-toast is-${outcome}${leaving ? " is-leaving" : ""}`}
      role={outcome === "failed" ? "alert" : "status"}
      aria-live={outcome === "failed" ? "assertive" : "polite"}
    >
      <div className="launch-toast-row">
        <span className="launch-toast-title">{titleFor(name, outcome)}</span>
        <span className="launch-toast-pct">{statusLabel}</span>
      </div>
      {detail.length > 0 ? <p className="launch-toast-detail">{detail}</p> : null}
      <div className="launch-toast-track">
        <span className="launch-toast-fill" style={{ width: `${progress}%` }} />
      </div>
    </div>
  );
}
