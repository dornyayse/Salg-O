import { QueryErrorResetBoundary } from "@tanstack/react-query";
import { Component, type ReactNode, Suspense } from "react";
import { FormattedMessage } from "react-intl";

import { DelayedFallback } from "@/components/DelayedFallback";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";

/**
 * Suspense plus an error boundary, which `useSuspenseQuery` needs to be usable.
 *
 * A suspending query has no `isPending` or `isError` to branch on: it suspends while
 * loading and *throws* when it fails, so both states have to be handled above it. Pairing
 * them in one component is what keeps every call site down to wrapping a section.
 *
 * Boundaries belong around sections rather than whole pages. A page-level boundary means
 * the slowest query on the page decides when anything appears; a per-section one lets the
 * parts arrive as they resolve, which is most of why this feels quicker.
 */
export function Boundary({
  children,
  fallback,
  renderError,
  afterError,
}: {
  children: ReactNode;
  /** Overrides the delayed spinner, e.g. with a skeleton matching the section. */
  fallback?: ReactNode;
  /**
   * Replaces the request error with something written for this page.
   *
   * For the few places where the failure *is* an answer rather than a fault. The public
   * results page is the one: a 404 there means the race is not published, which is a
   * sentence to write, not a status code to show a spectator beside a Try again button
   * that will fail identically.
   */
  renderError?: () => ReactNode;
  /** Said under the ordinary error and its Try again — a way on that does not replace them. */
  afterError?: ReactNode;
}) {
  return (
    <QueryErrorResetBoundary>
      {({ reset }) => (
        <ErrorBoundary onReset={reset} renderError={renderError} afterError={afterError}>
          <Suspense fallback={fallback ?? <DelayedFallback className="py-6" />}>
            {children}
          </Suspense>
        </ErrorBoundary>
      )}
    </QueryErrorResetBoundary>
  );
}

/**
 * Catches what a suspending query throws.
 *
 * `reset` comes from TanStack Query: without it, retrying would re-read the same failed
 * result from the cache and fail again identically.
 */
class ErrorBoundary extends Component<
  { children: ReactNode; onReset: () => void; renderError?: () => ReactNode; afterError?: ReactNode },
  { error: unknown }
> {
  constructor(props: {
    children: ReactNode;
    onReset: () => void;
    renderError?: () => ReactNode;
    afterError?: ReactNode;
  }) {
    super(props);
    this.state = { error: null };
  }

  static getDerivedStateFromError(error: unknown) {
    return { error };
  }

  render() {
    if (this.state.error != null) {
      if (this.props.renderError) return this.props.renderError();
      return (
        <div role="alert" className="grid justify-items-start gap-2 py-4">
          <RequestError error={this.state.error} />
          <Button
            size="sm"
            variant="outline"
            onClick={() => {
              this.props.onReset();
              this.setState({ error: null });
            }}
          >
            <FormattedMessage
              defaultMessage="Try again"
              description="Button retrying a failed section"
            />
          </Button>
          {this.props.afterError}
        </div>
      );
    }
    return this.props.children;
  }
}
