import { useStateFrom } from "@/lib/useStateFrom";
import { PlusIcon, Trash2Icon, UploadIcon } from "lucide-react";
import { useRef } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { type SiCard, nicknameFrom, useMyAvatarVersion, useMyDetails, useSaveMyDetails, useSetMyAvatar } from "@/api/person";
import { useAuthUser } from "@/auth/useAuth";
import { Avatar } from "@/components/AccountMenu";
import { RequestError } from "@/components/RequestError";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";

/**
 * Who a person is in steel (`steel_event::person`): their name, a nickname with its tag, their
 * picture and their SI cards. `docs/ACTING_AS.md`, *People and organisations*.
 */
export function ProfileDetails() {
  return (
    <div className="grid gap-4">
      <PictureCard />
      <NameCard />
      <CardsCard />
    </div>
  );
}

function PictureCard() {
  const { user } = useAuthUser();
  const version = useMyAvatarVersion();
  const set = useSetMyAvatar();
  const input = useRef<HTMLInputElement>(null);
  if (!user) return null;
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Picture" description="Profile: heading of the picture card" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Shown beside your name. Without one, your Gravatar is shown if you have one, else your initials."
            description="Profile: what the picture is"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="flex flex-wrap items-center gap-4">
        <Avatar user={user} version={version.data ?? null} className="size-16 text-lg" />
        <input
          ref={input}
          type="file"
          accept="image/jpeg,image/png,image/webp"
          className="hidden"
          onChange={(e) => {
            const file = e.currentTarget.files?.[0];
            if (file) set.mutate(file);
            e.currentTarget.value = "";
          }}
        />
        <Button type="button" variant="outline" disabled={set.isPending} onClick={() => input.current?.click()}>
          <UploadIcon aria-hidden />
          <FormattedMessage defaultMessage="Upload a picture" description="Profile: choose a picture to upload" />
        </Button>
        {version.data ? (
          <Button type="button" variant="ghost" disabled={set.isPending} onClick={() => set.mutate(null)}>
            <Trash2Icon aria-hidden />
            <FormattedMessage defaultMessage="Remove" description="Profile: remove the uploaded picture" />
          </Button>
        ) : null}
        {set.isError ? <RequestError error={set.error} /> : null}
      </CardContent>
    </Card>
  );
}

function NameCard() {
  const intl = useIntl();
  const details = useMyDetails();
  const save = useSaveMyDetails();
  // The form follows what is stored whenever that arrives or changes.
  const [draft, setDraft] = useStateFrom(
    {
      first_name: details.data?.first_name ?? "",
      last_name: details.data?.last_name ?? "",
      nickname: details.data && !details.data.nickname_from_name ? details.data.nickname : "",
    },
    details.data,
  );
  if (!details.data) return null;
  const made = nicknameFrom(draft.first_name, draft.last_name);
  const shown = draft.nickname.trim() || made;
  const dirty =
    draft.first_name !== details.data.first_name ||
    draft.last_name !== details.data.last_name ||
    draft.nickname !== (details.data.nickname_from_name ? "" : details.data.nickname);
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Name" description="Profile: heading of the name card" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage
            defaultMessage="Your nickname is your family name and first name run together unless you choose another. The number after it tells you apart from others of the same nickname."
            description="Profile: how the nickname is made"
          />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-3">
        <div className="grid gap-3 sm:grid-cols-2">
          <div className="grid gap-1">
            <Label htmlFor="last-name">
              <FormattedMessage defaultMessage="Family name" description="Profile: the family name field" />
            </Label>
            <Input id="last-name" value={draft.last_name} maxLength={60} onChange={(e) => setDraft((d) => ({ ...d, last_name: e.target.value }))} />
          </div>
          <div className="grid gap-1">
            <Label htmlFor="first-name">
              <FormattedMessage defaultMessage="First name" description="Profile: the first name field" />
            </Label>
            <Input id="first-name" value={draft.first_name} maxLength={60} onChange={(e) => setDraft((d) => ({ ...d, first_name: e.target.value }))} />
          </div>
        </div>
        <div className="grid gap-1">
          <Label htmlFor="nickname">
            <FormattedMessage defaultMessage="Nickname" description="Profile: the nickname field" />
          </Label>
          <Input
            id="nickname"
            value={draft.nickname}
            maxLength={32}
            placeholder={made || intl.formatMessage({ defaultMessage: "One word", description: "Profile: placeholder of an empty nickname" })}
            onChange={(e) => setDraft((d) => ({ ...d, nickname: e.target.value.replace(/[\s#]/g, "") }))}
          />
          {shown ? (
            <p className="text-xs text-muted-foreground">
              <FormattedMessage
                defaultMessage="Shown as {handle}"
                description="Profile: how the nickname and its tag are shown"
                values={{
                  handle: (
                    <span className="font-mono text-foreground">
                      {shown}#{!dirty && details.data.tag ? details.data.tag : "…"}
                    </span>
                  ),
                }}
              />
            </p>
          ) : null}
        </div>
        <div>
          <Button
            type="button"
            disabled={!dirty || save.isPending}
            onClick={() => save.mutate({ ...draft, si_cards: details.data!.si_cards })}
          >
            <FormattedMessage defaultMessage="Save" description="Saves the public profile settings" />
          </Button>
        </div>
        {save.isError ? <RequestError error={save.error} /> : null}
      </CardContent>
    </Card>
  );
}

function CardsCard() {
  const intl = useIntl();
  const details = useMyDetails();
  const save = useSaveMyDetails();
  const [cards, setCards] = useStateFrom<SiCard[]>(details.data?.si_cards ?? [], details.data);
  if (!details.data) return null;
  const valid = cards.every((c) => /^\d{1,9}$/.test(c.number.trim()));
  const dirty = JSON.stringify(cards) !== JSON.stringify(details.data.si_cards);
  return (
    <Card>
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="My SI cards" description="Profile: heading of the SI cards card" />
        </CardTitle>
        <CardDescription>
          <FormattedMessage defaultMessage="The SI cards you run with." description="Profile: what the SI cards list is" />
        </CardDescription>
      </CardHeader>
      <CardContent className="grid gap-2">
        {cards.map((card, i) => (
          <div key={i} className="flex flex-wrap items-center gap-2">
            <Input
              className="w-36 font-mono"
              inputMode="numeric"
              value={card.number}
              aria-label={intl.formatMessage({ defaultMessage: "Card number", description: "Profile: an SI card's number" })}
              onChange={(e) => setCards((all) => all.map((c, j) => (j === i ? { ...c, number: e.target.value.replace(/\D/g, "") } : c)))}
            />
            <Input
              className="min-w-0 flex-1"
              value={card.label}
              maxLength={40}
              placeholder={intl.formatMessage({ defaultMessage: "Label (SIAC, old one…)", description: "Profile: placeholder of an SI card's label" })}
              aria-label={intl.formatMessage({ defaultMessage: "Label", description: "Profile: an SI card's label" })}
              onChange={(e) => setCards((all) => all.map((c, j) => (j === i ? { ...c, label: e.target.value } : c)))}
            />
            <Button
              type="button"
              variant="ghost"
              size="icon"
              aria-label={intl.formatMessage({ defaultMessage: "Remove the card", description: "Profile: remove an SI card" })}
              onClick={() => setCards((all) => all.filter((_, j) => j !== i))}
            >
              <Trash2Icon aria-hidden />
            </Button>
          </div>
        ))}
        <div className="flex flex-wrap gap-2">
          <Button type="button" variant="outline" disabled={cards.length >= 20} onClick={() => setCards((all) => [...all, { number: "", label: "" }])}>
            <PlusIcon aria-hidden />
            <FormattedMessage defaultMessage="Add a card" description="Profile: add an SI card" />
          </Button>
          <Button
            type="button"
            disabled={!dirty || !valid || save.isPending}
            onClick={() =>
              save.mutate({
                first_name: details.data!.first_name,
                last_name: details.data!.last_name,
                nickname: details.data!.nickname_from_name ? "" : details.data!.nickname,
                si_cards: cards,
              })
            }
          >
            <FormattedMessage defaultMessage="Save" description="Saves the public profile settings" />
          </Button>
        </div>
        {save.isError ? <RequestError error={save.error} /> : null}
      </CardContent>
    </Card>
  );
}
