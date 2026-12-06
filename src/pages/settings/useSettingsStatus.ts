import { useCallback } from "react";
import { useToast } from "../../shell/toast";

/**
 * 设置分区里的轻量状态提示，统一走左下角全局 Toast，避免在卡片内残留临时提示行。
 */
export function useSettingsStatus() {
  const { notify } = useToast();

  const say = useCallback(
    (_key: string, message: string) => {
      notify(message);
    },
    [notify],
  );

  return { say };
}
