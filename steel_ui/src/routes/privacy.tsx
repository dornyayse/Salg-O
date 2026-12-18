import { createFileRoute } from "@tanstack/react-router";

import { LanguageBreak, LegalPage, Section } from "@/components/LegalPage";

export const Route = createFileRoute("/privacy")({
  head: () => ({
    meta: [
      { title: "Adatkezelési tájékoztató · Privacy policy · steel" },
      {
        name: "description",
        content:
          "How steel handles personal data: competitors, accounts, card reads, and what Google Sign-In gives us.",
      },
    ],
  }),
  component: PrivacyPage,
});

/** Everything under this document was checked against what the software actually does. */
const UPDATED = "Hatályos / In effect from: 2026-12-05";

const CONTACT = "developer@dornyayse.hu";

/** The Club's registered seat, as it appears in the court register. */
const ADDRESS_HU = "3100 Salgótarján, Forgách Antal út 42., Magyarország";
const ADDRESS_EN = "3100 Salgótarján, Forgách Antal út 42., Hungary";

/** Bírósági nyilvántartási szám — the association's court registration number. */
const REGISTRATION = "12-02-0000151";

function PrivacyPage() {
  return (
    <LegalPage
      title="Adatkezelési tájékoztató"
      subtitle="steel — versenynevezés, időmérés és eredményszámítás"
      updated={UPDATED}
    >
      <Section heading="1. Ki kezeli az adatokat">
        <p>
          Az adatkezelő a <strong>Salgótarjáni Dornyay SE</strong> (a továbbiakban:
          „Egyesület”), amely a <code>salg-o.hu</code> címen elérhető szolgáltatást
          üzemelteti.
        </p>
        <p>
          Székhely: {ADDRESS_HU} · Nyilvántartási szám:{" "}
          {REGISTRATION}
        </p>
        <p>
          Adatvédelmi kapcsolattartás: <strong>{CONTACT}</strong>
        </p>
        <p>
          Jelenleg az Egyesület a saját versenyeit rendezi ezen a rendszeren, és ezek
          tekintetében ő az adatkezelő. Ha a jövőben más egyesület is rendez itt versenyt, a
          saját nevezőinek adatai tekintetében az a szervező egyesület lesz az adatkezelő, az
          Egyesület pedig adatfeldolgozóként tárhelyet biztosít.
        </p>
      </Section>

      <Section heading="2. Mire való a szolgáltatás">
        <p>
          A steel tájékozódási futó és mikrosprint versenyek lebonyolítására készült:
          nevezések nyilvántartása, SI chipek kiolvasása, eredmények kiszámítása és
          közzététele.
        </p>
      </Section>

      <Section heading="3. Milyen adatokat kezelünk">
        <p>
          <strong>a) Felhasználói fiókok</strong> — szervezők, versenybírók, időmérők. A
          belépés Google-fiókkal vagy e-mail-cím és jelszó megadásával történik, a Google
          Firebase Authentication szolgáltatásán keresztül. Tárolt adatok: azonosító (uid),
          e-mail cím, az e-mail cím megerősítettsége, megjelenítendő név, profilkép
          hivatkozása, valamint az első és az utolsó belépés időpontja.
        </p>
        <p>
          Amit a felhasználó maga ad meg a profiljában: vezeték- és keresztnév, becenév (egy
          háromjegyű megkülönböztető számmal), a saját SI dugókáinak száma, valamint
          feltöltött profilkép. Feltöltött kép híján a szerver a{" "}
          <strong>Gravatar</strong> szolgáltatásnál (Automattic Inc.) kérdezi meg, van-e az e-mail
          címhez kép — ehhez a cím SHA-256 lenyomatát küldi el, magát a címet nem —, és a
          választ egy hétig tárolja; a látogató böngészője így a Gravatarral nem kerül
          kapcsolatba. A szervezetek logót tölthetnek fel.
        </p>
        <p>
          Aki több szervezetnek tagja, egyszerre egy nevében jár el; a választását tároljuk, és
          minden változásnál rögzítjük, melyik szervezet nevében és milyen szerepkörben történt.
          A szervezet adminisztrátorai látják, mit tettek a tagok a szervezet nevében. Ha egy
          gép a helyszínen versenyt vezet, a szervezetek tagjai közül csak azoknak a szerepkörét
          kapja meg, akik az adott versenyen jogosultsággal bírnak.
        </p>
        <p>
          <strong>b) Versenyzők</strong> — név, egyesület, kategória, SI chip száma,
          rajtszám, rajtidő, születési dátum, státusz, valamint a versenyen elért eredmény és
          a bélyegzési (részidő-) adatok. Ezeket rendszerint a szervező egyesület viszi fel a
          nevezés alapján, nem maga az érintett.
        </p>
        <p>
          <strong>c) Helyszíni segítők</strong> — aki fiók nélkül, a verseny jelszavával lép
          be, egy általa választott nevet és egy háromjegyű azonosítót kap (például
          „Anna#546”). Ehhez nem tartozik e-mail cím és fiók.
        </p>
        <p>
          <strong>d) Működési adatok</strong> — változásnapló arról, hogy ki mit módosított és
          mikor; a kiolvasott chipek tartalma; szerveroldali naplók.
        </p>
      </Section>

      <Section heading="4. Milyen jogalapon">
        <p>
          <strong>A verseny lebonyolítása</strong> — a nevezéssel létrejövő jogviszony
          teljesítése, illetve a szervező jogos érdeke (GDPR 6. cikk (1) b) és f) pont).
        </p>
        <p>
          <strong>Az eredmények közzététele</strong> — a sportág jogos érdeke, hogy a
          versenyeredmény nyilvános és utólag is ellenőrizhető legyen (GDPR 6. cikk (1) f)
          pont). Azt, hogy egy verseny eredménye nyilvános-e, a szervező dönti el; a nem
          publikált versenyek adatai csak a jogosultak számára láthatók.
        </p>
        <p>
          <strong>Felhasználói fiókok</strong> — a szolgáltatás nyújtásához szükséges (GDPR 6.
          cikk (1) b) pont).
        </p>
      </Section>

      <Section heading="5. A Google-fiókkal történő belépésről">
        <p>
          A Google-lal való belépéskor kizárólag az <em>alapszintű profiladatokat</em> és az{" "}
          <em>e-mail címet</em> kérjük le. Ezen kívül semmilyen adathoz nem kérünk és nem
          kapunk hozzáférést: sem a levelezéshez, sem a névjegyekhez, sem a Drive
          tartalmához, sem a naptárhoz.
        </p>
        <p>
          A Google-tól kapott adatokat kizárólag arra használjuk, hogy azonosítsuk, ki lépett
          be, és hogy megmutassuk a nevét azoknak, akikkel egy versenyen dolgozik. Nem adjuk
          tovább, nem hirdetünk belőle, és nem kapcsoljuk össze más forrásból származó
          adattal. A Google saját adatkezeléséről a{" "}
          <a
            className="underline underline-offset-4"
            href="https://policies.google.com/privacy"
            target="_blank"
            rel="noreferrer"
          >
            policies.google.com/privacy
          </a>{" "}
          címen olvashat.
        </p>
      </Section>

      <Section heading="6. Ki fér hozzá az adatokhoz">
        <p>
          Az adatokhoz a szervező egyesület azon tagjai férnek hozzá, akiknek az adott
          versenyen szerepük van, a szerepükhöz tartozó mértékben. Az Egyesület
          rendszergazdái a rendszer üzemeltetéséhez szükséges mértékben férnek hozzá.
        </p>
        <p>Igénybe vett adatfeldolgozók:</p>
        <ul className="ml-5 list-disc space-y-1">
          <li>
            <strong>Microsoft Azure</strong> (Nyugat-Európa régió) — tárhely és adatbázis.
          </li>
          <li>
            <strong>Google Firebase Authentication</strong> — a belépés kezelése.
          </li>
          <li>
            Csak az Ön hozzájárulásával (lásd 11. pont): <strong>Google Analytics</strong> és{" "}
            <strong>Microsoft Clarity</strong> — látogatottságmérés; <strong>Google Térkép</strong>{" "}
            és <strong>OpenStreetMap</strong> (OpenStreetMap Foundation) — a verseny helyszíneinek
            térképe.
          </li>
        </ul>
        <p>
          A verseny napján a helyszínen működő gép a verseny adatairól helyi másolatot tart,
          hogy internetkapcsolat nélkül is lehessen versenyt rendezni. Ez a másolat a
          szervező egyesület eszközén marad.
        </p>
      </Section>

      <Section heading="7. Hol tároljuk az adatokat">
        <p>
          A versenyadatok az Európai Unión belül, a Microsoft Azure nyugat-európai régiójában
          tárolódnak. A belépéshez tartozó adatokat a Google kezeli a saját feltételei
          szerint, és azokat az Európai Gazdasági Térségen kívülre is továbbíthatja az Európai
          Bizottság általános szerződési feltételei (SCC) alapján.
        </p>
      </Section>

      <Section heading="8. Meddig őrizzük">
        <p>
          <strong>
            Jelenleg nincs automatikus törlés: a versenyadatok addig maradnak meg, amíg a
            szervező egyesület a törlésüket nem kéri.
          </strong>{" "}
          Ez a rendszer mai működésének őszinte leírása, nem egy szándék megfogalmazása.
        </p>
        <p>
          Törlést a fenti címen bármikor lehet kérni, és azt észszerű határidőn belül
          elvégezzük. Fontos tudni, hogy egy már közzétett versenyeredményből egyetlen
          versenyző törlése az eredménylistát meghamisítaná; ilyen esetben a kérést egyedileg
          mérlegeljük, és a törlés helyett rendszerint az azonosításra alkalmas adatok
          szűkítése a megoldás.
        </p>
        <p>
          A szervezet nevében végzett tevékenység naplóját 90 napig őrizzük. A profil adatai
          (név, becenév, dugókák, kép) a fiók törlésével törlődnek.
        </p>
      </Section>

      <Section heading="9. Milyen jogai vannak">
        <p>
          Ön kérheti a személyes adataihoz való hozzáférést, azok helyesbítését, törlését, a
          kezelés korlátozását, tiltakozhat a kezelés ellen, és kérheti az adathordozhatóságot.
          Kérését a <strong>{CONTACT}</strong> címen jelezheti.
        </p>
        <p>
          Panasszal a Nemzeti Adatvédelmi és Információszabadság Hatósághoz fordulhat: 1055
          Budapest, Falk Miksa utca 9–11., levelezési cím: 1363 Budapest, Pf. 9.,{" "}
          <a
            className="underline underline-offset-4"
            href="https://naih.hu"
            target="_blank"
            rel="noreferrer"
          >
            naih.hu
          </a>
          . Emellett bírósághoz is fordulhat.
        </p>
      </Section>

      <Section heading="10. Kiskorúak adatai">
        <p>
          Utánpótlás-versenyeken kiskorúak is indulnak. A nevezést ilyenkor a szervező vagy a
          nevező egyesület, illetve a szülő teszi meg, és a kiskorú adatainak megadásáért ő
          felel. A kiskorúakról ugyanazokat az adatokat kezeljük, mint bármely más
          versenyzőről, és nem gyűjtünk róluk többet. Ha úgy találja, hogy gyermeke adata
          indokolatlanul szerepel a rendszerben, kérjük, írjon a fenti címre.
        </p>
      </Section>

      <Section heading="11. Sütik és helyi tárolás">
        <p>
          <strong>
            Hirdetési követést nem használunk. Látogatottságmérés és beágyazott térkép csak az Ön
            hozzájárulásával töltődik be.
          </strong>{" "}
          Az első látogatáskor a weboldal megkérdezi, mihez járul hozzá; a döntést a lap alján
          lévő „Sütik kezelése” linkkel bármikor megváltoztathatja vagy visszavonhatja. Az
          alkalmazások (asztali és androidos) egyiket sem töltik be.
        </p>
        <ul className="ml-5 list-disc space-y-1">
          <li>
            <strong>Analitika</strong> — Google Analytics 4 (Google Ireland Ltd.) és Microsoft
            Clarity (Microsoft Ireland Operations Ltd.). Azt mérik, hányan és hogyan használják az
            oldalt: megtekintett oldalak, kattintások, görgetés, eszköz- és böngészőadatok,
            álnevesített azonosítóval. A Clarity a munkamenetet visszajátszható formában is
            rögzítheti; a beírt szövegeket elfedi. Hirdetési célra nem használjuk, és a Google
            hirdetési funkcióit kikapcsoltuk. Az adatok az Egyesült Államokba is továbbításra
            kerülhetnek, az EU–USA adatvédelmi keretrendszer alapján.
          </li>
          <li>
            <strong>Térképek</strong> — a verseny oldalán a helyszín Google Térképe (Google Ireland
            Ltd.), illetve ha több helyszíne van, mindegyik egy OpenStreetMap-térképen
            (OpenStreetMap Foundation, Egyesült Királyság). Betöltéskor a Google, illetve az
            OpenStreetMap Foundation megkapja az Ön IP-címét; a Google sütiket is elhelyezhet, az
            OpenStreetMap nem. Hozzájárulás nélkül helyette egy link jelenik meg, amely csak
            rákattintáskor nyitja meg a térképet.
          </li>
        </ul>
        <p>
          <strong>Az alkalmazások naplója.</strong> Az asztali és az androidos alkalmazás
          bejelentkezve néhány percenként elküldi a saját működési naplóját a rendszer
          rendszergazdáinak, hogy egy verseny közben jelentkező hibát utólag ki lehessen vizsgálni.
          A napló technikai sorokat tartalmaz (kérések, szinkronizálás, hibák, a dugókaolvasó
          eseményei), benne fiók-azonosítókat és versenyneveket; jelszót és belépési tokent nem,
          ezeket elküldés előtt kitakarjuk. 30 napig őrizzük, és csak a rendszergazdák látják.
          Az alkalmazás „Helyi hálózat” oldalán kikapcsolható.
        </p>
        <p>
          A böngésző helyi tárolójában a beállításait őrizzük — nyelv, világos vagy sötét
          megjelenés, dátum- és időformátum —, valamint egy jelzést arról, hogy be van-e
          lépve, hogy az oldal ne villanjon fel kijelentkezett állapotban. A belépéshez
          tartozó munkamenetet a Google Firebase kezeli.
        </p>
      </Section>

      <Section heading="12. A tájékoztató változása">
        <p>
          Ha a tájékoztató lényegesen változik, a fenti hatálybalépési dátumot frissítjük. A
          korábbi változatok a szolgáltatás forráskódjának változástörténetében nyomon
          követhetők.
        </p>
      </Section>

      <LanguageBreak label="English" />

      <Section heading="1. Who processes the data">
        <p>
          The data controller is <strong>Salgótarjáni Dornyay SE</strong> (the “Club”), which
          operates the service at <code>salg-o.hu</code>.
        </p>
        <p>
          Registered address: {ADDRESS_EN} · Registration number:{" "}
          {REGISTRATION}
        </p>
        <p>
          Privacy contact: <strong>{CONTACT}</strong>
        </p>
        <p>
          At present the Club runs its own competitions on this system and is the controller
          for them. If another club organises an event here in future, that organising club is
          the controller for its own entrants and the Club acts as a processor providing the
          hosting.
        </p>
      </Section>

      <Section heading="2. What the service is for">
        <p>
          steel is built to run orienteering and mikrosprint competitions: keeping entries,
          reading SI cards, computing results and publishing them.
        </p>
      </Section>

      <Section heading="3. What data we hold">
        <p>
          <strong>a) User accounts</strong> — organisers, officials, timekeepers. Sign-in is
          by Google account or by email address and password, through Google Firebase
          Authentication. Stored: identifier (uid), email address, whether that address is
          verified, display name, profile picture URL, and the first and last time we saw a
          sign-in.
        </p>
        <p>
          What a user gives in their profile: family and first name, a nickname (with a
          three-digit tag that tells it apart), the numbers of their own SI cards, and a
          picture they upload. With no picture uploaded, the server asks{" "}
          <strong>Gravatar</strong> (Automattic Inc.) whether the email address has one — sending
          the SHA-256 hash of the address, not the address — and keeps the answer for a week;
          the visitor’s browser never contacts Gravatar. Organisations may upload a logo.
        </p>
        <p>
          Somebody in several organisations acts as one at a time; we store the choice, and
          every change records which organisation it was made as and in which role. An
          organisation’s administrators see what members did in its name. A machine running a
          race at the venue receives the roles of only those members of its organisations who
          hold a role on that race.
        </p>
        <p>
          <strong>b) Competitors</strong> — name, club, class, SI card number, bib number,
          start time, date of birth, status, the result achieved and the punch (split) data.
          These are normally entered by the organising club from the entry, not by the person
          themselves.
        </p>
        <p>
          <strong>c) Helpers at the venue</strong> — somebody signing in with the event
          passphrase rather than an account gets a name they choose and a three-digit tag (for
          example “Anna#546”). No email address and no account are involved.
        </p>
        <p>
          <strong>d) Operational data</strong> — a change log of who altered what and when;
          the contents of cards that were read; server logs.
        </p>
      </Section>

      <Section heading="4. On what legal basis">
        <p>
          <strong>Running the competition</strong> — performance of the relationship created
          by the entry, and the organiser’s legitimate interest (GDPR Article 6(1)(b) and
          (f)).
        </p>
        <p>
          <strong>Publishing results</strong> — the legitimate interest of the sport in a
          public and afterwards-checkable record of a competition (Article 6(1)(f)). Whether
          an event’s results are public is the organiser’s decision; an unpublished event is
          visible only to those with a role on it.
        </p>
        <p>
          <strong>User accounts</strong> — necessary to provide the service (Article 6(1)(b)).
        </p>
      </Section>

      <Section heading="5. About signing in with Google">
        <p>
          When you sign in with Google we request only your <em>basic profile</em> and your{" "}
          <em>email address</em>. We request and receive nothing else: no access to your mail,
          your contacts, your Drive or your calendar.
        </p>
        <p>
          What we receive from Google is used only to know who has signed in and to show your
          name to the people you are running an event with. It is not sold, not shared for
          advertising, and not combined with data from anywhere else. Google’s own handling of
          your data is described at{" "}
          <a
            className="underline underline-offset-4"
            href="https://policies.google.com/privacy"
            target="_blank"
            rel="noreferrer"
          >
            policies.google.com/privacy
          </a>
          .
        </p>
      </Section>

      <Section heading="6. Who has access">
        <p>
          Members of the organising club who have a role on an event can see it, to the extent
          their role allows. The Club’s administrators have the access needed to operate the
          system.
        </p>
        <p>Processors used:</p>
        <ul className="ml-5 list-disc space-y-1">
          <li>
            <strong>Microsoft Azure</strong> (West Europe region) — hosting and database.
          </li>
          <li>
            <strong>Google Firebase Authentication</strong> — handling sign-in.
          </li>
          <li>
            Only with your consent (see section 11): <strong>Google Analytics</strong> and{" "}
            <strong>Microsoft Clarity</strong> — measuring use; <strong>Google Maps</strong> and{" "}
            <strong>OpenStreetMap</strong> (OpenStreetMap Foundation) — the map of a race’s venues.
          </li>
        </ul>
        <p>
          On the day, the machine at the venue keeps a local copy of the event so that a
          competition can be run without an internet connection. That copy stays on the
          organising club’s own equipment.
        </p>
      </Section>

      <Section heading="7. Where the data is held">
        <p>
          Competition data is stored inside the European Union, in Microsoft Azure’s West
          Europe region. Sign-in data is handled by Google under its own terms and may be
          transferred outside the European Economic Area under the European Commission’s
          standard contractual clauses.
        </p>
      </Section>

      <Section heading="8. How long we keep it">
        <p>
          <strong>
            There is currently no automatic deletion: competition data stays until the
            organising club asks for it to be removed.
          </strong>{" "}
          That is an honest description of how the system works today rather than a statement
          of intent.
        </p>
        <p>
          Deletion can be requested at the address above at any time and will be carried out
          within a reasonable period. Note that removing a single competitor from results that
          have already been published would falsify the result list; in such a case we
          consider the request individually, and the usual answer is to reduce the identifying
          detail rather than to delete the entry.
        </p>
        <p>
          The log of what was done in an organisation’s name is kept for 90 days. Profile
          details (name, nickname, cards, picture) go when the account is deleted.
        </p>
      </Section>

      <Section heading="9. Your rights">
        <p>
          You may request access to your personal data, its correction or erasure, restriction
          of processing, object to processing, and request data portability. Write to{" "}
          <strong>{CONTACT}</strong>.
        </p>
        <p>
          You may complain to the Hungarian National Authority for Data Protection and Freedom
          of Information (NAIH): 1055 Budapest, Falk Miksa utca 9–11., postal address 1363
          Budapest, Pf. 9.,{" "}
          <a
            className="underline underline-offset-4"
            href="https://naih.hu"
            target="_blank"
            rel="noreferrer"
          >
            naih.hu
          </a>
          . You may also go to court.
        </p>
      </Section>

      <Section heading="10. Children’s data">
        <p>
          Junior competitors take part in orienteering events. In such cases the entry is made
          by the organising or entering club, or by a parent, who is responsible for the data
          they supply. We hold the same data about a junior as about any other competitor and
          collect no more. If you believe your child’s data is held here without good reason,
          please write to the address above.
        </p>
      </Section>

      <Section heading="11. Cookies and local storage">
        <p>
          <strong>
            We use no advertising tracking. Usage measurement and the embedded map load only with
            your consent.
          </strong>{" "}
          On your first visit the website asks what you agree to; you can change or withdraw
          that at any time with “Manage cookies” at the bottom of the page. The apps (desktop and
          Android) load neither.
        </p>
        <ul className="ml-5 list-disc space-y-1">
          <li>
            <strong>Analytics</strong> — Google Analytics 4 (Google Ireland Ltd.) and Microsoft
            Clarity (Microsoft Ireland Operations Ltd.). They measure how many people use the site
            and how: pages viewed, clicks, scrolling, device and browser details, under a
            pseudonymous identifier. Clarity may also record a session in a form that can be
            replayed; typed text is masked. It is not used for advertising, and Google’s
            advertising features are switched off. Data may be transferred to the United States
            under the EU–US Data Privacy Framework.
          </li>
          <li>
            <strong>Maps</strong> — the Google map of a race’s venue on its page (Google Ireland
            Ltd.), or, where it has several, all of them on an OpenStreetMap map (OpenStreetMap
            Foundation, United Kingdom). When it loads, Google or the OpenStreetMap Foundation
            receives your IP address; Google may also set cookies, OpenStreetMap sets none. Without
            consent a link is shown instead, which opens the map only when followed.
          </li>
        </ul>
        <p>
          <strong>The apps’ logs.</strong> The desktop and Android apps, while signed in, send
          their own operating log to the system’s administrators every few minutes, so that a
          problem during a race can be looked into afterwards. The log holds technical lines
          (requests, syncing, errors, the card station’s events), including account identifiers
          and race names; not passwords or sign-in tokens, which are masked before it is sent. It
          is kept for 30 days and only administrators can see it. It can be switched off on the
          app’s “Local network” page.
        </p>
        <p>
          Your browser’s local storage holds your preferences — language, light or dark
          appearance, date and time format — and a note of whether you are signed in, so the
          page does not flash a signed-out state on load. The sign-in session itself is
          handled by Google Firebase.
        </p>
      </Section>

      <Section heading="12. Changes to this notice">
        <p>
          If this notice changes materially we will update the date at the top. Earlier
          versions can be followed in the change history of the service’s source code.
        </p>
      </Section>
    </LegalPage>
  );
}
