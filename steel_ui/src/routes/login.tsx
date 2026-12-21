import { useHydrated } from "@/lib/useHydrated";
import { useMutation } from "@tanstack/react-query";
import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import {
  completeEmailLinkSignIn,
  isEmailSignInLink,
  rememberedLinkEmail,
  sendEmailSignInLink,
  signIn,
  signInWithGoogle,
  useAuthUser,
} from "@/auth/useAuth";
import { somewhereHere } from "@/auth/afterSignIn";
import { signInWithApple } from "@/auth/apple";
import { AuthError } from "@/components/AuthError";
import { GoogleSignIn } from "@/components/GoogleSignIn";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Separator } from "@/components/ui/separator";
import { usePageTitle } from "@/lib/windowTitle";

export const Route = createFileRoute("/login")({
  head: () => ({ meta: [{ title: "Sign in · steel" }] }),
  // Where to go once signed in, for a page that sent somebody here to do it.
  validateSearch: (search: Record<string, unknown>): { next?: string } =>
    typeof search.next === "string" ? { next: search.next } : {},
  component: LoginPage,
});

function LoginPage() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Sign in",
      description: "Browser tab title of the sign-in page",
    }),
  ]);
  const navigate = useNavigate();
  const { user } = useAuthUser();
  const { next } = Route.useSearch();

  // Set on mount: whether the page was opened by following an emailed sign-in link.
  // Deferred to an effect because it reads window.location, which SSR does not have.
  const arrivedViaLink = useHydrated() && isEmailSignInLink(window.location.href);

  // Redirect once signed in, whichever method got us there.
  useEffect(() => {
    if (user) {
      // Back to whatever sent them here — the approval page, most of the time, which is
      // reached by somebody who has just been told to open the site and sign in. Landing
      // them on the status page instead meant losing the code they were holding.
      navigate({ to: somewhereHere(next) });
    }
  }, [user, next, navigate]);

  return (
    <div className="mx-auto flex max-w-md flex-col px-6 py-16">
      {arrivedViaLink ? <CompleteLinkCard /> : <SignInCard />}
    </div>
  );
}

/** The normal sign-in card: Google, password, or request a sign-in link. */
function SignInCard() {
  const intl = useIntl();
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");

  // `retry: false` on every sign-in. The default retries an error with no HTTP status once,
  // which is every one of these: a failed Google sign-in silently started a second one —
  // a second browser tab, another five-minute wait — and the reason was never shown.
  const login = useMutation({ mutationFn: () => signIn(email, password), retry: false });
  const google = useMutation({ mutationFn: signInWithGoogle, retry: false });
  const apple = useMutation({ mutationFn: signInWithApple, retry: false });
  const emailLink = useMutation({
    retry: false,
    // The link must land back on this page, on an authorized domain.
    mutationFn: () => sendEmailSignInLink(email, `${window.location.origin}/login`),
  });

  const busy = login.isPending || google.isPending || emailLink.isPending || apple.isPending;

  if (emailLink.isSuccess) {
    return (
      <Card>
        <CardHeader>
          <CardTitle className="text-2xl">
            <FormattedMessage
              defaultMessage="Check your email"
              description="Heading after a sign-in link was sent"
            />
          </CardTitle>
          <CardDescription>
            <FormattedMessage
              defaultMessage="We sent a sign-in link to {email}. Open it on this device to finish signing in."
              description="Body after a sign-in link was sent"
              values={{ email: <span className="font-medium">{email}</span> }}
            />
          </CardDescription>
        </CardHeader>
        <CardContent>
          <Button variant="outline" className="w-full" onClick={() => emailLink.reset()}>
            <FormattedMessage
              defaultMessage="Use a different method"
              description="Button returning from the link-sent screen to the sign-in form"
            />
          </Button>
        </CardContent>
      </Card>
    );
  }

  return (
    <Card>
      <CardHeader>
        <CardTitle className="text-2xl">
          <FormattedMessage defaultMessage="Welcome back" description="Sign-in page heading" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Sign in to your <app>Salg-O</app> account."
            description="Sign-in page subheading"
          />
        </CardDescription>
      </CardHeader>

      <CardContent className="grid gap-6">
        <GoogleSignIn onClick={() => google.mutate()} onApple={() => apple.mutate()} disabled={busy}>
          <FormattedMessage
            defaultMessage="Continue with Google"
            description="Google sign-in button label"
          />
        </GoogleSignIn>

        <div className="flex items-center gap-3">
          <Separator className="flex-1" />
          <span className="text-xs text-muted-foreground uppercase">
            <FormattedMessage
              defaultMessage="or"
              description="Divider between Google and email sign-in"
            />
          </span>
          <Separator className="flex-1" />
        </div>

        <form
          className="grid gap-4"
          onSubmit={(event) => {
            event.preventDefault();
            login.mutate();
          }}
        >
          <div className="grid gap-2">
            <Label htmlFor="login-email">
              <FormattedMessage defaultMessage="Email" description="Email field label" />
            </Label>
            <Input
              id="login-email"
              type="email"
              autoComplete="email"
              required
              value={email}
              placeholder={intl.formatMessage({
                defaultMessage: "you@example.com",
                description: "Email field placeholder",
              })}
              onChange={(event) => setEmail(event.currentTarget.value)}
            />
          </div>

          <div className="grid gap-2">
            <Label htmlFor="login-password">
              <FormattedMessage defaultMessage="Password" description="Password field label" />
            </Label>
            <Input
              id="login-password"
              type="password"
              autoComplete="current-password"
              value={password}
              onChange={(event) => setPassword(event.currentTarget.value)}
            />
          </div>

          <Button type="submit" className="w-full" disabled={busy || !password}>
            <FormattedMessage defaultMessage="Sign in" description="Sign-in submit button" />
          </Button>
        </form>

        {/* Passwordless: reuses the email above, so no password is needed. */}
        <Button
          type="button"
          variant="ghost"
          className="w-full"
          disabled={busy || !email}
          onClick={() => emailLink.mutate()}
        >
          <FormattedMessage
            defaultMessage="Email me a sign-in link instead"
            description="Button requesting a passwordless email sign-in link"
          />
        </Button>

        {login.isError ? <AuthError error={login.error} /> : null}
        {google.isError ? <AuthError error={google.error} /> : null}
        {apple.isError ? <AuthError error={apple.error} /> : null}
        {emailLink.isError ? <AuthError error={emailLink.error} /> : null}

        <p className="text-center text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="No account yet? <a>Create one</a>."
            description="Link from sign-in to registration"
            values={{
              a: (chunks) => (
                <Link to="/register" className="text-primary underline underline-offset-4">
                  {chunks}
                </Link>
              ),
            }}
          />
        </p>
      </CardContent>
    </Card>
  );
}

/**
 * Shown when the page was opened from an emailed sign-in link.
 *
 * Firebase asks for the address again when completing, so a leaked link is not enough
 * on its own. If it was requested in this browser the address is remembered and the
 * sign-in completes without asking.
 */
function CompleteLinkCard() {
  const intl = useIntl();
  const [email, setEmail] = useState("");
  // Asked for only when no address was remembered from sending the link.
  const [needsEmail] = useState(() => !rememberedLinkEmail());

  const complete = useMutation({
    retry: false,
    mutationFn: (address: string) => completeEmailLinkSignIn(window.location.href, address),
  });

  // Try the remembered address once; only prompt when there isn't one.
  useEffect(() => {
    const remembered = rememberedLinkEmail();
    if (remembered) complete.mutate(remembered);
    // Intentionally once on mount: re-running would re-submit the link.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <Card>
      <CardHeader>
        <CardTitle className="text-2xl">
          <FormattedMessage
            defaultMessage="Finishing sign-in"
            description="Heading while completing an email link sign-in"
          />
        </CardTitle>
        <CardDescription>
          {needsEmail ? (
            <FormattedMessage
              defaultMessage="Confirm the email address this link was sent to."
              description="Prompt when the address was not remembered in this browser"
            />
          ) : (
            <FormattedMessage
              defaultMessage="One moment…"
              description="Shown while the sign-in link is being verified"
            />
          )}
        </CardDescription>
      </CardHeader>

      <CardContent className="grid gap-4">
        {needsEmail || complete.isError ? (
          <form
            className="grid gap-4"
            onSubmit={(event) => {
              event.preventDefault();
              complete.mutate(email);
            }}
          >
            <div className="grid gap-2">
              <Label htmlFor="complete-email">
                <FormattedMessage defaultMessage="Email" description="Email field label" />
              </Label>
              <Input
                id="complete-email"
                type="email"
                autoComplete="email"
                required
                value={email}
                placeholder={intl.formatMessage({
                  defaultMessage: "you@example.com",
                  description: "Email field placeholder",
                })}
                onChange={(event) => setEmail(event.currentTarget.value)}
              />
            </div>
            <Button type="submit" className="w-full" disabled={complete.isPending || !email} loading={complete.isPending}>
              <FormattedMessage
                defaultMessage="Continue"
                description="Submit button completing an email link sign-in"
              />
            </Button>
          </form>
        ) : null}

        {complete.isError ? <AuthError error={complete.error} /> : null}

        <p className="text-center text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="<a>Back to sign in</a>"
            description="Link back to the sign-in form from the link-completion screen"
            values={{
              a: (chunks) => (
                <Link to="/login" className="text-primary underline underline-offset-4">
                  {chunks}
                </Link>
              ),
            }}
          />
        </p>
      </CardContent>
    </Card>
  );
}
