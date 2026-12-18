import { createContext, type ReactNode, useCallback, useContext, useMemo, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog";

/** What to say in the dialog. Only `title` is required. */
export interface ConfirmOptions {
  title: string;
  description?: string;
  /** Points listed under the description — what exactly the action will do. */
  items?: string[];
  /** Label of the confirming button. Defaults to "Confirm". */
  confirmLabel?: string;
  /**
   * Whether the action destroys something. Destructive actions get the red button;
   * merely significant ones (publishing, leaving) do not, so the colour keeps meaning
   * something.
   */
  destructive?: boolean;
}

type Ask = (options: ConfirmOptions) => Promise<boolean>;

const ConfirmContext = createContext<Ask | null>(null);

/**
 * Asks the user to confirm, resolving true if they do.
 *
 * A promise rather than a callback so a handler reads in the order it happens:
 * `if (!(await confirm(...))) return;` and then the action, instead of the action being
 * buried in a callback passed to a dialog.
 */
export function useConfirm(): Ask {
  const ask = useContext(ConfirmContext);
  if (!ask) {
    throw new Error("useConfirm needs a <ConfirmProvider> above it");
  }
  return ask;
}

interface PendingRequest extends ConfirmOptions {
  resolve: (confirmed: boolean) => void;
}

/**
 * Hosts the one confirmation dialog for the whole app.
 *
 * One dialog rather than one per call site: the wording changes, the behaviour must not.
 * `window.confirm` was doing this job in a few places, which looked like the browser
 * rather than the app and blocked the whole tab while open.
 */
export function ConfirmProvider({ children }: { children: ReactNode }) {
  const intl = useIntl();
  const [pending, setPending] = useState<PendingRequest | null>(null);

  const ask = useCallback<Ask>(
    (options) =>
      new Promise<boolean>((resolve) => {
        setPending({ ...options, resolve });
      }),
    [],
  );

  const settle = (confirmed: boolean) => {
    pending?.resolve(confirmed);
    setPending(null);
  };

  const value = useMemo(() => ask, [ask]);

  return (
    <ConfirmContext.Provider value={value}>
      {children}
      <AlertDialog
        open={pending !== null}
        // Dismissing by escape or clicking away is a decision too: it means no.
        onOpenChange={(open) => {
          if (!open) settle(false);
        }}
      >
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>{pending?.title}</AlertDialogTitle>
            {pending?.description ? (
              <AlertDialogDescription>{pending.description}</AlertDialogDescription>
            ) : null}
            {pending?.items?.length ? (
              <ul className="list-disc space-y-1 pl-5 text-left text-sm">
                {pending.items.map((item) => (
                  <li key={item}>{item}</li>
                ))}
              </ul>
            ) : null}
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel onClick={() => settle(false)}>
              <FormattedMessage
                defaultMessage="Cancel"
                description="Dismisses a confirmation dialog without acting"
              />
            </AlertDialogCancel>
            {/* The `variant` prop, not a `buttonVariants()` string through `className`.
                `AlertDialogAction` renders a `<Button asChild>`, and Radix's Slot merges the
                two class lists by concatenating them — no tailwind-merge — so the element
                carried `bg-primary` *and* `bg-destructive` and the stylesheet's own order
                decided which won. It was the primary one, so every destructive confirmation
                in the application showed a friendly green button on the press that destroys
                something. */}
            <AlertDialogAction
              variant={pending?.destructive ? "destructive" : "default"}
              onClick={() => settle(true)}
            >
              {pending?.confirmLabel ??
                intl.formatMessage({
                  defaultMessage: "Confirm",
                  description: "Default label of the confirming button",
                })}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </ConfirmContext.Provider>
  );
}
