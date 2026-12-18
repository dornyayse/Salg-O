import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type CreatedAccount, useCreateAccount } from "@/api/superAdmin";
import { statusOf } from "@/api/retry";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/**
 * Making somebody an account, one at a time.
 *
 * For the person who has to time the race on Saturday, has no account, will not make one on
 * a phone in a car park, and cannot use Google because the club laptop signs in as the club.
 * The event passphrase covers the helper who only needs to exist for one afternoon; this
 * covers the person who needs an account of their own — see `steel_event::firebase_accounts`
 * for why those are different problems.
 *
 * # The password is shown once, on purpose
 *
 * It was typed or generated here, so the browser already has it, and the administrator has
 * to be able to read it out or paste it into a message — nobody can be sent a password they
 * were never shown. It is never read back from the server, which does not have it either.
 * Closing the dialog is what ends its life on this screen.
 */
export function CreateAccountDialog() {
  const [open, setOpen] = useState(false);

  return (
    <Dialog
      open={open}
      onOpenChange={(next) => {
        setOpen(next);
      }}
    >
      <DialogTrigger asChild>
        <Button size="sm">
          <FormattedMessage
            defaultMessage="New user"
            description="Button opening the create-user dialog on the admin user list"
          />
        </Button>
      </DialogTrigger>
      <DialogContent>
        {/* Remounted per opening, so a closed dialog leaves no password in a React state
            somewhere off screen, and so reopening never shows the last person's details. */}
        {open ? <AccountForm onDone={() => setOpen(false)} /> : null}
      </DialogContent>
    </Dialog>
  );
}

/** Mirrors `steel_event::firebase_accounts::MIN_PASSWORD`, which is the rule enforced. */
const MIN_PASSWORD = 8;

/**
 * A password worth the one time it is shown.
 *
 * Words rather than characters: it gets read down a phone or typed off a screen by somebody
 * who did not choose it, and `Kx7#mQ` is where that goes wrong. Four words out of this list
 * with a number is far beyond anything a Firebase account is going to be attacked with, and
 * it survives being spelled out loud.
 *
 * `crypto.getRandomValues` rather than `Math.random`, which is not required for a password
 * of this length but costs nothing and stops the question being asked.
 */
const WORDS = [
  "alma",
  "erdo",
  "hegyi",
  "kek",
  "lampa",
  "napos",
  "orom",
  "patak",
  "rigo",
  "sarga",
  "tavasz",
  "urhajo",
  "vidam",
  "zold",
  "barna",
  "csillag",
  "delelo",
  "esti",
  "futo",
  "gyors",
  "hajnal",
  "iranytu",
  "jelzo",
  "kerek",
  "level",
  "morze",
  "nyari",
  "oszi",
  "porond",
  "rajt",
  "szikla",
  "terkep",
];

function generatePassword(): string {
  const picks = new Uint32Array(5);
  crypto.getRandomValues(picks);
  const words = Array.from(picks.slice(0, 4), (n) => WORDS[n % WORDS.length]);
  return `${words.join("-")}-${picks[4] % 100}`;
}

function AccountForm({ onDone }: { onDone: () => void }) {
  const intl = useIntl();
  const create = useCreateAccount();

  const [email, setEmail] = useState("");
  const [name, setName] = useState("");
  const [password, setPassword] = useState(generatePassword);
  const [verified, setVerified] = useState(false);
  const [made, setMade] = useState<CreatedAccount | null>(null);

  // A 404 is the deployment saying it has no service-account key, because the route is not
  // mounted without one. Everything else is a sentence the server wrote for this reader.
  const notOffered = statusOf(create.error) === 404;

  if (made) {
    return <Made account={made} password={password} onDone={onDone} />;
  }

  const tooShort = password.length > 0 && password.length < MIN_PASSWORD;

  return (
    <form
      className="grid gap-4"
      onSubmit={(event) => {
        event.preventDefault();
        create.mutate(
          {
            email: email.trim(),
            password,
            display_name: name.trim() || undefined,
            email_verified: verified,
          },
          { onSuccess: setMade },
        );
      }}
    >
      <DialogHeader>
        <DialogTitle>
          <FormattedMessage
            defaultMessage="Create a user"
            description="Heading of the create-user dialog"
          />
        </DialogTitle>
        <DialogDescription>
          <FormattedMessage
            defaultMessage="An email-and-password account in Firebase, for somebody who has none. They sign in like anybody else afterwards."
            description="Explains what creating a user does"
          />
        </DialogDescription>
      </DialogHeader>

      <div className="grid gap-2">
        <Label htmlFor="new-user-email">
          <FormattedMessage
            defaultMessage="Email address"
            description="Label of the new user's email field"
          />
        </Label>
        <Input
          id="new-user-email"
          type="email"
          required
          autoComplete="off"
          value={email}
          onChange={(event) => setEmail(event.currentTarget.value)}
          placeholder="anna@club.hu"
        />
      </div>

      <div className="grid gap-2">
        <Label htmlFor="new-user-name">
          <FormattedMessage
            defaultMessage="Name (optional)"
            description="Label of the new user's display name field"
          />
        </Label>
        <Input
          id="new-user-name"
          autoComplete="off"
          value={name}
          onChange={(event) => setName(event.currentTarget.value)}
          placeholder={intl.formatMessage({
            defaultMessage: "Anna Kovács",
            description: "Placeholder of the new user's name field",
          })}
        />
      </div>

      <div className="grid gap-2">
        <Label htmlFor="new-user-password">
          <FormattedMessage
            defaultMessage="Password"
            description="Label of the new user's password field"
          />
        </Label>
        <div className="flex gap-2">
          {/* Shown rather than masked: the administrator is going to have to pass it on,
              and a dot-filled box they cannot read helps nobody here. */}
          <Input
            id="new-user-password"
            required
            autoComplete="off"
            spellCheck={false}
            className="font-mono"
            value={password}
            onChange={(event) => setPassword(event.currentTarget.value)}
          />
          <Button
            type="button"
            variant="outline"
            className="shrink-0"
            onClick={() => setPassword(generatePassword())}
          >
            <FormattedMessage
              defaultMessage="Generate"
              description="Button making up a password for the new user"
            />
          </Button>
        </div>
        <p className="text-xs text-muted-foreground">
          {tooShort ? (
            <FormattedMessage
              defaultMessage="At least {min} characters."
              description="The password rule, while the typed password is shorter"
              values={{ min: MIN_PASSWORD }}
            />
          ) : (
            <FormattedMessage
              defaultMessage="Shown once, here. Pass it on before closing this — <app>Salg-O</app> does not keep it."
              description="Warns that the password cannot be read again"
            />
          )}
        </p>
      </div>

      <label className="flex items-start gap-2 text-sm">
        <input
          type="checkbox"
          className="mt-0.5"
          checked={verified}
          onChange={(event) => setVerified(event.currentTarget.checked)}
        />
        <span>
          <FormattedMessage
            defaultMessage="Mark the address as verified"
            description="Checkbox marking the new account's email as verified"
          />
          <span className="block text-xs text-muted-foreground">
            {/* Not cosmetic: STEEL_SUPER_ADMIN_EMAILS only matches verified addresses, so
                this decides whether an entry there would ever apply to this account. */}
            <FormattedMessage
              defaultMessage="Nobody has proven this address. Only tick it if you know it is theirs — administrator access granted by email address depends on it."
              description="Explains what marking an address verified means"
            />
          </span>
        </span>
      </label>

      {notOffered ? (
        <p role="alert" className="text-sm text-destructive">
          <FormattedMessage
            defaultMessage="This deployment cannot create accounts: it has no Firebase service-account key configured."
            description="Shown when the deployment has no service-account key"
          />
        </p>
      ) : (
        <RequestError error={create.error} />
      )}

      <DialogFooter>
        <Button type="button" variant="ghost" onClick={onDone}>
          <FormattedMessage
            defaultMessage="Cancel"
            description="Button closing the create-user dialog without creating anything"
          />
        </Button>
        <Button type="submit" disabled={create.isPending || tooShort || !email.trim()} loading={create.isPending}>
          <FormattedMessage
            defaultMessage="Create the account"
            description="Submit button of the create-user dialog"
          />
        </Button>
      </DialogFooter>
    </form>
  );
}

/**
 * What now exists, and the one thing that has to leave this screen with somebody.
 *
 * The uid is here because it is what `STEEL_SUPER_ADMIN_UIDS`, every membership list and
 * every change entry is written in — an administrator who has just made an account for a
 * colleague is often two minutes away from needing it.
 */
function Made({
  account,
  password,
  onDone,
}: {
  account: CreatedAccount;
  password: string;
  onDone: () => void;
}) {
  return (
    <div className="grid gap-4">
      <DialogHeader>
        <DialogTitle>
          <FormattedMessage
            defaultMessage="The account exists"
            description="Heading shown after a user was created"
          />
        </DialogTitle>
        <DialogDescription>
          {/* It is on the list straight away now, marked as not signed in yet — steel
              records the profile as it creates the account. Worth saying, because the
              row's "first seen" column is a made-at time until somebody turns up. */}
          <FormattedMessage
            defaultMessage="They can sign in now, and they are already on the list below, marked as not signed in yet."
            description="Says the created account is on the list already"
          />
        </DialogDescription>
      </DialogHeader>

      <dl className="grid gap-2 rounded-md border p-3 text-sm">
        <Field
          label={
            <FormattedMessage
              defaultMessage="Email"
              description="Label of the created account's address"
            />
          }
          value={account.email}
        />
        <Field
          label={
            <FormattedMessage
              defaultMessage="Password"
              description="Label of the created account's password"
            />
          }
          value={password}
        />
        <Field
          label={
            <FormattedMessage
              defaultMessage="uid"
              description="Label of the created account's Firebase uid"
            />
          }
          value={account.uid}
        />
      </dl>

      <DialogFooter>
        <Button onClick={onDone}>
          <FormattedMessage
            defaultMessage="Done"
            description="Button closing the dialog after a user was created"
          />
        </Button>
      </DialogFooter>
    </div>
  );
}

function Field({ label, value }: { label: React.ReactNode; value: string }) {
  return (
    <div className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
      <dt className="w-20 shrink-0 text-xs text-muted-foreground">{label}</dt>
      <dd className="min-w-0 flex-1 font-mono text-sm break-all select-all">{value}</dd>
    </div>
  );
}
