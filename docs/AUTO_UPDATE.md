# Getting a newer steel onto a machine

The desktop replaces itself; the phone is updated by Google Play (`docs/GOOGLE_PLAY.md`, since
0.8.48). The desktop half is meant to be replaced by the Microsoft Store one day, at which point
most of this file becomes history. Until then, a venue laptop
that is three releases behind is a laptop whose sync protocol, format list and station
support are all somebody else's, and the way that gets fixed today is somebody noticing.

| | Desktop (Windows) | Android |
|---|---|---|
| Mechanism | `tauri-plugin-updater` | Google Play |
| Who installs | the application, on one press | Play, like any other app |
| Where it looks | `{channel}/latest.json` on a public Azure blob | Play's internal testing track (every deploy) |
| What proves it | minisign signature over the installer | the APK signing key, which Play holds as the app signing key |
| Where in the UI | `UpdateBanner` under the header on every screen — not drawn while this machine runs a race, "Later" puts one version away — and `AppUpdateCard` on the local-network page | `UpdateBanner` asks Play (in-app updates): *Update* downloads in the background, *Install and restart* — not while this phone runs a race |

## The desktop half

### What it installs

The build produces **both** an NSIS installer and the bare `.exe`, and publishes both:
`tauri-plugin-updater` downloads an *installer* and runs it, there being no supported way for a
running executable to replace itself, and copy-and-double-click is still the fastest way to put
steel on a machine at a venue.

`installMode: currentUser`. Per-machine would put a UAC prompt in front of every update, on a
laptop that may be at the finish tent with nobody looking at it. The installer also carries the
WebView2 bootstrapper — without it a machine lacking WebView2 showed a blank window and no
error.

### The chain

1. `steel_app/tauri.updater.conf.json` — the **public** minisign key, committed, and the
   `installMode`. It is a separate file from `tauri.conf.json` and is merged in with
   `--config` by `build-windows.yml` only. A `tauri build` run by hand therefore has no
   update endpoint at all, never goes looking for one, and the frontend draws nothing —
   rather than a developer's copy reporting a failed update check every six hours.
2. `build-windows.yml` builds, then signs the installer with Authenticode (jsign against
   Azure Artifact Signing), then signs it **again** with minisign, then writes
   `latest.json`.
3. `release.yml` (stable) and `alpha.yml` (alpha) upload the installer and then the
   manifest to the blob, through `.github/actions/publish-update`.
4. An installed copy polls its channel's `latest.json` every six hours, and on demand from
   the "Check now" button.

### The ordering that fails silently

**Authenticode first, minisign second.** jsign rewrites the file to put the certificate in
it, so a signature made before that describes a file that no longer exists — every
installed copy rejects the update as tampered with, and nothing in the workflow goes red.
If updates ever start failing with a signature error on every machine at once, this is the
first thing to look at.

Which is why **`createUpdaterArtifacts` is off**, and turning it on is the obvious mistake
to make. It is wrong twice: it signs during bundling, at exactly the wrong moment, and
because a public key is configured it makes `tauri build` refuse to finish the bundle
without `TAURI_SIGNING_PRIVATE_KEY` — putting the signing key in a step that has no
business holding it. That refusal is not theoretical; it is how the first real run of this
workflow failed. The signature is made once, by an explicit `tauri signer sign` after
jsign, over the bytes that are actually uploaded.

**Installer first, manifest second**, on upload. A manifest naming a file that has not
arrived is an update every machine tries and fails; the other way round the manifest is
briefly one release behind, which is what it was a minute ago anyway.

### Channels

`stable/` and `alpha/`, two prefixes in one container. A build only ever writes its own, so
an alpha cannot reach a machine installed from a release.

The alpha version is `0.3.10-alpha.<run number>.<commit>`, and the run number comes before
the commit deliberately. Semver compares prerelease identifiers left to right and
numerically where it can, so `alpha.42.631c3b5` correctly follows `alpha.41.7ff1a2c` —
comparing two commit hashes would order them by accident, and an alpha channel that
occasionally updates *backwards* is worse than one that does not update. The same string is
`STEEL_BUILD`, so the filename and what `/api/version` reports are one thing.

`0.3.10-alpha.42` sorts below `0.3.10`, so an alpha machine takes the stable release of the
same number when it appears. That is correct and intended — and it is why **an alpha is a
prerelease of the release still to come**. The version moves in the commit that is deployed (the
next patch, when production already runs this one), and between a deploy and the next one the
workspace version *is* production's: `scripts/alpha-base-version.sh` then names every alpha
after the next patch (`0.9.2-alpha.N` while 0.9.1 is out), asking production's `/api/version`,
so no alpha sorts below the release already out.

**What each channel asks of a build.** An alpha needs only to build: every push to main is one
(`alpha.yml`). Stable needs the **stable gate** to pass on the same commit
(`stable-gate.yml`, called by `release.yml` for a `v*` tag or a manual run with
`channel: release`), and `release.yml` publishes nothing to `stable/` without it. The gate is
CI again in full, plus the two apps driven through their own webviews (`apptest/`, see
[TESTING_THE_APP.md](TESTING_THE_APP.md)) in the `steel-ci-apptest` image, with an emulator
on the host's KVM. It is meant to grow. Run it by hand to see whether a commit would pass,
which publishes nothing.

**Stable follows production** (since 0.9.2). Once a deploy's new revision answers,
`deploy.yml` tags the deployed commit `v{version}` and starts `release.yml` on that tag — gate,
installer, `stable/latest.json` — so a stable machine is offered what production runs, and only
that. A redeploy of a version whose tag exists starts nothing. Production's download buttons point
at `stable/` too (`STEEL_APP_DOWNLOAD_*`, since 2026-12-03), so the page offers what production
runs. In a release the installer and the APK are built **after** the gate: the runners share one
machine, and either build beside the gate stalled its emulator or its Linux window.

**A machine chooses its line** (`steel_app/src/update_channel.rs`). The channel a build was made
for — the folder its configured endpoint names — is only the default; the update card on the
local-network page switches between *Stable — what production runs* and *Testing — the newest
build* (`alpha/`), the choice kept in a file in the application's configuration folder, which an
update does not replace. Switching asks the chosen line at once and offers its newest build:
**moving to stable may offer an older version** — production's, below the alpha running — and
says so, since that is the point of the choice; within a line, and moving to testing, only a
newer build is offered, so testing never takes a machine below stable. The check and the
install are the app's own commands (`update_channel_check`, `update_channel_install`) rather
than the plugin's JavaScript, which can neither change the endpoint nor allow an older version.
A line with nothing published on it is a failed check that keeps the switch on screen. The
same choice is a switch beside the deployment choice on that page (`UpdateChannelSwitch`), since
somebody testing picks the two together.

**Windows only.** No Linux build is published; the code is not Windows-specific, but a Linux
copy would need an AppImage built, signed and named in `latest.json` first.

### Back to the same page

Both halves write the page down just before installing and open it again on the first start
within half an hour (`steel_ui/src/lib/resumeAfterUpdate.ts`), so an update does not leave
somebody on the start page. `localStorage`, which survives because the window comes back on
the origin it left from; read only once the window has stopped moving (`ensureServedOrigin`).

### Not while a race is running

Installing restarts the process. The lease survives that — it has a TTL and the machine
re-claims it on the way back up — but the serial port to the station is dropped, the queue
being applied stops being applied, and whoever is typing into the window loses the window.
None of those announce themselves.

So `GET /api/machine/races` (`steel_event::master_http::races_running_here`) answers which
races this machine currently masters, the install button is withheld while that is
non-zero, and the reason names the race where the caller has a role on it. The route is
mounted by venue machines only: it walks every event asking for its lease, which is four
reads on a laptop and a scan of the deployment on the cloud.

The check is also never automatic. There is no silent background install, at any hour.

### Where it is offered

`can.updateItself()` — the desktop window and nowhere else.

- **APP_HTTP** (a helper's browser on the venue network) is excluded even though it
  administers the machine in every other respect: a page cannot install software onto a
  laptop across the room, and restarting that machine's master is not a decision to hand to
  whoever is holding the phone. It gets `UpdateBanner` saying the machine is behind.
- **ONLINE** covers a browser on the deployment (nothing installed to update) *and* the
  Android app, which has a Tauri bridge and no updater behind it. Gating on the bridge
  would have offered a phone a button invoking a command that is not registered — the same
  mistake `writeToACard` exists to avoid.

## The Android half

Google Play (`docs/GOOGLE_PLAY.md`). From 0.8.48 the app has **no updater of its own**: Play's
policy forbids an app replacing itself, or pointing at a download that would, any other way.
From 0.8.50 it **asks Play** instead, through Play's in-app updates (`tauri-plugin-play-update`).
The APK is still built for every alpha and offered on the website for a phone without Play; it
does not update itself, and its `android.json` remains only for the download page's version
and size.

**The last self-update.** Phones on a build from 0.7.30 to 0.8.47 still read their channel's
`android.json` and install what it names — which is now a build with no updater. So each of
them makes exactly one more update, onto a version that stops asking; from there it is Play,
or the website by hand.

Play updates a sideloaded copy in place, and the website's APK installs over Play's, because
the signing key is the same one. **This is the quiet reason `ANDROID_KEYSTORE_BASE64` must never
be regenerated**: a new key is a
new application as far as the phone is concerned, and every installed copy has to be
removed by hand first.

### Which key that is, and how to check an APK is ours

Alias `STEEL`, valid until 2053, and every published APK carries v1, v2 and v3 signatures:

```
subject     C=HU, O=Dornyay Sportegyesulet, CN=Dornyay Sportegyesulet
SHA-256     CF:88:E1:53:36:50:42:6F:AE:40:84:44:C6:A5:13:98:13:DF:E9:72:B9:35:D7:78:98:92:79:0B:47:54:E0:56
```

`apksigner verify --print-certs steel_*.apk` answers it, and so does
`unzip -p x.apk META-INF/STEEL.RSA | openssl pkcs7 -inform DER -print_certs` on a machine
with no Android SDK. A debug-signed build would say `CN=Android Debug, O=Android, C=US`
instead — which is what `build-android.yml` falls back to when the keystore secret is
missing, so this is the one check that tells a real build from that fallback.

`ANDROID_KEY_PASSWORD` is deliberately **not set** and that is correct, not an oversight:
`keytool` produces a PKCS12 keystore, which has one password for the store and the key
inside it, so the workflow falls back to `ANDROID_KEYSTORE_PASSWORD`.

### Azure signing cannot do this one

The Trusted Signing account (`rg-steel-app`) that signs the Windows executables is not an
option for the APK, for two separate reasons and the second is the one that settles it.
It signs Authenticode — PE files, MSIX, catalogs — and an APK signature is a different
construction over the zip that `apksigner` builds itself. And its certificates are valid
for **three days**, which is exactly right for a timestamped executable and exactly wrong
here: an APK's signing identity has to be stable for as long as anybody has the application
installed, which is why this one runs to 2053. Moving to any new key, however well kept,
means every phone uninstalls and reinstalls.

The link banner's comparison (pre-0.7.30 APKs, venue browsers) reads `GET /api/app/downloads`,
whose version is the deployment's own unless `STEEL_APP_DOWNLOAD_VERSION` says otherwise; on a
rolling channel it has none and the banner stays quiet.

## Setting it up

### The signing key — do this once, and keep it

```bash
tauri signer generate -w ~/.steel/steel-updater.key
```

The public half goes in `steel_app/tauri.updater.conf.json`. The private half goes into
this repository's secrets and **nowhere else**:

```bash
gh secret set TAURI_SIGNING_PRIVATE_KEY < ~/.steel/steel-updater.key
gh secret set TAURI_SIGNING_PRIVATE_KEY_PASSWORD   # empty if the key has no password
```

Losing the private key means no installed copy can ever be updated again — the public half
is compiled into every build already out there, and a new keypair is not that one. Back it
up somewhere that is not this machine and not this repository.

A build with no key still produces both executables and publishes them; what it does not
produce is a manifest, and the job summary says so. That is the honest outcome: an unsigned
update is not one.

### The blob — already made, this is what it is

`steelupdates` in `rg-steel`, West Europe, Standard_LRS, Hot, one container `app` with
blob-level public read. Created with:

```bash
az storage account create -n steelupdates -g rg-steel -l westeurope \
  --sku Standard_LRS --kind StorageV2 --access-tier Hot \
  --allow-blob-public-access true --https-only true --min-tls-version TLS1_2 \
  --allow-shared-key-access false
az storage container-rm create --storage-account steelupdates -g rg-steel -n app \
  --public-access blob
```

Two of those flags are decisions rather than defaults. **`--allow-shared-key-access
false`** turns off the account keys entirely, so the only way to write here is an Entra
identity with a role — which means there is no long-lived secret to leak and nothing to
rotate; `--auth-mode login` in the workflow is what that costs. And
**`container-rm create`** is the management-plane call: with shared keys off, the ordinary
`storage container create` has no credential to use.

`--public-access blob` makes *blobs* readable, not the container: an anonymous
`?restype=container&comp=list` answers 404, so the contents cannot be enumerated by
somebody who does not already know a name.

Writing is `steel-github-deploy` (the service principal the deployment already uses) with
**Storage Blob Data Contributor** scoped to this account alone — not the resource group.
It reaches it through the existing `github-signing` federated credential, which is why the
publishing jobs declare `environment: signing`.

The container being public and unauthenticated is the point: a venue laptop has to fetch an
update having signed in to nothing. Nothing on it is trusted for being there — the minisign
key is what makes the contents merely *available*. Somebody who could write to that
container could take updates away; they could not make one.

### The layout, and why installers live one level down

```
app/
  stable/latest.json                                          the updater's manifest
  stable/builds/steel_0.3.11_x64-setup.exe                    what that manifest names
  stable/steel-setup.exe                                      the download page's address
  stable/steel.apk
  alpha/latest.json
  alpha/builds/steel_0.3.11-alpha.42.631c3b5_x64-setup.exe
  alpha/steel-setup.exe
  alpha/steel.apk
```

**Two addresses for one installer, on purpose.** A manifest has to name one exact file, or
the signature in it describes something else. A download page needs the opposite: an address
written into a deployment's configuration once that is still right after the next push. On a
rolling channel those are different requirements, so the versioned copy is what the updater
is told about and the stable alias is what the page links to.

**The account's default service version has to be raised for that to work at all.** An
anonymous request carries no `x-ms-version`, so Azure answers it with the account's
`defaultServiceVersion` — which starts as **2009-09-19**, from before `Content-Disposition`
was a thing a blob could have. The header is stored, `az storage blob list` shows it, and
the browser is simply never sent it, so every download is called `steel-setup.exe` and
nothing anywhere reports a problem. Fixed once, per account:

```bash
az storage account blob-service-properties update \
  --account-name steelupdates -g rg-steel --default-service-version 2022-11-02
```

The alias costs nothing to tell apart afterwards, because it is uploaded with a
`Content-Disposition` naming the build it currently is — the URL is `alpha/steel-setup.exe`
and the file that lands in somebody's Downloads folder is
`steel_0.3.12-alpha.150.e6beb60_x64-setup.exe`. Both aliases are `no-cache`, so a new build
is picked up rather than served from a proxy for a day.

The APK gets an alias and **no** versioned copy: nothing points at a versioned APK — there is
no manifest for it — so a second 45 MB blob per push would be storage bought for nobody. Its
content type is `application/vnd.android.package-archive`, which is the whole difference
between a link that offers to install on a phone and one that appears to do nothing.

The alpha channel gets one installer per push to main and nothing deletes them, so there is
a lifecycle rule: **delete blobs under `app/alpha/builds/` 60 days after they were last
written**. A lifecycle rule matches a prefix and nothing else — no suffix, no glob — so with
the installers sitting *beside* the manifest, the only rule that could reach them could also
reach `latest.json`, and a quiet fortnight would end with the alpha channel returning 404 to
every machine on it. The extra path segment is what makes the rule exact.

Stable is not pruned. It is a dozen files a year, and an old installer URL still resolving
is a feature rather than an oversight.

### What it costs

Standard GPv2 Hot LRS, West Europe: €0.0172/GB/month stored, €0.0474/10,000 writes,
€0.0038/10,000 reads, egress **free to 100 GB/month** then €0.0702/GB.

The number every other figure multiplies is that the NSIS installer is **9 MB** (the bare
executable is 38 MB — LZMA does very well on a Rust binary). Thirty alpha builds a month held
for 60 days settles the container near half a gigabyte: under a cent a month. A hundred
machines polling `latest.json` four times a day is 12,000 reads, under half a cent. A hundred
machines taking two updates a month is 1.8 GB against a 100 GB allowance — it would take
roughly 11,000 downloads in a month to leave the free tier at all.

So: **effectively zero**, on Azure Sponsorship credit. Worth knowing only because that is the
number that moves if steel is ever handed to a federation rather than a club.

### The repository variables

- `AZURE_UPDATE_STORAGE_ACCOUNT` = `steelupdates`. Unset means no channel is published and
  the job summary says so, which is what a fork gets.
- `STEEL_UPDATE_BASE_URL`, only if the account is not the one written into
  `build-windows.yml`'s `UPDATE_BASE_URL`.

### What the deployment is set to

`steel-online` points its download page at the **alpha** channel for now:

```
STEEL_APP_DOWNLOAD_WINDOWS  https://steelupdates.blob.core.windows.net/app/alpha/steel-setup.exe
STEEL_APP_DOWNLOAD_ANDROID  https://steelupdates.blob.core.windows.net/app/alpha/steel.apk
STEEL_APP_DOWNLOAD_CHANNEL  alpha
```

Moving it to releases is changing `alpha` to `stable` in all three, and nothing else.

`STEEL_APP_DOWNLOAD_CHANNEL` is what stops the page inventing a version number over an
address that moves. With it set the buttons read "latest alpha"; set
`STEEL_APP_DOWNLOAD_VERSION` instead — the more specific claim, and it wins where both are
set — when a deployment is pinned to one known build.

**One consequence.** The venue browser's "that machine is behind" banner works by comparing
the installed version against the one on offer, and a rolling channel does not report one — so
while the deployment points at a channel, that banner does not appear. It does not appear
*wrongly*, which is the part that matters. Fixing it properly means the server learning which
build is behind a channel, by reading that channel's `latest.json`, rather than the page
guessing.

### The image

`makensis` builds the installer and comes from the `nsis` package, added to
`.github/windows.Dockerfile`. Tauri fetches NSIS's own headers and its `nsis_tauri_utils`
plugin at bundle time into `XDG_CACHE_HOME`, which the workflow points at the workspace so
that is a download per machine rather than per run. **Rebuild the Windows CI image before
the first release** or the build stops at `makensis not found`, after the whole cross-build
has run.

## What is deliberately not here

- **No silent or automatic install.** See "not while a race is running".
- **No rollback.** The manifest names one version; going back is installing an older
  release by hand from the GitHub release page.
- **No macOS or Linux.** One line in `useInstallUpdate` (`relaunch` from
  `tauri-plugin-process`) and a second platform key in the manifest, on the day either is
  built.
- **No test of the Azure or Let's-Encrypt-shaped parts.** The blob upload and the minisign
  round trip need a real account and a real key, and a mock would only prove the mock
  agrees with itself — the same reason `cert_issue.rs` has none.
