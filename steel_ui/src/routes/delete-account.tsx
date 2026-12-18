import { createFileRoute, Link } from "@tanstack/react-router";

import { LanguageBreak, LegalPage, Section } from "@/components/LegalPage";
import { APP_NAME } from "@/lib/brand";

/**
 * How to delete an account, and what deleting one does — the public URL Google Play asks for
 * (and the App Store reviewer looks for), readable signed out and without JavaScript, so it is
 * prerendered (`lib/serverRendered.ts`). The act itself is on the profile page
 * (`components/DeleteAccount.tsx`, `steel_event::account_deletion`); every claim below is what
 * that code does. Both languages in one file, for the reason `LegalPage` gives.
 */
export const Route = createFileRoute("/delete-account")({
  validateSearch: (search: Record<string, unknown>): { done?: boolean } =>
    search.done === true || search.done === "true" ? { done: true } : {},
  head: () => ({
    meta: [
      { title: `Fiók törlése · Delete your account · ${APP_NAME}` },
      {
        name: "description",
        content: `How to delete a ${APP_NAME} account, what is deleted, and what is kept.`,
      },
    ],
  }),
  component: DeleteAccountPage,
});

const UPDATED = "Hatályos / In effect from: 2026-11-30";
const CONTACT = "developer@dornyayse.hu";

function DeleteAccountPage() {
  const { done } = Route.useSearch();
  const profile = (
    <Link className="underline underline-offset-4" to="/profile" hash="delete-account">
      Profil / Profile
    </Link>
  );

  return (
    <LegalPage
      title="Fiók törlése"
      subtitle={`${APP_NAME} (steel) — a Salgótarjáni Dornyay SE versenyrendező alkalmazása`}
      updated={UPDATED}
    >
      {done ? (
        <p className="mb-8 rounded-md border border-primary/40 bg-primary/5 p-4 text-foreground">
          A fiókját töröltük, és kijelentkeztettük. · Your account has been deleted and you have
          been signed out.
        </p>
      ) : null}

      <Section heading="1. Így törölheti a fiókját">
        <ol className="list-decimal space-y-1 pl-5">
          <li>
            Jelentkezzen be az alkalmazásban (Android, Windows) vagy a böngészőben a{" "}
            <code>salg-o.hu</code> címen.
          </li>
          <li>Nyissa meg a fiókmenüből a {profile} oldalt.</li>
          <li>
            A „Fiók törlése” részben írja be a fiókja e-mail címét, és nyomja meg a „Fiókom
            törlése” gombot.
          </li>
        </ol>
        <p>
          A törlés azonnali, és nem vonható vissza. Internetkapcsolat kell hozzá, mert a fiókot
          a központi szerver törli.
        </p>
        <p>
          Ha nem tud bejelentkezni, írjon a <strong>{CONTACT}</strong> címre a fiókhoz tartozó
          e-mail címről, „Fióktörlés” tárggyal. 30 napon belül töröljük, és válaszban
          megerősítjük.
        </p>
      </Section>

      <Section heading="2. Mi törlődik">
        <ul className="list-disc space-y-1 pl-5">
          <li>a bejelentkezési fiók (Google-fiókkal vagy e-mail-címmel és jelszóval létrehozott);</li>
          <li>a profil: név, e-mail cím, profilkép, az első és utolsó belépés ideje, és ezek korábbi változatai;</li>
          <li>a tagság minden versenyben és egyesületben, valamint az esetleges adminisztrátori jog;</li>
          <li>az Ön által létrehozott API-kulcsok és a kedvencnek jelölt versenyek.</li>
        </ul>
      </Section>

      <Section heading="3. Mi marad meg, és meddig">
        <ul className="list-disc space-y-1 pl-5">
          <li>
            <strong>A versenyek adatai</strong> — nevezések, rajtlisták, chipkiolvasások,
            eredmények. Ezek a szervező egyesületéi, és egy közzétett eredménylistából nem
            törölhető ki egy versenyző anélkül, hogy meghamisítanánk. Ha a saját nevezői vagy
            eredményadatai törlését kéri, írjon a fenti címre; az{" "}
            <Link className="underline underline-offset-4" to="/privacy">
              Adatkezelési tájékoztató
            </Link>{" "}
            szerint egyedileg döntünk, rendszerint az azonosító adatok szűkítésével.
          </li>
          <li>
            <strong>A változásnapló</strong> — ki mit módosított egy versenyben. Ebben a fiók
            belső azonosítója marad meg, név és e-mail cím nélkül, és a törlés után senkihez sem
            köthető.
          </li>
          <li>
            <strong>A szervezők meghívói</strong> — ha egy szervező az Ön e-mail címére
            meghívót küldött egy versenyre, az a verseny adatai között marad, amíg a szervező
            vissza nem vonja.
          </li>
          <li>
            <strong>Biztonsági mentések</strong> — a központi adatbázisról éjszakánként mentés
            készül. A törlés előtti állapot a napi mentésekben legfeljebb 31 napig, a havi
            mentésekben legfeljebb 400 napig marad meg, utána automatikusan törlődik. Mentést
            csak üzemzavar esetén töltünk vissza.
          </li>
        </ul>
      </Section>

      <Section heading="4. Mikor nem törölhető azonnal">
        <p>
          Ha Ön egy verseny vagy egyesület <strong>egyetlen tulajdonosa</strong>, előbb adja át
          a tulajdonosi szerepet valakinek, vagy törölje a versenyt — különben senki nem tudná
          kezelni. A rendszer <strong>utolsó adminisztrátora</strong> szintén előbb jelöljön ki
          mást. A Profil oldal megmutatja, ha ilyen akadály van, és hova kell menni.
        </p>
      </Section>

      <LanguageBreak label="English" />

      <Section heading="1. How to delete your account">
        <ol className="list-decimal space-y-1 pl-5">
          <li>
            Sign in, in the app (Android, Windows) or in a browser at <code>salg-o.hu</code>.
          </li>
          <li>Open {profile} from the account menu.</li>
          <li>
            Under “Delete account”, type your account’s email address and press “Delete my
            account”.
          </li>
        </ol>
        <p>
          Deletion is immediate and cannot be undone. It needs an internet connection, because
          the central server deletes the account.
        </p>
        <p>
          If you cannot sign in, write to <strong>{CONTACT}</strong> from the account’s email
          address with the subject “Account deletion”. We delete it within 30 days and confirm
          by reply.
        </p>
      </Section>

      <Section heading="2. What is deleted">
        <ul className="list-disc space-y-1 pl-5">
          <li>the sign-in account (made with Google, or with an email address and password);</li>
          <li>the profile: name, email address, picture, first and last sign-in times, and every earlier version of them;</li>
          <li>your membership of every race and club, and an administrator role if you held one;</li>
          <li>the API keys you made, and the races you starred.</li>
        </ul>
      </Section>

      <Section heading="3. What is kept, and for how long">
        <ul className="list-disc space-y-1 pl-5">
          <li>
            <strong>Race data</strong> — entries, start lists, card reads, results. They belong
            to the organising club, and removing a competitor from a published results list
            would falsify it. To ask for your own entries or results to be removed, write to the
            address above; as the{" "}
            <Link className="underline underline-offset-4" to="/privacy">
              privacy policy
            </Link>{" "}
            says, we decide case by case, usually by reducing what identifies you.
          </li>
          <li>
            <strong>The change history</strong> — who changed what in a race. It keeps the
            account’s internal identifier, with no name or email address, which points at
            nobody once the account is gone.
          </li>
          <li>
            <strong>Organisers’ invitations</strong> — if an organiser invited your email
            address to a race, the invitation stays with that race until they withdraw it.
          </li>
          <li>
            <strong>Backups</strong> — the central database is backed up nightly. The state
            before deletion stays in daily backups for at most 31 days and in monthly ones for
            at most 400 days, then is deleted automatically. A backup is restored only to recover
            from a failure.
          </li>
        </ul>
      </Section>

      <Section heading="4. When it cannot be deleted straight away">
        <p>
          If you are the <strong>only owner</strong> of a race or a club, first give the owner
          role to somebody else, or delete the race — otherwise nobody could manage it. The
          deployment’s <strong>last administrator</strong> must also appoint another first. The
          Profile page shows anything in the way, and where to go.
        </p>
      </Section>
    </LegalPage>
  );
}
