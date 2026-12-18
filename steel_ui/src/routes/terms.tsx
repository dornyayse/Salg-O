import { createFileRoute, Link } from "@tanstack/react-router";

import { LanguageBreak, LegalPage, Section } from "@/components/LegalPage";

export const Route = createFileRoute("/terms")({
  head: () => ({
    meta: [
      { title: "Felhasználási feltételek · Terms of service · steel" },
      {
        name: "description",
        content: "The terms under which steel is provided: accounts, acceptable use, and what an organiser is responsible for.",
      },
    ],
  }),
  component: TermsPage,
});

const UPDATED = "Hatályos / In effect from: 2026-08-17";

const CONTACT = "developer@dornyayse.hu";

/** The Club's registered seat, as it appears in the court register. */
const ADDRESS_HU = "3100 Salgótarján, Forgách Antal út 42., Magyarország";
const ADDRESS_EN = "3100 Salgótarján, Forgách Antal út 42., Hungary";

/** Bírósági nyilvántartási szám — the association's court registration number. */
const REGISTRATION = "12-02-0000151";

function TermsPage() {
  return (
    <LegalPage
      title="Felhasználási feltételek"
      subtitle="steel — versenynevezés, időmérés és eredményszámítás"
      updated={UPDATED}
    >
      <Section heading="1. Ki nyújtja a szolgáltatást">
        <p>
          A <code>salg-o.hu</code> címen elérhető szolgáltatást a{" "}
          <strong>Salgótarjáni Dornyay SE</strong> (a továbbiakban: „Egyesület”) üzemelteti.
        </p>
        <p>
          Székhely: {ADDRESS_HU} · Nyilvántartási szám:{" "}
          {REGISTRATION} · Kapcsolat: <strong>{CONTACT}</strong>
        </p>
      </Section>

      <Section heading="2. Mi ez a szolgáltatás">
        <p>
          A steel tájékozódási futó és mikrosprint versenyek lebonyolítására szolgáló
          szoftver: nevezések kezelése, SI chipek kiolvasása, eredményszámítás és
          eredményközlés. A szolgáltatás jelenleg <strong>díjmentes</strong>.
        </p>
        <p>
          A szolgáltatás használatával Ön elfogadja ezeket a feltételeket. Ha nem fogadja el,
          kérjük, ne használja a rendszert.
        </p>
      </Section>

      <Section heading="3. Fiókok">
        <p>
          A rendszer használatához fiók szükséges, amelyet Google-fiókkal vagy e-mail-cím és
          jelszó megadásával lehet létrehozni. Egy fiók egy személyhez tartozik; a
          belépési adatok megosztása nem megengedett.
        </p>
        <p>
          A verseny helyszínén, fiók nélkül, a verseny jelszavával is be lehet lépni. Az így
          belépő személy a szervező felelősségi körében jár el.
        </p>
        <p>
          Ön felel a fiókjával végzett minden tevékenységért. Ha azt gyanítja, hogy illetéktelen
          fér hozzá a fiókjához, kérjük, haladéktalanul jelezze a fenti címen.
        </p>
      </Section>

      <Section heading="4. Elfogadható használat">
        <p>Nem megengedett:</p>
        <ul className="ml-5 list-disc space-y-1">
          <li>
            olyan adathoz hozzáférni, vagy azt módosítani, amelyre nincs jogosultsága, illetve
            a jogosultsági korlátok megkerülésével próbálkozni;
          </li>
          <li>a szolgáltatás működését szándékosan zavarni vagy túlterhelni;</li>
          <li>
            a rendszerből származó személyes adatot a verseny lebonyolításától idegen célra
            felhasználni;
          </li>
          <li>a szolgáltatást jogszabályba ütköző módon használni.</li>
        </ul>
        <p>
          Az Egyesület fenntartja a jogot, hogy a feltételeket megsértő fiók hozzáférését
          felfüggessze vagy megszüntesse.
        </p>
      </Section>

      <Section heading="5. A szervező felelőssége">
        <p>
          Ez a pont a legfontosabb annak, aki versenyt rendez a rendszerben. A versenyzők
          adatait a szervező viszi fel, és <strong>a szervező felel</strong> azért, hogy:
        </p>
        <ul className="ml-5 list-disc space-y-1">
          <li>jogszerű alapja legyen ezeknek az adatoknak a kezelésére;</li>
          <li>
            a versenyzőket tájékoztassa arról, hogy adataikat ebben a rendszerben kezelik, és
            hogy az eredmények nyilvánosak lehetnek;
          </li>
          <li>
            csak a verseny lebonyolításához szükséges adatokat rögzítse, kiskorúak esetén
            különös gonddal;
          </li>
          <li>eldöntse, hogy a verseny eredménye nyilvánosan közzétehető-e.</li>
        </ul>
        <p>
          Az Egyesület a saját versenyei tekintetében adatkezelő. Más egyesület által itt
          rendezett verseny esetén a nevezők adatai tekintetében az a szervező az adatkezelő.
        </p>
      </Section>

      <Section heading="6. Rendelkezésre állás">
        <p>
          A szolgáltatást egy sportegyesület üzemelteti, önkéntes munkával.{" "}
          <strong>Nem vállalunk rendelkezésre állási garanciát</strong>: a rendszer karbantartás,
          hiba vagy a szolgáltatóink kiesése miatt átmenetileg elérhetetlen lehet.
        </p>
        <p>
          Éppen ezért a versenynapi működés úgy készült, hogy a helyszíni gép internetkapcsolat
          nélkül is működjön, és a verseny adatairól helyi másolatot tartson. Versenyt rendezni
          kizárólag az internetkapcsolatra hagyatkozva nem javasolt.
        </p>
      </Section>

      <Section heading="7. Felelősség">
        <p>
          A szolgáltatást „adott állapotában” nyújtjuk. Az Egyesület a jogszabályok által
          megengedett mértékig nem felel a szolgáltatás használatából eredő közvetett vagy
          következményi károkért, így különösen elmaradt haszonért, sem a hibás vagy hiányzó
          időmérési adatokból eredő károkért.
        </p>
        <p>
          A verseny hivatalos eredményéért a szervező felel. A rendszer eszköz ennek
          előállításához, nem pedig a döntés helyettesítője: a végeredményt a szervezőnek
          ellenőriznie kell, mielőtt hivatalossá teszi.
        </p>
        <p>
          Ez a pont nem korlátozza a felelősséget olyan esetben, amelyben a jogszabály ezt nem
          engedi (így szándékos károkozás vagy az életet, testi épséget, egészséget megkárosító
          szerződésszegés esetén).
        </p>
      </Section>

      <Section heading="8. Adatvédelem">
        <p>
          A személyes adatok kezelését az{" "}
          <Link className="underline underline-offset-4" to="/privacy">
            Adatkezelési tájékoztató
          </Link>{" "}
          ismerteti, amely ezeknek a feltételeknek a részét képezi.
        </p>
      </Section>

      <Section heading="9. A szolgáltatás megszűnése és módosítása">
        <p>
          Ön bármikor kérheti a fiókja megszüntetését a fenti címen. Az Egyesület a
          szolgáltatást módosíthatja vagy megszüntetheti; ha a megszüntetés tervezett, arról a
          versenyadatok kimentésére elegendő időben előre értesítjük az érintett szervezőket.
        </p>
        <p>
          Az esemény adatai bármikor kimenthetők a rendszerből egyetlen fájlba, és a kimentett
          fájl visszatölthető. Ezt a lehetőséget azért érdemes rendszeresen használni, mert az
          Ön saját másolata független attól, hogy ez a szolgáltatás elérhető-e.
        </p>
      </Section>

      <Section heading="10. A feltételek változása">
        <p>
          A feltételek lényeges változásakor a fenti hatálybalépési dátumot frissítjük. A
          szolgáltatás további használata a módosított feltételek elfogadását jelenti.
        </p>
      </Section>

      <Section heading="11. Irányadó jog">
        <p>
          A jelen feltételekre a magyar jog az irányadó. Az esetleges jogvitákra a magyar
          bíróságok rendelkeznek joghatósággal.
        </p>
      </Section>

      <LanguageBreak label="English" />

      <Section heading="1. Who provides the service">
        <p>
          The service at <code>salg-o.hu</code> is operated by{" "}
          <strong>Salgótarjáni Dornyay SE</strong> (the “Club”).
        </p>
        <p>
          Registered address: {ADDRESS_EN} · Registration number:{" "}
          {REGISTRATION} · Contact: <strong>{CONTACT}</strong>
        </p>
      </Section>

      <Section heading="2. What the service is">
        <p>
          steel is software for running orienteering and mikrosprint competitions: keeping
          entries, reading SI cards, computing results and publishing them. The service is
          currently provided <strong>free of charge</strong>.
        </p>
        <p>
          By using the service you accept these terms. If you do not accept them, please do not
          use the system.
        </p>
      </Section>

      <Section heading="3. Accounts">
        <p>
          An account is needed to use the system, created either with a Google account or with
          an email address and password. An account belongs to one person; sharing sign-in
          credentials is not permitted.
        </p>
        <p>
          At a venue it is also possible to sign in without an account, using the event’s
          passphrase. Somebody signing in that way acts within the organiser’s responsibility.
        </p>
        <p>
          You are responsible for what is done with your account. If you suspect somebody else
          has access to it, please tell us at the address above without delay.
        </p>
      </Section>

      <Section heading="4. Acceptable use">
        <p>You may not:</p>
        <ul className="ml-5 list-disc space-y-1">
          <li>
            access or alter data you are not entitled to, or attempt to work around the
            permission checks;
          </li>
          <li>deliberately disrupt or overload the service;</li>
          <li>
            use personal data obtained from the system for anything other than running the
            competition;
          </li>
          <li>use the service unlawfully.</li>
        </ul>
        <p>
          The Club may suspend or close an account that breaches these terms.
        </p>
      </Section>

      <Section heading="5. What an organiser is responsible for">
        <p>
          This is the most important section for anybody running an event here. Competitor data
          is entered by the organiser, and <strong>the organiser is responsible</strong> for:
        </p>
        <ul className="ml-5 list-disc space-y-1">
          <li>having a lawful basis for holding that data;</li>
          <li>
            telling competitors that their data is held in this system and that results may be
            public;
          </li>
          <li>
            recording only what running the competition requires, with particular care for
            junior competitors;
          </li>
          <li>deciding whether an event’s results may be published.</li>
        </ul>
        <p>
          The Club is the controller for its own events. Where another club organises an event
          here, that organiser is the controller for its own entrants.
        </p>
      </Section>

      <Section heading="6. Availability">
        <p>
          The service is run by a sports club, by volunteers.{" "}
          <strong>No availability guarantee is given</strong>: the system may be temporarily
          unreachable because of maintenance, a fault, or an outage at one of our providers.
        </p>
        <p>
          That is precisely why race-day operation is built so the machine at the venue works
          without an internet connection and keeps its own copy of the event. Running a
          competition relying on the internet connection alone is not advisable.
        </p>
      </Section>

      <Section heading="7. Liability">
        <p>
          The service is provided “as is”. To the extent the law allows, the Club is not liable
          for indirect or consequential loss arising from use of the service, including lost
          profit, nor for loss arising from incorrect or missing timing data.
        </p>
        <p>
          The official result of a competition is the organiser’s responsibility. The system is
          a tool for producing it, not a substitute for the decision: the organiser must check
          the result before making it official.
        </p>
        <p>
          Nothing here limits liability where the law does not permit it to be limited,
          including for intentional harm or for harm to life, bodily integrity or health.
        </p>
      </Section>

      <Section heading="8. Privacy">
        <p>
          How personal data is handled is set out in the{" "}
          <Link className="underline underline-offset-4" to="/privacy">
            privacy policy
          </Link>
          , which forms part of these terms.
        </p>
      </Section>

      <Section heading="9. Ending and changing the service">
        <p>
          You may ask for your account to be closed at any time at the address above. The Club
          may change or discontinue the service; where a shutdown is planned, affected
          organisers will be told far enough in advance to export their competition data.
        </p>
        <p>
          An event’s data can be exported from the system to a single file at any time, and
          that file can be imported back. It is worth doing this regularly: your own copy does
          not depend on this service being available.
        </p>
      </Section>

      <Section heading="10. Changes to these terms">
        <p>
          If these terms change materially we will update the date at the top. Continuing to
          use the service means accepting the amended terms.
        </p>
      </Section>

      <Section heading="11. Governing law">
        <p>
          These terms are governed by Hungarian law. Hungarian courts have jurisdiction over
          any dispute.
        </p>
      </Section>
    </LegalPage>
  );
}
