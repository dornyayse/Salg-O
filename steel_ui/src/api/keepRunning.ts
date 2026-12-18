import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";

import { can } from "@/lib/environment";

/** Mirrors `tauri_plugin_keep_running::Status`. */
export interface KeepRunningStatus {
  running: boolean;
  /** The "running a race" notification can be seen. Without it the service still runs. */
  notifications: boolean;
  battery_exempt: boolean;
}

/**
 * Can this phone's "running a race" notification be seen? Asked of the phone's own Rust side,
 * the window's IPC — it is about this phone's settings (`steel_app/src/keep_running.rs`).
 * Asked again on coming back to the app, which is when somebody has been to its settings.
 */
export function useKeepRunningStatus(enabled: boolean) {
  return useQuery({
    queryKey: ["keep-running"],
    enabled: enabled && can.seeThePhoneServing(),
    queryFn: async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<KeepRunningStatus>("keep_running_status");
    },
    refetchInterval: 15_000,
    refetchOnWindowFocus: true,
    retry: false,
  });
}

/** Android's question while it may be asked, the app's notification settings once not. */
export function useAllowNotifications() {
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn: async () => {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<"prompt" | "settings">("keep_running_allow_notifications");
    },
    onSettled: () => {
      // The answer comes back to the app, not to this call; ask again shortly.
      window.setTimeout(() => void queryClient.invalidateQueries({ queryKey: ["keep-running"] }), 1500);
    },
  });
}
