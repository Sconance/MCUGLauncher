import type { GameSessionInfo, TaskInfo } from "../../types/launcher";

export type LaunchToastOutcome = "active" | "cancelling" | "succeeded" | "failed" | "cancelled";

export interface LaunchPresentation {
  outcome: LaunchToastOutcome;
  detail: string;
  targetProgress: number;
  errorMessage?: string;
}

const PHASE_MAP: Record<string, { detail: string; progress: number }> = {
  waiting: { detail: "等待启动…", progress: 16 },
  queued: { detail: "排队等待启动…", progress: 16 },
  resolvingVersion: { detail: "正在解析版本配置…", progress: 32 },
  selectingJava: { detail: "正在检测 Java 运行时…", progress: 50 },
  authenticating: { detail: "正在验证微软账号…", progress: 60 },
  preparingFiles: { detail: "正在校验资源与原生库…", progress: 74 },
  cancelling: { detail: "正在取消启动…", progress: 0 },
  cancelled: { detail: "已取消启动", progress: 0 },
  succeeded: { detail: "正在启动游戏窗口…", progress: 88 },
};

/** 正在推进中的游戏会话状态（准备中、拉起中、停止中）。 */
export function isPendingGameStatus(status: string): boolean {
  return status === "preparing" || status === "starting" || status === "stopping";
}

/** 从 Error、ApiError 或 GameSessionInfo.error 中提取可读错误文案。 */
export function extractErrorMessage(error: unknown): string {
  if (typeof error === "string") return error.trim();
  if (error instanceof Error) return error.message.trim();
  if (error && typeof error === "object" && "message" in error) {
    const message = (error as { message?: unknown }).message;
    if (typeof message === "string") return message.trim();
  }
  return "";
}

/** 把可能带长路径的错误信息整理成适合 LaunchToast 两行显示的摘要。 */
export function summarizeLaunchError(message: string): string {
  const cleaned = message.trim();
  if (!cleaned) return "启动失败，请查看运行日志。";
  const withoutLog = cleaned.replace(/[，,]\s*日志[:：].*$/, "").trim();
  return withoutLog.length > 0 ? withoutLog : cleaned;
}

/** 根据后端 task 与 game 会话快照推导主页 LaunchToast 的当前展示状态。 */
export function deriveLaunchPresentation(
  task: TaskInfo | undefined,
  game: GameSessionInfo | undefined,
  cancelRequested: boolean,
  fallbackProgress: number,
): LaunchPresentation {
  const taskError = extractErrorMessage(task?.error);
  const gameError = extractErrorMessage(game?.error);

  if (task?.status === "failed" || game?.status === "failed") {
    const errorMessage = taskError || gameError || "游戏启动失败，请检查实例与日志。";
    return {
      outcome: "failed",
      detail: summarizeLaunchError(errorMessage),
      targetProgress: Math.max(fallbackProgress, 20),
      errorMessage,
    };
  }

  if (
    task?.status === "cancelled" ||
    (cancelRequested && (game?.status === "exited" || game?.status === "stopped"))
  ) {
    return {
      outcome: "cancelled",
      detail: "已停止启动流程",
      targetProgress: fallbackProgress,
    };
  }

  if (game?.status === "exited" || game?.status === "stopped") {
    if (game.exitCode !== null && game.exitCode !== 0) {
      const errorMessage = gameError || `Minecraft 异常退出（退出码 ${game.exitCode}）。`;
      return {
        outcome: "failed",
        detail: summarizeLaunchError(errorMessage),
        targetProgress: Math.max(fallbackProgress, 20),
        errorMessage,
      };
    }
    return {
      outcome: "cancelled",
      detail: "游戏进程已退出",
      targetProgress: fallbackProgress,
    };
  }

  if (game?.status === "running" && (!task || task.status === "succeeded")) {
    return {
      outcome: "succeeded",
      detail: "游戏窗口已就绪",
      targetProgress: 100,
    };
  }

  if (cancelRequested || task?.status === "cancelling" || game?.status === "stopping") {
    return {
      outcome: "cancelling",
      detail: "正在取消启动…",
      targetProgress: fallbackProgress,
    };
  }

  if (game?.status === "starting") {
    return {
      outcome: "active",
      detail: "正在启动游戏窗口…",
      targetProgress: 90,
    };
  }

  const phase = task?.phase ?? "";
  if (task?.progress && task.progress.total !== null && task.progress.total > 0) {
    const ratio = Math.min(1, Math.max(0, task.progress.completed / task.progress.total));
    return {
      outcome: "active",
      detail: PHASE_MAP[phase]?.detail ?? (phase || "正在准备启动…"),
      targetProgress: Math.round(16 + ratio * 74),
    };
  }

  const mapped = PHASE_MAP[phase];
  if (mapped) {
    return {
      outcome: "active",
      detail: mapped.detail,
      targetProgress: Math.max(fallbackProgress, mapped.progress),
    };
  }

  return {
    outcome: "active",
    detail: phase || "正在准备启动…",
    targetProgress: Math.max(fallbackProgress, 22),
  };
}
