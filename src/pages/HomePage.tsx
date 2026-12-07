import { useEffect, useRef, useState } from "react";
import LaunchPlayIcon from "../assets/icons/capsule/LaunchPlayIcon.svg";
import settingsIcon from "../assets/icons/capsule/SettingsIcon.svg";
import SwitchPlayerIcon from "../assets/icons/app/SwitchPlayerIcon.svg";
import closeIcon from "../assets/icons/ui/close.svg";
import stopIcon from "../assets/icons/ui/stop.svg";
import SkinAvatar from "../components/SkinAvatar";
import SvgIcon from "../components/SvgIcon";
import { selectAccount } from "../api/commands/accounts";
import { stopGame } from "../api/commands/games";
import { launchGame } from "../api/commands/launch";
import { taskAction } from "../api/commands/tasks";
import type { GameSessionInfo } from "../types/launcher";
import type { PlayerInfo } from "../types/view-models";
import { useHomeAlignment } from "../shell/homeAlignment";
import { useNavigation } from "../shell/navigation";
import { useToast } from "../shell/toast";
import { useLauncher } from "../state/launcher";
import LaunchToast from "./home/LaunchToast";
import {
  deriveLaunchPresentation,
  extractErrorMessage,
  isPendingGameStatus,
  type LaunchToastOutcome,
} from "./home/launchFeedback";
import {
  getAllCachedAccountAvatars,
  loadAccountAvatar,
  setCachedAccountAvatar,
} from "../utils/accountAvatarCache";
import type { AvatarInfo } from "../types/launcher";
import "./HomePage.css";

/** 启动或停止期间的高频轮询间隔（ms） */
const LAUNCH_POLL_MS = 350;

interface TrackedLaunch {
  key: number;
  instanceId: string;
  name: string;
  sessionId: string;
  taskId: string | null;
  outcome: LaunchToastOutcome;
  detail: string;
  targetProgress: number;
  cancelRequested: boolean;
  settled: boolean;
}

/** 角色类型的中文说明；外置登录附带验证服务器名。 */
function playerTypeText(player: PlayerInfo): string {
  if (player.playerType === "microsoft") return "微软账号";
  if (player.playerType === "offline") return "离线账号";
  if (player.playerType === "mua") {
    return player.authServer.length > 0 ? `MUA 账号 · ${player.authServer}` : "MUA 账号";
  }
  return player.playerType;
}

/** 主页：底部按钮栏按设置靠右或居中排列角色、实例、启动三个按钮。 */
export default function HomePage() {
  const { openAccount, openInstanceManager } = useNavigation();
  const { notify } = useToast();
  const {
    overview,
    accounts,
    instances: instanceCatalog,
    avatar,
    tasks,
    games,
    refreshState,
    refreshAvatar,
    refreshTasks,
    refreshGames,
  } = useLauncher();
  const homeAlignment = useHomeAlignment();
  const [bumping, setBumping] = useState(false);
  const [accountAvatars, setAccountAvatars] = useState<Record<string, AvatarInfo>>(
    () => getAllCachedAccountAvatars(),
  );
  const [ripples, setRipples] = useState<{ id: number; x: number; y: number; scale: number }[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const submittingRef = useRef(false);
  const switchingPlayerRef = useRef(false);
  /** 当前正在主页跟踪的启动会话：与后端 tasks / games 实时同步 */
  const [tracked, setTracked] = useState<TrackedLaunch | null>(null);
  /** 正在主页请求关闭的运行中会话 ID */
  const [stoppingSessionId, setStoppingSessionId] = useState<string | null>(null);
  /** 已结算启动阶段的会话 ID，避免切页或重复轮询二次弹出启动结果 */
  const settledLaunchSessionsRef = useRef<Set<string>>(new Set());
  /** 已提示过运行期异常退出的会话 ID */
  const notifiedCrashSessionsRef = useRef<Set<string>>(new Set());
  /** 记录曾观察到的运行中会话（sessionId -> 实例名），用于检测运行期异常退出 */
  const observedRunningRef = useRef<Map<string, string>>(new Map());
  const hostRef = useRef<HTMLDivElement>(null);
  const [playerPickerOpen, setPlayerPickerOpen] = useState(false);
  const [playerPickerClosing, setPlayerPickerClosing] = useState(false);

  const instances = (instanceCatalog?.items ?? []).filter(
    (item) => item.name.length > 0 && !item.isPlaceholder,
  );
  const current = overview
    ? instances.find((item) => item.id === overview.selectedInstanceId)
    : undefined;

  const instanceNameOf = (instanceId: string) => {
    const matched = instances.find((item) => item.id === instanceId);
    return matched ? matched.displayName || matched.name : instanceId;
  };

  // 角色浮层：点空白处或按 Esc 收起
  useEffect(() => {
    if (!playerPickerOpen) return;
    const close = (event: MouseEvent) => {
      if ((event.target as HTMLElement).closest(".player-card, .player-picker")) return;
      if (playerPickerClosing) return;
      setPlayerPickerClosing(true);
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      if (playerPickerClosing) return;
      setPlayerPickerClosing(true);
    };
    window.addEventListener("click", close);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("click", close);
      window.removeEventListener("keydown", onKey);
    };
  }, [playerPickerOpen, playerPickerClosing]);

  // 浮层先淡出，动画结束后再卸载
  useEffect(() => {
    if (!playerPickerClosing) return;
    const timer = window.setTimeout(() => {
      setPlayerPickerOpen(false);
      setPlayerPickerClosing(false);
    }, 140);
    return () => window.clearTimeout(timer);
  }, [playerPickerClosing]);

  // 切回主页或从其他页面发起启动时，自动接管当前实例仍在进行的启动会话
  useEffect(() => {
    if (tracked || !current) return;
    const activeGame = games.find(
      (game) =>
        game.instanceId === current.id &&
        (game.status === "preparing" || game.status === "starting") &&
        !settledLaunchSessionsRef.current.has(game.sessionId),
    );
    if (!activeGame) return;
    const matchingTask = tasks.find(
      (task) => task.kind === "launch" && task.instanceId === current.id,
    );
    const presentation = deriveLaunchPresentation(matchingTask, activeGame, false, 16);
    if (
      presentation.outcome === "succeeded" ||
      presentation.outcome === "failed" ||
      presentation.outcome === "cancelled"
    ) {
      return;
    }
    setTracked({
      key: Date.now(),
      instanceId: current.id,
      name: current.displayName || current.name,
      sessionId: activeGame.sessionId,
      taskId: matchingTask?.id ?? null,
      outcome: presentation.outcome,
      detail: presentation.detail,
      targetProgress: presentation.targetProgress,
      cancelRequested: false,
      settled: false,
    });
  }, [tracked, current, games, tasks]);

  // 将正在追踪的启动会话与后端 tasks / games 快照同步，并在到达终态时给出明确提示
  useEffect(() => {
    if (!tracked || tracked.settled) return;
    const task = tracked.taskId ? tasks.find((item) => item.id === tracked.taskId) : undefined;
    const game = games.find((item) => item.sessionId === tracked.sessionId);
    if (!task && !game) return;

    const next = deriveLaunchPresentation(
      task,
      game,
      tracked.cancelRequested,
      tracked.targetProgress,
    );
    const terminal =
      next.outcome === "succeeded" ||
      next.outcome === "failed" ||
      next.outcome === "cancelled";

    if (terminal) {
      if (!settledLaunchSessionsRef.current.has(tracked.sessionId)) {
        settledLaunchSessionsRef.current.add(tracked.sessionId);
        if (next.outcome === "succeeded") {
          notify(`${tracked.name} 已启动`);
        } else if (next.outcome === "failed") {
          notifiedCrashSessionsRef.current.add(tracked.sessionId);
          notify(next.errorMessage || "游戏启动失败，请检查日志。");
        } else {
          notify("已取消启动。");
        }
      }
      setTracked((previous) =>
        previous && previous.sessionId === tracked.sessionId
          ? {
              ...previous,
              outcome: next.outcome,
              detail: next.detail,
              targetProgress: next.targetProgress,
              settled: true,
            }
          : previous,
      );
      return;
    }

    if (
      next.outcome !== tracked.outcome ||
      next.detail !== tracked.detail ||
      next.targetProgress !== tracked.targetProgress
    ) {
      setTracked((previous) =>
        previous && previous.sessionId === tracked.sessionId
          ? {
              ...previous,
              outcome: next.outcome,
              detail: next.detail,
              targetProgress: next.targetProgress,
            }
          : previous,
      );
    }
  }, [tracked, tasks, games, notify]);

  // 监测运行中游戏的关闭完成与运行期异常崩溃
  useEffect(() => {
    for (const game of games) {
      const name = instanceNameOf(game.instanceId);
      if (game.status === "running" || game.status === "stopping") {
        observedRunningRef.current.set(game.sessionId, name);
        continue;
      }

      if (stoppingSessionId === game.sessionId && (game.status === "exited" || game.status === "stopped" || game.status === "failed")) {
        setStoppingSessionId(null);
        observedRunningRef.current.delete(game.sessionId);
        if (game.status === "failed") {
          notify(extractErrorMessage(game.error) || `${name} 异常退出。`);
        } else {
          notify(`${name} 已关闭`);
        }
        continue;
      }

      if (game.status === "failed" && observedRunningRef.current.has(game.sessionId)) {
        const runningName = observedRunningRef.current.get(game.sessionId) ?? name;
        observedRunningRef.current.delete(game.sessionId);
        if (tracked?.sessionId !== game.sessionId && !notifiedCrashSessionsRef.current.has(game.sessionId)) {
          notifiedCrashSessionsRef.current.add(game.sessionId);
          notify(extractErrorMessage(game.error) || `${runningName} 异常退出。`);
        }
      } else if (game.status === "exited" || game.status === "stopped") {
        observedRunningRef.current.delete(game.sessionId);
      }
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [games, stoppingSessionId, tracked?.sessionId, notify]);

  // 启动或关闭过渡阶段启用高频轮询，避免等待全局 3 秒同步周期
  const hasPendingForCurrent = Boolean(
    current && games.some((game) => game.instanceId === current.id && isPendingGameStatus(game.status)),
  );
  const needsFastPoll = Boolean(
    (tracked && !tracked.settled) || stoppingSessionId !== null || hasPendingForCurrent,
  );

  useEffect(() => {
    if (!needsFastPoll) return;
    let inFlight = false;
    const poll = async () => {
      if (inFlight) return;
      inFlight = true;
      try {
        await Promise.allSettled([refreshTasks(), refreshGames()]);
      } finally {
        inFlight = false;
      }
    };
    const timer = window.setInterval(() => void poll(), LAUNCH_POLL_MS);
    return () => window.clearInterval(timer);
  }, [needsFastPoll, refreshTasks, refreshGames]);

  useEffect(() => {
    if (!overview || !accounts || !avatar) return;
    const active = accounts.find((account) => account.id === overview.activeAccountId);
    if (!active) return;
    if (avatar.account !== active.kind || avatar.player !== active.player) return;
    setCachedAccountAvatar(active.id, avatar);
    setAccountAvatars((previous) =>
      previous[active.id]?.image === avatar.image && previous[active.id]?.fallback === avatar.fallback
        ? previous
        : { ...previous, [active.id]: avatar },
    );
  }, [overview, accounts, avatar]);

  useEffect(() => {
    if (!accounts || accounts.length === 0) return;
    let cancelled = false;
    for (const account of accounts) {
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
  }, [accounts]);

  const openPlayerPicker = () => {
    setPlayerPickerClosing(false);
    setPlayerPickerOpen(true);
  };

  const closePlayerPicker = () => {
    if (playerPickerOpen && !playerPickerClosing) setPlayerPickerClosing(true);
  };

  if (!overview || !accounts || !instanceCatalog) {
    return (
      <div className="page">
        <div className="empty">正在加载启动器状态…</div>
      </div>
    );
  }

  const centered = homeAlignment === "center";

  const activeSkinImage = avatar && !avatar.fallback ? avatar.image : "";
  const players: PlayerInfo[] =
    accounts.length > 0
      ? accounts.map((account) => {
          const cached = accountAvatars[account.id];
          const skinImage =
            cached && !cached.fallback
              ? cached.image
              : account.id === overview.activeAccountId
                ? activeSkinImage
                : "";
          return {
            id: account.id,
            name: account.player.length > 0 ? account.player : "未登录",
            playerType: account.kind,
            authServer: "",
            avatar: skinImage,
          };
        })
      : [
          {
            id: "current",
            name: "未登录",
            playerType: "offline",
            authServer: "",
            avatar: activeSkinImage,
          },
        ];
  const selectedPlayer = players.find((item) => item.id === overview.activeAccountId) ?? players[0];

  const runningGame = current
    ? games.find((game) => game.instanceId === current.id && game.status === "running")
    : undefined;
  const stoppingGame = current
    ? games.find((game) => game.instanceId === current.id && game.status === "stopping")
    : undefined;

  const isLaunching = Boolean(
    tracked && (tracked.outcome === "active" || tracked.outcome === "cancelling"),
  );
  const isCancelling = tracked?.outcome === "cancelling";
  const isStopping = Boolean(
    stoppingGame || (runningGame && stoppingSessionId === runningGame.sessionId),
  );
  const isRunning = Boolean(runningGame && !isLaunching && !isStopping);

  /** 水波：以启动按钮为圆心铺开，半径覆盖整页。居中对齐时按钮在页面中线上，
   *  水平圆心直接取页面中线，水波严格左右对称。 */
  const spawnRipple = (button: HTMLElement) => {
    const host = hostRef.current;
    if (!host) return;
    const area = host.getBoundingClientRect();
    const rect = button.getBoundingClientRect();
    const x = centered
      ? area.width / 2
      : rect.left + rect.width / 2 - area.left;
    const y = rect.top + rect.height / 2 - area.top;
    const reach = Math.hypot(Math.max(x, area.width - x), Math.max(y, area.height - y));
    const id = Date.now() + Math.random();
    setRipples((previous) => [...previous, { id, x, y, scale: (reach * 2) / 20 }]);
    window.setTimeout(() => setRipples((previous) => previous.filter((item) => item.id !== id)), 900);
  };

  /** 相邻两张卡的跟随抖动：重置类名以便重复触发。 */
  const bumpCards = () => {
    setBumping(false);
    window.requestAnimationFrame(() => setBumping(true));
  };

  /** 发起真实启动并建立后端会话追踪 */
  const launch = async (button: HTMLElement) => {
    if (submittingRef.current || isLaunching || isStopping) return;
    if (!current) {
      notify("请先安装或选择实例。");
      return;
    }
    spawnRipple(button);
    bumpCards();
    submittingRef.current = true;
    setSubmitting(true);
    try {
      const result = await launchGame(current.id, overview.activeAccountId ?? "");
      const displayName = current.displayName || current.name;
      settledLaunchSessionsRef.current.delete(result.sessionId);
      notifiedCrashSessionsRef.current.delete(result.sessionId);
      setTracked({
        key: Date.now(),
        instanceId: current.id,
        name: displayName,
        sessionId: result.sessionId,
        taskId: result.taskId,
        outcome: "active",
        detail: "等待启动…",
        targetProgress: 16,
        cancelRequested: false,
        settled: false,
      });
      void Promise.allSettled([refreshTasks(), refreshGames()]);
    } catch (error) {
      notify(extractErrorMessage(error) || "启动失败。");
    } finally {
      submittingRef.current = false;
      setSubmitting(false);
    }
  };

  /** 启动中点击 X：真正向后端取消启动任务或终止刚拉起的进程 */
  const cancelLaunch = async () => {
    if (!tracked || tracked.outcome !== "active" || tracked.cancelRequested) return;
    const { taskId, sessionId } = tracked;
    setTracked((previous) =>
      previous && previous.sessionId === sessionId
        ? {
            ...previous,
            cancelRequested: true,
            outcome: "cancelling",
            detail: "正在取消启动…",
          }
        : previous,
    );

    const task = taskId ? tasks.find((item) => item.id === taskId) : undefined;
    let cancelFailed: unknown = null;

    if (taskId && (!task || task.status === "queued" || task.status === "running")) {
      try {
        await taskAction(taskId, "cancel");
        void Promise.allSettled([refreshTasks(), refreshGames()]);
        return;
      } catch (error) {
        cancelFailed = error;
      }
    }

    try {
      await stopGame(sessionId);
    } catch (error) {
      // 若任务在取消瞬间已结束或失败，交给下一次刷新按真实状态收口
      if (cancelFailed && !games.some((item) => item.sessionId === sessionId)) {
        notify(extractErrorMessage(error) || extractErrorMessage(cancelFailed) || "取消启动失败。");
      }
    }
    void Promise.allSettled([refreshTasks(), refreshGames()]);
  };

  /** 运行中点击停止按钮：请求关闭当前实例进程 */
  const stopCurrentGame = async (game: GameSessionInfo) => {
    if (stoppingSessionId) return;
    const name = instanceNameOf(game.instanceId);
    setStoppingSessionId(game.sessionId);
    try {
      await stopGame(game.sessionId);
      notify(`正在关闭 ${name}…`);
      void refreshGames();
    } catch (error) {
      setStoppingSessionId(null);
      notify(extractErrorMessage(error) || "关闭游戏失败。");
    }
  };

  /** 在启动页直接切换当前角色并刷新账号状态与皮肤头像。 */
  const choosePlayer = async (id: string) => {
    closePlayerPicker();
    if (id === "current") {
      openAccount();
      return;
    }
    if (id === selectedPlayer.id || switchingPlayerRef.current) return;
    const target = players.find((item) => item.id === id);
    switchingPlayerRef.current = true;
    try {
      const result = await selectAccount(id);
      await Promise.all([refreshState(), refreshAvatar()]);
      notify(target?.name ? `已切换到 ${target.name}` : result.message);
    } catch (error) {
      notify(extractErrorMessage(error) || "切换角色失败。");
    } finally {
      switchingPlayerRef.current = false;
    }
  };

  // 角色卡：头像 + 名称 + 账号类型，右上角切换角色
  const playerCard = (
    <div className="player-card" key="player-card">
      <div className="player-card-main">
        <SkinAvatar
          className="player-card-avatar"
          skin={selectedPlayer.avatar}
          seed={selectedPlayer.id || selectedPlayer.name}
        />
        <div className="player-card-text">
          <span className="player-card-name">{selectedPlayer.name}</span>
          <span className="muted player-card-type">{playerTypeText(selectedPlayer)}</span>
        </div>
      </div>
      <button
        type="button"
        className="btn card-action"
        data-tip="切换角色"
        aria-label="切换角色"
        aria-expanded={playerPickerOpen}
        onClick={() => {
          if (playerPickerOpen && !playerPickerClosing) closePlayerPicker();
          else openPlayerPicker();
        }}
      >
        <img src={SwitchPlayerIcon} alt="" />
      </button>

      {playerPickerOpen ? (
        <div className={`player-picker${playerPickerClosing ? " is-closing" : ""}`} role="listbox" aria-label="选择角色">
          {players.length === 0 ? (
            <p className="muted player-picker-empty">还没有登录的角色。</p>
          ) : (
            players.map((player) => (
              <button
                key={player.id}
                type="button"
                role="option"
                aria-selected={player.id === selectedPlayer.id}
                className={`player-picker-item ${player.id === selectedPlayer.id ? "selected" : ""}`}
                onClick={() => void choosePlayer(player.id)}
              >
                <span className="player-picker-radio" />
                <SkinAvatar
                  className="player-picker-avatar"
                  skin={player.avatar}
                  seed={player.id || player.name}
                />
                <span className="player-picker-text">
                  <span className="player-picker-name">{player.name}</span>
                  <span className="muted">{playerTypeText(player)}</span>
                </span>
              </button>
            ))
          )}
        </div>
      ) : null}
    </div>
  );

  const instanceTitle = isStopping ? (
    <span className="instance-card-title is-stopping">正在关闭</span>
  ) : isRunning ? (
    <span className="instance-card-title is-running">
      <span className="instance-card-dot" aria-hidden="true" />
      运行中
    </span>
  ) : isLaunching && tracked?.instanceId === current?.id ? (
    <span className="instance-card-title is-launching">
      <span className="instance-card-dot" aria-hidden="true" />
      {isCancelling ? "正在取消" : "启动中"}
    </span>
  ) : (
    <span className="instance-card-title">当前实例</span>
  );

  // 实例卡：点整块切换实例，右上角进实例设置
  const instanceBlock = (
    <div className="instance-block" key="instance-block">
      <button
        type="button"
        className="btn instance-card"
        aria-label="打开实例管理器"
        onClick={() => {
          closePlayerPicker();
          openInstanceManager();
        }}
      >
        {instanceTitle}
        <span className="instance-card-sub">{current ? current.name : "未选择实例"}</span>
      </button>
      <button
        type="button"
        className="btn card-action"
        data-tip="实例设置"
        aria-label="实例设置"
        onClick={() => openInstanceManager(current?.id)}
      >
        <img src={settingsIcon} alt="" />
      </button>
    </div>
  );

  const launchButtonTip = isCancelling
    ? "正在取消启动…"
    : isLaunching
      ? "取消启动"
      : isStopping
        ? "正在关闭游戏…"
        : isRunning
          ? "实例运行中 · 点击关闭游戏"
          : "启动游戏";

  const launchButtonLabel = isLaunching
    ? "取消启动"
    : isRunning || isStopping
      ? "关闭游戏"
      : "启动游戏";

  const launchButtonClass = `btn launch-square${
    isLaunching ? " is-launching" : isRunning ? " is-running" : isStopping ? " is-stopping" : ""
  }`;

  // 启动按钮：空闲启动 / 启动中取消 / 运行中关闭
  const launchButton = (
    <button
      type="button"
      className={launchButtonClass}
      key="launch-button"
      data-tip={launchButtonTip}
      aria-label={launchButtonLabel}
      onClick={(event) => {
        if (isLaunching) {
          void cancelLaunch();
        } else if (isRunning && runningGame) {
          void stopCurrentGame(runningGame);
        } else {
          void launch(event.currentTarget);
        }
      }}
      disabled={(!current && !isLaunching) || submitting || isCancelling || isStopping}
    >
      {isLaunching ? (
        <SvgIcon src={closeIcon} className="launch-cancel-icon" />
      ) : isRunning || isStopping ? (
        <SvgIcon src={stopIcon} className="launch-stop-icon" />
      ) : (
        <img src={LaunchPlayIcon} alt="" />
      )}
    </button>
  );

  return (
    <div className="home" ref={hostRef}>
      {/* 点击启动时的水波层，位于按钮之下、胶囊之下的同一平面 */}
      <div className="ripple-layer" aria-hidden="true">
        {ripples.map((item) => (
          <span
            key={item.id}
            className="ripple"
            style={{
              left: item.x,
              top: item.y,
              ["--ripple-scale" as string]: item.scale,
            }}
          />
        ))}
      </div>

      {/* 底部按钮栏：靠右为「角色 | 实例 | 启动」，居中为「实例 | 启动 | 角色」；
          启动进度 toast 始终浮在按钮栏上方，居中时正好在启动按钮正上方 */}
      <div className={`home-launch${centered ? " is-centered" : ""}`}>
        {tracked ? (
          <LaunchToast
            key={tracked.key}
            name={tracked.name}
            outcome={tracked.outcome}
            detail={tracked.detail}
            targetProgress={tracked.targetProgress}
            onExit={() =>
              setTracked((previous) => (previous?.key === tracked.key ? null : previous))
            }
          />
        ) : null}
        <div className={`launch-row${bumping ? " is-bumping" : ""}`} onAnimationEnd={() => setBumping(false)}>
          {centered ? (
            <>
              {instanceBlock}
              {launchButton}
              {playerCard}
            </>
          ) : (
            <>
              {playerCard}
              {instanceBlock}
              {launchButton}
            </>
          )}
        </div>
      </div>
    </div>
  );
}
