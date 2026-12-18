import * as React from "react";

/**
 * Where a popper should be portalled to, when something above it has locked scrolling.
 *
 * # The bug this exists for
 *
 * A modal dialog stops the page behind it from scrolling, and the way that is done —
 * `react-remove-scroll`, inside Radix's Dialog — is a listener on the document that cancels
 * wheel events whose target is not inside the dialog's own element. Anything portalled to
 * `document.body` is, by construction, not inside it. So a popover opened from within a
 * dialog renders in the right place, opens, highlights, takes the keyboard — and silently
 * refuses the mouse wheel, because the wheel event is cancelled before it reaches the list.
 *
 * It was found on the picker that says whose run a card was: a finish with two hundred
 * entries, a list that scrolls by keyboard and by dragging and not by the wheel, which is
 * the one way anybody reaches for first.
 *
 * # Why a context rather than a prop
 *
 * The component that has the problem is the popover, and the component that knows the answer
 * is the dialog three levels above it — with everything in between being whatever screen
 * happened to be built. Threading a `container` prop through those would mean every future
 * dialog remembering to do it, and the failure when somebody forgets is invisible until a
 * list gets long enough to need scrolling.
 *
 * So the dialog publishes its own element here, and the poppers read it. Inside a dialog
 * they portal into the dialog; everywhere else the context is empty, they portal to the body
 * as before, and nothing changes.
 */
const PortalTarget = React.createContext<HTMLElement | null>(null);

export function PortalTargetProvider({
  value,
  children,
}: {
  value: HTMLElement | null;
  children: React.ReactNode;
}) {
  return <PortalTarget.Provider value={value}>{children}</PortalTarget.Provider>;
}

/**
 * The element to portal into, or `undefined` for Radix's default (the body).
 *
 * `undefined` rather than `null` deliberately: Radix treats `null` as "no container yet" and
 * renders nothing, so a popper would vanish on the first paint after the dialog mounts.
 */
export function usePortalTarget(): HTMLElement | undefined {
  return React.useContext(PortalTarget) ?? undefined;
}
