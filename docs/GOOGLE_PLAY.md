# Google Play

The Android app is published through Google Play, package `hu.dornyayse.steel`, listed as
**Salg-O**. Since 0.8.48 Play is how a phone is updated: the app has no updater of its own,
because Play's policy forbids an app replacing itself, or pointing at a download that would, by
any other route (`docs/AUTO_UPDATE.md`, *The Android half*).

## What happens on a deploy

`deploy.yml` has two jobs from one commit, side by side: the cloud, and **`google-play`**, which
calls `build-android.yml` with `play_track: internal`:

1. builds an **App Bundle** (`--aab`, arm64) instead of an APK, carrying the Rust library's
   symbol table so Play's crash and ANR reports name functions rather than addresses — which
   takes the NDK's path *and* version and clearing Tauri's `keepDebugSymbols`
   (`build-android.yml` says why);
2. signs it with `jarsigner` and the APK's key (`ANDROID_KEYSTORE_BASE64`);
3. keeps a copy on the build machine;
4. sends it to the **internal testing** track with `scripts/play-upload.sh`, named
   `<version> (<commit>)` with a one-line note in Hungarian and English — or, for one release,
   the repository variables `GOOGLE_PLAY_NOTES_HU` / `GOOGLE_PLAY_NOTES_EN`.

Testers have it within minutes, through the Play Store, like any update. A redeploy of an older
tag sends nothing: Play has that build already. Without the `GOOGLE_PLAY_SERVICE_ACCOUNT_JSON`
secret the bundle is built and kept, the step warns, and the deploy is otherwise unaffected.

Closed testing and production are **promoted by hand** in Play Console from a build testers
have already had — never sent straight from a commit.

### Telling the phone

`tauri-plugin-play-update` asks Play, through its in-app updates, whether a newer version is
waiting for **this user** — Play decides, track included, so an internal tester is offered the
internal build and nobody else is. The banner (`UpdateBanner`, `can.updateFromPlay()`) offers
*Update*, which shows Play's own sheet and downloads in the background (the *flexible* flow), then
*Install and restart*, withheld while the phone runs a race. A copy not installed from Play —
the website's APK — answers `not_from_play` and shows nothing. Play gives an app no way to know
which track its user is on, so nothing here tries to.

Testing it needs two versions on Play: the one installed and a newer one released to the
tester's track. Play can take a while to offer a new release to an app that has just asked.

### The version code

Play refuses a version code it has seen, and a redeploy keeps the version (it moves in
the commit that is deployed — `AUTO_UPDATE.md`). So Play's code is Tauri's own for the version
(`major*1000000 + minor*1000 + patch`, 0.8.48 → 8048), times a thousand, plus the deploy run's
number modulo 1000: 8 048 0xx. Two properties matter:

- **Above every APK of the same version**, which keeps Tauri's code — so a phone can move from
  the website's APK to Play's build in place.
- **Rising with every deploy.** It wraps only if one version is deployed across a multiple of a
  thousand runs; bump the version if Play ever refuses a code as used.

Play's ceiling is 2 100 000 000, which this scheme reaches at version 2.1.0.

**Both builds pass `version` in `--config`.** `tauri.conf.json` has none, and without one Tauri
writes no version into the Gradle project, so Gradle's defaults win: every APK up to 0.8.48 said
"1.0", code 1, and so did Play's first draft — the explicit code was dropped with it.

### The signing key

**Play holds the APK's key as the app signing key**, enrolled once with *"use my own key"*, and
the same key is the upload key. That is what lets one phone take the website's APK and Play's
build interchangeably. A Google-generated key would have made them two applications, and every
phone moving between them would uninstall first — losing its own database, the races it holds
and any unsent reads. The key itself: `docs/AUTO_UPDATE.md`, *The signing key*.

## Setting it up — once, in this order

Steps 1 to 4 are in Google's consoles and are the owner's; the repository needs nothing more.

1. **Play Console → Create app**: name *Salg-O*, default language Hungarian, app, free.
2. **App signing** (Test and release → Setup → App signing): choose *use a key from a Java
   keystore*, download Google's PEPK tool and run it against the release keystore with
   encryption to Google's key, as the page shows; upload what it writes. Not "let Google
   generate one" — see above.
3. **The first bundle, by hand.** Run a deploy; take the `.aab` from
   the build machine and upload it in Play Console → Testing → Internal
   testing → Create release. The API cannot create an app's first release.
4. **A service account for the upload.**
   - Google Cloud console, project `steel-77f4f`: enable the *Google Play Android Developer API*,
     create a service account (no project roles), add a JSON key and download it.
   - Play Console → Users and permissions → Invite: the service account's address, access to
     **this app only**, permission *Release to testing tracks*.
   - Store the key as a repository secret, from your own terminal, and delete the file:
     `gh secret set GOOGLE_PLAY_SERVICE_ACCOUNT_JSON -R dornyayse/steel < key.json`

From the next deploy on, the build arrives in internal testing on its own. If Play answers
*"Only releases with status draft may be created on draft app"*, the app has not finished its
first console release yet: set the repository variable `GOOGLE_PLAY_RELEASE_STATUS` to `draft`
until it has, then delete it.

**Why a key and not OIDC**, unlike Azure: workload identity federation for Google needs a pool
and a provider set up from `gcloud`, which this machine does not have. The key can do one thing —
release this app to testing tracks — and that is what Play Console grants it, so a leak costs a
test build somebody did not intend rather than the account. Moving to federation is a change to
step 4 and to one step of `build-android.yml`.

## The store listing

Texts, screenshots and the feature graphic live in Play Console, in Hungarian (`hu-HU`) and
English (`en-GB`); account deletion is `https://salg-o.hu/delete-account`, privacy
`https://salg-o.hu/privacy`. Reviewers sign in with the test account given under App content →
App access.
