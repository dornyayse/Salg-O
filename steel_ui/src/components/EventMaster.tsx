import { can, environment, onAMachine } from "@/lib/environment";
import { BellOff, Laptop, Cloud, CloudOff, RefreshCw, GitMerge } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, FormattedRelativeTime, useIntl } from "react-intl";

import { canAdminister, canManage, type EventSummary } from "@/api/events";
import {
  useDecideIntent,
  useEventConflicts,
  useEventFollowers,
  useEventMaster,
  useReleaseMaster,
  useSetCloudChanges,
  useTakeEvent,
  type ChangeIntent,
  type Follower,
  machineLabel,
} from "@/api/master";
import { useAllowNotifications, useKeepRunningStatus } from "@/api/keepRunning";
import { useConfirm } from "@/components/Confirm";
import { MachinePass } from "@/components/MachinePass";
import { MasterTransition } from "@/components/MasterTransition";
import { RequestError } from "@/components/RequestError";
import { UserLabel } from "@/components/UserLabel";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card";
import { cn } from "@/lib/utils";

/**
 * Which machine is running this event, on the page a competition opens on.
 *
 * Deliberately prominent rather than tucked into settings. While a machine holds the
 * claim, everyone else's changes stop being written where they were typed and start
 * being sent to it — that is a different mental model for the person using the page, and
 * they have to be told, not left to notice.
 */
export function EventMasterCard({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const state = useEventMaster(event.id);
  const release = useReleaseMaster();
  // The window following the race back to the cloud, once asked — see `MasterTransition`.
  const [moving, setMoving] = useState<"return" | "force" | null>(null);
  const startRelease = (force: boolean) => {
    setMoving(force ? "force" : "return");
    release.mutate({ eventId: event.id, instanceId: master?.instance_id, force });
  };

  const master = state.data?.master ?? null;

  /**
   * Whether the machine answering this page is the one running the race.
   *
   * `is_master` is "is the server that answered the master", and which server answered is
   * decided by the event's placement (`api/client`): inside the app a race this machine
   * runs is answered *here*, so a `true` means **this machine**. In a browser on the
   * deployment the answer comes from the cloud, which is never a master, so it is `false`
   * there whoever holds the claim — which is exactly right, because from there the machine
   * running the race is always somebody else's.
   */
  const runningHere = Boolean(state.data?.is_master);
  /** A browser on the deployment, which is the only place a race can be taken *back*. */
  const inTheCloud = environment() === "ONLINE";
  /**
   * Silent long enough that a manager may take the race off it — `TAKEOVER_AFTER_SECONDS`.
   * Never the machine answering: it cannot be quiet to itself.
   */
  const quiet = Boolean(master && !runningHere && (master.heard_seconds_ago ?? 0) >= TAKEOVER_AFTER_SECONDS);

  const releaseIt = async (force: boolean) => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Take this event back from that machine?",
        description: "Title of the forced-release confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage:
          "It is still reporting in, so it is probably still being used. Anything it has not yet sent up will be refused when it tries — that machine keeps those changes and can offer to hand them on, but somebody has to be sitting at it.",
        description: "Body of the forced-release confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Take it back",
        description: "Forced release button",
      }),
      destructive: true,
    });
    if (ok) startRelease(force);
  };

  /**
   * Hand this machine's own claim back, from the machine holding it.
   *
   * Not forced, because there is nobody to overrule: this is the machine, and the question
   * is only whether somebody meant to press it mid-race. Confirmed for that reason alone —
   * nothing is lost, but everyone's writes move to the cloud from the next one.
   */
  const giveItBack = async () => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Give this event back to the cloud?",
        description: "Title of the hand-back confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage:
          "This machine sends everything it holds up to the cloud, then stops being the one everything is written to, and everyone writes to the cloud again. Nothing can be changed for the few seconds that takes. This machine keeps its copy — but if the race is still running, it will stop working when the venue's connection does.",
        description: "Body of the hand-back confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Give it back",
        description: "Hand-back confirmation button",
      }),
    });
    if (ok) startRelease(false);
  };

  /**
   * Ask for the race back from a browser anywhere. The machine running it sends everything
   * up and lets go on its next pass, so nothing is left on it — the ordinary way to end a
   * loan from the cloud. Forcing is the other button, for a machine that cannot answer.
   */
  const askItBack = async () => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Ask for the race back?",
        description: "Title of the confirmation asking the machine running the race to give it back",
      }),
      description: intl.formatMessage({
        defaultMessage:
          "{machine} sends everything it holds up to the cloud and then lets go. Nothing can be changed for the few seconds that takes, and after it everyone writes to the cloud again.",
        description: "Body of the confirmation asking the machine running the race to give it back",
      }, { machine: master ? machineLabel(master) : "" }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Ask for it back",
        description: "Button asking the machine running the race to give it back",
      }),
    });
    if (ok) startRelease(false);
  };

  return (
    <>
    {moving ? (
      <MasterTransition
        eventId={event.id}
        kind={moving}
        requested={release.isSuccess}
        error={release.error}
        onClose={() => {
          setMoving(null);
          release.reset();
        }}
      />
    ) : null}
    <Card className={cn(master && "border-primary/40")}>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          {master ? (
            <Laptop className="size-4" aria-hidden />
          ) : (
            <Cloud className="size-4" aria-hidden />
          )}
          <FormattedMessage
            defaultMessage="Running this event"
            description="Heading of the event mastership card"
          />
        </CardTitle>
        <CardDescription>
          {master && runningHere ? (
            <FormattedMessage
              defaultMessage="This event is running on this machine. Changes made here are written here, and sent up to the cloud as they go."
              description="Shown on the machine that is running the event"
            />
          ) : master ? (
            <FormattedMessage
              defaultMessage="Changes to entries, start lists and results go to this machine. It sends them up as it goes."
              description="Explains what it means that a machine is running the event"
            />
          ) : (
            <FormattedMessage
              defaultMessage="No machine is running this event now, so everything is written straight to the cloud."
              description="Explains the unmastered state"
            />
          )}
        </CardDescription>
      </CardHeader>

      <CardContent className="grid gap-3">
        {master && runningHere ? <PhoneNotificationOff /> : null}
        {master ? (
          <div className="grid gap-1.5 rounded-md border bg-muted/40 px-3 py-2.5">
            <div className="flex flex-wrap items-center gap-2">
              <span className="font-medium">{machineLabel(master, false)}</span>
              {/* Said on the row as well as in the description above: the name of a machine
                  is not something somebody standing at it recognises as *theirs*. */}
              {runningHere ? (
                <Badge variant="secondary">
                  <FormattedMessage
                    defaultMessage="This machine"
                    description="Badge marking the machine the reader is sitting at as the one running the event"
                  />
                </Badge>
              ) : null}
              {master.lan_url ? (
                <Badge variant="outline" className="font-mono text-xs">
                  {master.lan_url}
                </Badge>
              ) : null}
              {master.phase === "lending" ? (
                <Badge variant="outline" className="border-amber-500/50">
                  <FormattedMessage
                    defaultMessage="Copying the race"
                    description="Badge: the machine that took the race is still copying it down"
                  />
                </Badge>
              ) : master.phase === "returning" ? (
                <Badge variant="outline" className="border-amber-500/50">
                  <FormattedMessage
                    defaultMessage="Handing it back"
                    description="Badge: the machine running the race is giving it back to the cloud"
                  />
                </Badge>
              ) : null}
            </div>
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="Taken by {who}"
                description="Who put this machine in charge"
                values={{ who: <UserLabel uid={master.claimed_by} name={master.claimed_by_name ?? null} /> }}
              />
            </p>
            {/* A borrow outlives a day of silence, because a forest with no signal is the
                case it exists for — so what shows a machine gone quiet is when it was last
                heard from, not a lapse many hours away. */}
            {(master.heard_seconds_ago ?? 0) >= QUIET_AFTER_SECONDS ? (
              <p className="text-xs text-amber-700 dark:text-amber-400">
                {runningHere ? (
                  <FormattedMessage
                    defaultMessage="Last reached the cloud {when}. It goes on running the race; what it writes goes up once it is back online."
                    description="On the machine running the race, when it has not reached the cloud for a while"
                    values={{ when: <Ago seconds={master.heard_seconds_ago ?? 0} /> }}
                  />
                ) : (
                  <FormattedMessage
                    defaultMessage="Last heard from {when}. The race stays with it until it is handed back, or lapses {lapse}; changes sent meanwhile wait for it."
                    description="Elsewhere, when the machine running the race has not reported in for a while"
                    values={{
                      when: <Ago seconds={master.heard_seconds_ago ?? 0} />,
                      lapse: (
                        <FormattedRelativeTime
                          value={master.expires_in_seconds}
                          numeric="auto"
                          updateIntervalInSeconds={60}
                        />
                      ),
                    }}
                  />
                )}
              </p>
            ) : null}
          </div>
        ) : null}

        {master || event.local_only ? null : <TakeBeforeYouGo date={event.date} />}

        {master ? null : <TakeItOrGetTheApp event={event} />}

        {master ? (
          <CloudChangesSwitch
            event={event}
            accepts={master.accepts_cloud_changes}
            // Only the machine running the race throws it; everywhere else reads it.
            editable={runningHere && canManage(event.role)}
            machine={machineLabel(master)}
          />
        ) : null}

        <ChangesNeedingADecision event={event} />

        <CopiesOfThisEvent event={event} master={master} />

        {master && !runningHere && can.signThisMachineIn() ? (
          <MachinePass eventId={event.id} machine={machineLabel(master)} />
        ) : null}

        {/* Three situations, and only one of them has ever been the same question.

            **On the machine running it**, the useful act is handing the race back — an
            ordinary release of your own claim, which the server asks `manage` for.

            **In a browser on the deployment**, the race is on somebody else's machine and
            cannot be taken from here (a tab has nothing to apply changes *with*, so a tab
            that claimed it would strand everything submitted to it). What is offered is the
            app, and — for an administrator — forcing it back off a machine that should not
            have it. The server asks `administer` for that, because it overrules somebody.

            **On a machine that is not running it**, nothing — until the one running it has
            gone quiet. Then a manager may take the race over here: the finish laptop's
            battery is flat and this is the second one. Before that, a card that offered
            "take it" to a helper's laptop was offering to end a race from the wrong desk. */}
        {master && runningHere ? (
          <div className="grid gap-1.5 border-t pt-3">
            {canManage(event.role) ? (
              <>
                <Button
                  variant="outline"
                  className="justify-self-start"
                  onClick={() => giveItBack()}
                  disabled={release.isPending}
                >
                  <CloudOff className="size-4" aria-hidden />
                  <FormattedMessage
                    defaultMessage="Give the event back to cloud"
                    description="Button releasing this machine's own claim on the event"
                  />
                </Button>
                <p className="text-xs text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="Everyone writes to the cloud again, and this machine keeps its copy."
                    description="What handing the event back does"
                  />
                </p>
              </>
            ) : null}
          </div>
        ) : master && inTheCloud ? (
          <div className="grid gap-2 border-t pt-3">
            <p className="text-sm text-muted-foreground">
              <FormattedMessage
                defaultMessage="A machine takes an event from the <app>Salg-O</app> app on that machine, not from here."
                description="Explains that claiming happens in the desktop app"
              />
            </p>
            {canManage(event.role) && master.phase !== "returning" ? (
              <div className="grid gap-1.5">
                <Button
                  variant="outline"
                  className="justify-self-start"
                  onClick={() => askItBack()}
                  disabled={release.isPending}
                >
                  <Cloud className="size-4" aria-hidden />
                  <FormattedMessage
                    defaultMessage="Ask for it back"
                    description="Button asking the machine running the race to give it back"
                  />
                </Button>
                <p className="text-xs text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="That machine sends up what it holds, then lets go."
                    description="What asking for the race back does"
                  />
                </p>
              </div>
            ) : null}
            {canAdminister(event.role) || (canManage(event.role) && quiet) ? (
              <div className="grid gap-1.5">
                <Button
                  variant="outline"
                  className="justify-self-start"
                  onClick={() => releaseIt(true)}
                  disabled={release.isPending}
                >
                  <CloudOff className="size-4" aria-hidden />
                  <FormattedMessage
                    defaultMessage="Take it back"
                    description="Button forcing a release from another machine"
                  />
                </Button>
                <p className="text-xs text-muted-foreground">
                  <FormattedMessage
                    defaultMessage="Only if that machine is the wrong one, or has gone for good. A machine with no signal goes on running the race, and what it records after this is offered back rather than sent up."
                    description="Warning under the forced-release button"
                  />
                </p>
              </div>
            ) : null}
          </div>
        ) : master && quiet && onAMachine() && canManage(event.role) ? (
          <TakeOver event={event} machine={machineLabel(master)} />
        ) : null}

        {release.isError && !moving ? <RequestError error={release.error} /> : null}
      </CardContent>
    </Card>
    </>
  );
}

/**
 * Whether people away from the venue may change the race while a machine has it.
 *
 * A switch on the machine running the race, for a manager at it, and a statement everywhere
 * else: whoever is at the finish decides who may reach it. Open is the default — a change made
 * from far away is queued and its author follows it in *My changes* — and closing it leaves
 * the venue network as the only way in. `docs/RACE_DAY_SYNC.md`, *Closed to the internet*.
 */
function CloudChangesSwitch({
  event,
  accepts,
  editable,
  machine,
}: {
  event: EventSummary;
  accepts: boolean;
  editable: boolean;
  machine: string;
}) {
  const set = useSetCloudChanges();
  return (
    <div className="grid gap-1.5 rounded-md border px-3 py-2.5">
      {editable ? (
        <label className="flex items-center gap-2 text-sm font-medium">
          <input
            type="checkbox"
            className="size-4 accent-primary"
            checked={accepts}
            disabled={set.isPending}
            onChange={(e) => set.mutate({ eventId: event.id, accepts: e.target.checked })}
          />
          <FormattedMessage
            defaultMessage="Take changes from the internet"
            description="Switch: whether people away from the venue may change a race a machine is running"
          />
        </label>
      ) : (
        <p className="flex items-center gap-2 text-sm font-medium">
          {accepts ? <Cloud className="size-4" aria-hidden /> : <CloudOff className="size-4" aria-hidden />}
          {accepts ? (
            <FormattedMessage
              defaultMessage="Takes changes from the internet"
              description="Read-only state, away from the machine running the race: it accepts changes sent through the cloud"
            />
          ) : (
            <FormattedMessage
              defaultMessage="Closed to the internet"
              description="Read-only state, away from the machine running the race: it accepts changes from the venue network only"
            />
          )}
        </p>
      )}
      <p className="text-xs text-muted-foreground">
        {accepts ? (
          <FormattedMessage
            defaultMessage="Anyone with a role can change the race from anywhere; their changes wait in the cloud until the machine running the race takes them, and they can follow each one."
            description="Explains the open state of the internet-changes switch"
          />
        ) : (
          <FormattedMessage
            defaultMessage="Only devices on the venue network can change the race. Everyone else sees it read-only."
            description="Explains the closed state of the internet-changes switch"
          />
        )}
        {editable ? null : (
          <>
            {" "}
            <FormattedMessage
              defaultMessage="Only {machine} can change this."
              description="Away from the machine running the race, says the internet-changes setting is made on that machine"
              values={{ machine }}
            />
          </>
        )}
      </p>
      {set.isError ? <RequestError error={set.error} /> : null}
    </div>
  );
}

/**
 * A phone running the race whose notification Android is hiding. The service keeps it serving
 * either way; what goes is the one sign, in the status bar, that the phone is a server and must
 * stay on — so it is said here, with the way to put it right. Nothing anywhere else.
 */
function PhoneNotificationOff() {
  const status = useKeepRunningStatus(true);
  const allow = useAllowNotifications();
  if (!status.data || status.data.notifications) return null;
  return (
    <div role="alert" className="grid gap-2 rounded-md border border-amber-500/50 bg-amber-500/10 px-3 py-2.5 text-sm">
      <div className="flex items-start gap-2">
        <BellOff className="mt-0.5 size-4 shrink-0 text-amber-700 dark:text-amber-400" aria-hidden />
        {/* In a paragraph: the app's name is an element of its own, and as a flex row's
            children the sentence's pieces stood side by side as columns. */}
        <p>
          <FormattedMessage
            defaultMessage="Notifications are off for <app>Salg-O</app>, so Android hides the notice that this phone is running the race. The race keeps running in the background, but nothing on the phone says it must stay on."
            description="On a phone running a race whose notification permission is off"
          />
        </p>
      </div>
      <div>
        <Button type="button" size="sm" variant="outline" loading={allow.isPending} onClick={() => allow.mutate()}>
          <FormattedMessage defaultMessage="Allow notifications" description="Asks Android for the notification permission, or opens its settings" />
        </Button>
      </div>
      {allow.error ? <RequestError error={allow.error} /> : null}
    </div>
  );
}

/**
 * Nobody is running this race: either offer to run it here, or say where to get an app.
 *
 * The same card is read on two surfaces and only one of them used to be answered. In a
 * browser on the cloud there is genuinely nothing to take the race — a page has nothing
 * to apply queued changes *with*, so a tab that claimed it would strand every change
 * submitted to it — and the honest answer is "install the app on the machine at the
 * finish". But this bundle is *also* served by that app, where the page is running on a
 * machine that can do the job, and telling somebody sitting at it to go and install it
 * is the software failing to notice where it is.
 */
function TakeItOrGetTheApp({ event }: { event: EventSummary }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const take = useTakeEvent();
  const [taking, setTaking] = useState(false);
  const takingWindow = taking ? (
    <MasterTransition
      eventId={event.id}
      kind="take"
      requested={take.isSuccess}
      error={take.error}
      onClose={() => {
        setTaking(false);
        take.reset();
      }}
    />
  ) : null;
  const machineHere = onAMachine();

  if (!machineHere || !canManage(event.role)) {
    return (
      <div className="grid gap-2">
        <p className="text-sm text-muted-foreground">
          <FormattedMessage
            defaultMessage="To run this event on the day, install the app on the machine at the finish and take the event from there."
            description="Explains how to start running an event, when nobody has claimed it"
          />
        </p>
      </div>
    );
  }

  const takeIt = async () => {
    const ok = await confirm({
      title: intl.formatMessage({
        defaultMessage: "Run this race on this machine?",
        description: "Title of the take-the-event confirmation",
      }),
      description: intl.formatMessage({
        defaultMessage:
          "Everyone else's changes stop being written where they are typed and start being sent here for this machine to apply — so this should be the machine at the finish, and it should stay on. It takes a copy of the race first, and hands the race back when you release it.",
        description: "Body of the take-the-event confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Run it here",
        description: "Button taking the event onto this machine",
      }),
    });
    if (ok) {
      setTaking(true);
      take.mutate({ eventId: event.id });
    }
  };

  return (
    <div className="grid gap-2">
      {takingWindow}
      <p className="text-sm text-muted-foreground">
        <FormattedMessage
          defaultMessage="This machine can run it. It takes a copy of the race, becomes the one everybody's changes go to, and keeps working if the venue's internet does not."
          description="Explains taking the event, on a page served by the app"
        />
      </p>
      <Button className="justify-self-start" onClick={takeIt} disabled={take.isPending}>
        <Laptop className="size-4" aria-hidden />
        <FormattedMessage
          defaultMessage="Run this race on this machine"
          description="Button taking the event onto this machine"
        />
      </Button>
      {take.isError ? <RequestError error={take.error} /> : null}
    </div>
  );
}


/**
 * Who holds a copy of this race, and how far behind each of them is.
 *
 * Asked of the machine running the event rather than of the cloud, because the cloud is
 * itself one of the copies — asking it how up to date everything is would be asking a
 * follower to report on itself.
 *
 * steel_online is shown apart from the machines, and that is the point rather than a
 * layout choice: everyone who is not at the venue reads the race through the cloud, so
 * the cloud falling behind means all of them are looking at an old result. A laptop in
 * somebody's bag falling behind means nothing.
 */
function CopiesOfThisEvent({
  event,
  master,
}: {
  event: EventSummary;
  master: { lan_url?: string | null; head_seq?: number } | null;
}) {
  const canSee = canManage(event.role);
  const followers = useEventFollowers(event.id, master?.lan_url, canSee);

  if (!canSee || !master?.lan_url) return null;

  if (followers.isError) {
    return (
      <p className="text-xs text-muted-foreground">
        <FormattedMessage
          defaultMessage="That machine cannot be reached from here, so how up to date everyone is cannot be shown. It may still be running the race perfectly well on its own network."
          description="Shown when the browser cannot reach the master to ask about copies"
        />
      </p>
    );
  }

  const roll = followers.data;
  if (!roll) return null;

  return (
    <div className="grid gap-2 border-t pt-3">
      <p className="text-sm font-medium">
        <FormattedMessage
          defaultMessage="Copies of this race"
          description="Heading of the follower list"
        />
      </p>
      <FollowerRow
        follower={roll.cloud ?? null}
        head={roll.head_seq}
        fallback={
          <FormattedMessage
            defaultMessage="The cloud has not been sent anything yet."
            description="Shown when the master has never successfully pushed"
          />
        }
      />
      {(roll.apps ?? []).map((app) => (
        <FollowerRow key={app.client_id} follower={app} head={roll.head_seq} fallback={null} />
      ))}
      {(roll.apps ?? []).length === 0 ? (
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="No other machine is copying this race."
            description="Shown when no app followers have appeared"
          />
        </p>
      ) : null}
    </div>
  );
}

/** One copy, and how far behind it is. */
function FollowerRow({
  follower,
  head,
  fallback,
}: {
  follower: Follower | null;
  head: number;
  fallback: React.ReactNode;
}) {
  if (!follower) {
    return fallback ? <p className="text-xs text-muted-foreground">{fallback}</p> : null;
  }

  const caughtUp = follower.behind === 0;
  return (
    <div className="flex flex-wrap items-center gap-2 text-sm">
      {follower.kind === "cloud" ? (
        <Cloud className="size-4 text-muted-foreground" aria-hidden />
      ) : (
        <Laptop className="size-4 text-muted-foreground" aria-hidden />
      )}
      <span className={cn(follower.kind === "cloud" && "font-medium")}>{follower.name}</span>
      {caughtUp ? (
        <Badge variant="secondary">
          <FormattedMessage
            defaultMessage="up to date"
            description="A copy that has confirmed everything"
          />
        </Badge>
      ) : (
        <Badge variant={follower.kind === "cloud" ? "destructive" : "outline"}>
          <RefreshCw className="size-3" aria-hidden />
          <FormattedMessage
            id="master.follower.behind"
            defaultMessage="{count, plural, one {# change behind} other {# changes behind}}"
            description="How far behind one copy is"
            values={{ count: follower.behind }}
          />
        </Badge>
      )}
      {/* A machine that has stopped saying anything is not waited for any more, which is
          why the log it has not read can be dropped — worth showing, because "behind by
          nothing" and "gone" look the same otherwise. */}
      {!follower.live ? (
        <Badge variant="outline" className="text-muted-foreground">
          <FormattedMessage
            defaultMessage="not heard from"
            description="A follower that has gone quiet"
          />
        </Badge>
      ) : null}
      <span className="ml-auto font-mono text-xs text-muted-foreground tabular-nums">
        {follower.cursor?.seq ?? 0}/{head}
      </span>
    </div>
  );
}

/**
 * The changes two people made at the same time, waiting for somebody to say which is
 * right.
 *
 * Prominent, and not folded into the queue count, because these are a different kind of
 * thing: a queue drains on its own, and this one never will. Until it is answered, both
 * people who edited that competitor believe they entered something, and one of them is
 * wrong.
 */
function ChangesNeedingADecision({ event }: { event: EventSummary }) {
  const conflicts = useEventConflicts(event.id);
  const decide = useDecideIntent();
  if (!canManage(event.role)) return null;

  const waiting = Array.isArray(conflicts.data) ? conflicts.data : [];
  if (waiting.length === 0) return null;

  return (
    <div className="grid gap-2 rounded-md border border-destructive/40 bg-destructive/5 px-3 py-2.5">
      <p className="flex items-center gap-2 text-sm font-medium">
        <GitMerge className="size-4" aria-hidden />
        <FormattedMessage
          id="master.conflicts.heading"
          defaultMessage="{count, plural, one {# change needs a decision} other {# changes need a decision}}"
          description="Heading of the conflicting-changes list"
          values={{ count: waiting.length }}
        />
      </p>
      <p className="text-xs text-muted-foreground">
        <FormattedMessage
          defaultMessage="Two people changed the same thing. Nothing was written, and whoever submitted it has been told it is waiting."
          description="Explains what a conflicting change is"
        />
      </p>
      {waiting.map((intent) => (
        <ConflictRow
          key={intent.id}
          eventId={event.id}
          intent={intent}
          onDecide={(take) =>
            decide.mutate({ eventId: event.id, intentId: intent.id, take })
          }
          deciding={decide.isPending}
        />
      ))}
      {decide.isError ? <RequestError error={decide.error} /> : null}
    </div>
  );
}

/** One disagreement, with the three answers to it. */
function ConflictRow({
  eventId,
  intent,
  onDecide,
  deciding,
}: {
  eventId: string;
  intent: ChangeIntent;
  onDecide: (take: "mine" | "theirs" | "merged") => void;
  deciding: boolean;
}) {
  void eventId;
  const fields = intent.conflict?.fields ?? [];
  const answered = Boolean(intent.pending_decision);

  return (
    <div className="grid gap-1.5 rounded-md border bg-background px-3 py-2">
      <p className="text-sm">
        <FormattedMessage
          defaultMessage="{who} changed {fields}, and so did somebody else."
          description="Describes one conflicting change"
          values={{
            who: <UserLabel uid={intent.submitted_by} name={null} />,
            fields: <span className="font-mono text-xs">{fields.join(", ")}</span>,
          }}
        />
      </p>
      {answered ? (
        // Decided somewhere the race data does not live. The machine running the event
        // will carry it out on its next pass; saying so is better than a button that
        // looks unpressed.
        <p className="text-xs text-muted-foreground">
          <FormattedMessage
            defaultMessage="Answered — waiting for the machine running the event to carry it out."
            description="Shown when a decision is recorded but not yet applied"
          />
        </p>
      ) : (
        <div className="flex flex-wrap gap-1.5">
          <Button size="sm" variant="outline" disabled={deciding} onClick={() => onDecide("merged")}>
            <FormattedMessage
              defaultMessage="Keep both"
              description="Resolve a conflict by taking the offered merge"
            />
          </Button>
          <Button size="sm" variant="outline" disabled={deciding} onClick={() => onDecide("mine")}>
            <FormattedMessage
              defaultMessage="Use theirs"
              description="Resolve a conflict by taking the submitted version"
            />
          </Button>
          <Button size="sm" variant="outline" disabled={deciding} onClick={() => onDecide("theirs")}>
            <FormattedMessage
              defaultMessage="Keep what is entered"
              description="Resolve a conflict by keeping the master's version"
            />
          </Button>
        </div>
      )}
    </div>
  );
}

/** How long a machine may be silent before its card says so — a few missed heartbeats. */
const QUIET_AFTER_SECONDS = 60;

/** `steel_event::master::TAKEOVER_AFTER_SECONDS`. */
const TAKEOVER_AFTER_SECONDS = 5 * 60;

/**
 * Running the race here instead of on a machine that has gone quiet. What that machine
 * recorded and never sent is offered back from it once it returns
 * (`docs/RACE_DAY_SYNC.md`, *Taken off the race with work in hand*).
 */
function TakeOver({ event, machine }: { event: EventSummary; machine: string }) {
  const intl = useIntl();
  const confirm = useConfirm();
  const take = useTakeEvent();
  const [taking, setTaking] = useState(false);
  const takingWindow = taking ? (
    <MasterTransition
      eventId={event.id}
      kind="take"
      requested={take.isSuccess}
      error={take.error}
      onClose={() => {
        setTaking(false);
        take.reset();
      }}
    />
  ) : null;
  const takeIt = async () => {
    const ok = await confirm({
      title: intl.formatMessage(
        { defaultMessage: "Take the race over from {machine}?", description: "Title of the take-over confirmation" },
        { machine },
      ),
      description: intl.formatMessage({
        defaultMessage:
          "This machine starts from what the cloud holds and runs the race from now on. If that machine is still running somewhere without signal, whatever it records from now on is not sent up: it is offered back from it when it comes online, to choose from.",
        description: "Body of the take-over confirmation",
      }),
      confirmLabel: intl.formatMessage({
        defaultMessage: "Take it over",
        description: "Button taking the race over from a machine that has gone quiet",
      }),
      destructive: true,
    });
    if (ok) {
      setTaking(true);
      take.mutate({ eventId: event.id, takeOver: true });
    }
  };
  return (
    <div className="grid gap-1.5 border-t pt-3">
      {takingWindow}
      <Button variant="outline" className="justify-self-start" onClick={takeIt} disabled={take.isPending}>
        <Laptop className="size-4" aria-hidden />
        <FormattedMessage
          defaultMessage="Run it here instead"
          description="Button taking the race over from a machine that has gone quiet"
        />
      </Button>
      <p className="text-xs text-muted-foreground">
        <FormattedMessage
          defaultMessage="For a machine that has stopped — a flat battery, a crash. One that is only out of signal is still running the race."
          description="Explains when to take a race over"
        />
      </p>
      {take.isError ? <RequestError error={take.error} /> : null}
    </div>
  );
}

function Ago({ seconds }: { seconds: number }) {
  return <FormattedRelativeTime value={-seconds} numeric="auto" updateIntervalInSeconds={10} />;
}

/** Days from today to a `YYYY-MM-DD`, by the calendar here; `null` for no date. */
function daysUntil(date: string | null | undefined): number | null {
  const parts = date?.match(/^(\d{4})-(\d{2})-(\d{2})$/);
  if (!parts) return null;
  const day = new Date(Number(parts[1]), Number(parts[2]) - 1, Number(parts[3]));
  const today = new Date();
  today.setHours(0, 0, 0, 0);
  return Math.round((day.getTime() - today.getTime()) / 86_400_000);
}

/**
 * Said in the days before a race nobody has taken yet. Taking it needs the cloud, so an
 * organiser who reaches a venue with no signal and a laptop that never took the race cannot
 * run it there — the one mistake on the day that nothing at the venue can put right.
 */
function TakeBeforeYouGo({ date }: { date?: string | null }) {
  const days = daysUntil(date);
  if (days === null || days < 0 || days > 2) return null;
  return (
    <p className="rounded-md border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-sm">
      <FormattedMessage
        defaultMessage="The race is {when}. Take it onto the finish laptop while that laptop has internet: at a venue with no signal it cannot be taken."
        description="Warning in the days before a race no machine has taken yet"
        values={{ when: <FormattedRelativeTime value={days} unit="day" numeric="auto" /> }}
      />
    </p>
  );
}
