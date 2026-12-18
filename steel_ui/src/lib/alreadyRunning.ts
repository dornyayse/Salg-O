import { useSnackbar } from "notistack";
import { useEffect } from "react";
import { useIntl } from "react-intl";
import { insideTauri } from "@/lib/environment";

/** What the Rust side emits when a second copy of the app is started. */
const ALREADY_RUNNING_EVENT = "steel://already-running";

/**
 * Says so when somebody starts the application again while it is already running.
 *
 * `tauri-plugin-single-instance` hands the second copy's arguments to this one and ends
 * it, and the Rust side brings this window forward (`already_running` in
 * steel_app/src/lib.rs). A window coming forward on its own is not an explanation
 * though — it looks exactly like having clicked the taskbar by accident — and the person
 * doing this is usually doing it because they think the app has hung. So it is said out
 * loud, once, here.
 *
 * Outside the desktop app this does nothing: a browser tab has no second launch to refuse.
 */
export function useAlreadyRunningNotice() {
  const { enqueueSnackbar } = useSnackbar();
  const intl = useIntl();

  useEffect(() => {
    if (!insideTauri()) return;

    let stop: (() => void) | undefined;
    let cancelled = false;

    void (async () => {
      const { listen } = await import("@tauri-apps/api/event");
      const unlisten = await listen(ALREADY_RUNNING_EVENT, () => {
        enqueueSnackbar(
          intl.formatMessage({
            defaultMessage: "Salg-O is already running — this window is it.",
            description: "Shown when the application is started a second time",
          }),
          { variant: "info" },
        );
      });
      // Unmounted while the listener was being set up: drop it rather than leaking a
      // subscription that outlives the component.
      if (cancelled) unlisten();
      else stop = unlisten;
    })();

    return () => {
      cancelled = true;
      stop?.();
    };
  }, [enqueueSnackbar, intl]);
}
