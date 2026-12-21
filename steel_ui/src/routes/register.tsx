import { useMutation } from "@tanstack/react-query";
import { createFileRoute, Link, useNavigate } from "@tanstack/react-router";
import { useEffect, useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { register, signInWithGoogle, useAuthUser } from "@/auth/useAuth";
import { signInWithApple } from "@/auth/apple";
import { AuthError } from "@/components/AuthError";
import { GoogleSignIn } from "@/components/GoogleSignIn";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import { Separator } from "@/components/ui/separator";
import { usePageTitle } from "@/lib/windowTitle";

/** Firebase's own minimum; enforced here so the user hears about it before submitting. */
const MIN_PASSWORD_LENGTH = 6;

export const Route = createFileRoute("/register")({
  head: () => ({ meta: [{ title: "Create an account · steel" }] }),
  component: RegisterPage,
});

function RegisterPage() {
  const intl = useIntl();
  usePageTitle([
    intl.formatMessage({
      defaultMessage: "Create an account",
      description: "Browser tab title of the registration page",
    }),
  ]);
  const navigate = useNavigate();
  const { user } = useAuthUser();

  const [name, setName] = useState("");
  const [email, setEmail] = useState("");
  const [password, setPassword] = useState("");

  // No retry, for the reason on the sign-in page.
  const create = useMutation({ mutationFn: () => register(email, password, name.trim()), retry: false });
  const google = useMutation({ mutationFn: signInWithGoogle, retry: false });
  const apple = useMutation({ mutationFn: signInWithApple, retry: false });

  // Firebase signs a new account in immediately, so this covers both paths.
  useEffect(() => {
    if (user) {
      navigate({ to: "/events" });
    }
  }, [user, navigate]);

  const busy = create.isPending || google.isPending || apple.isPending;
  const passwordTooShort = password.length > 0 && password.length < MIN_PASSWORD_LENGTH;

  return (
    <div className="mx-auto flex max-w-md flex-col px-6 py-16">
      <Card>
        <CardHeader>
          <CardTitle className="text-2xl">
            <FormattedMessage
              defaultMessage="Create your account"
              description="Registration page heading"
            />
          </CardTitle>
          <CardDescription>
            <FormattedMessage
              defaultMessage="Set up <app>Salg-O</app> for your club or event."
              description="Registration page subheading"
            />
          </CardDescription>
        </CardHeader>

        <CardContent className="grid gap-6">
          {/* Google has no separate sign-up: Firebase creates the account on first use. */}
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
              create.mutate();
            }}
          >
            <div className="grid gap-2">
              <Label htmlFor="register-name">
                <FormattedMessage
                  defaultMessage="Name"
                  description="Display name field label on registration"
                />
              </Label>
              <Input
                id="register-name"
                autoComplete="name"
                value={name}
                placeholder={intl.formatMessage({
                  defaultMessage: "Optional",
                  description: "Placeholder marking the name field as optional",
                })}
                onChange={(event) => setName(event.currentTarget.value)}
              />
            </div>

            <div className="grid gap-2">
              <Label htmlFor="register-email">
                <FormattedMessage defaultMessage="Email" description="Email field label" />
              </Label>
              <Input
                id="register-email"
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
              <Label htmlFor="register-password">
                <FormattedMessage defaultMessage="Password" description="Password field label" />
              </Label>
              <Input
                id="register-password"
                type="password"
                autoComplete="new-password"
                required
                minLength={MIN_PASSWORD_LENGTH}
                value={password}
                aria-invalid={passwordTooShort}
                onChange={(event) => setPassword(event.currentTarget.value)}
              />
              <p className="text-xs text-muted-foreground">
                <FormattedMessage
                  defaultMessage="At least {min} characters."
                  description="Password requirement hint"
                  values={{ min: MIN_PASSWORD_LENGTH }}
                />
              </p>
            </div>

            <Button type="submit" className="w-full" disabled={busy || passwordTooShort} loading={busy}>
              <FormattedMessage
                defaultMessage="Create account"
                description="Registration submit button"
              />
            </Button>
          </form>

          {create.isError ? <AuthError error={create.error} /> : null}
          {google.isError ? <AuthError error={google.error} /> : null}
        {apple.isError ? <AuthError error={apple.error} /> : null}

          <p className="text-center text-sm text-muted-foreground">
            <FormattedMessage
              defaultMessage="Already have an account? <a>Sign in</a>."
              description="Link from registration to sign-in"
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
    </div>
  );
}
