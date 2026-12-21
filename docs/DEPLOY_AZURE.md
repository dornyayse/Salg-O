# The deployment

steel_online runs as one Azure Container App in front of Azure Managed Redis, deployed from
`deploy.yml`. This is what that is and why, and the runbook for the parts that are not in a
workflow file.

## The constraint: RedisJSON

`steel_db`'s Redis backend stores every value as a JSON document and speaks `JSON.GET` /
`JSON.SET`. Not optional — it is how the store works — which rules out the obvious cheap choice:

| Service | RedisJSON? | Note |
|---|---|---|
| Azure Cache for Redis — Basic / Standard / Premium | **No** | Retires 30 Sep 2028 anyway |
| Azure Cache for Redis — Enterprise | Yes | Retires 30 Mar 2027; expensive |
| **Azure Managed Redis (AMR)** | **Yes, every tier** | The successor, and the one in use |

**AMR B0 (1 GB)**, around $13/month. A deployment on the £-a-month Basic cache fails on the
first write with an unknown-command error, as this repository's own dev machine did. Prices
moved during 2026 (AMR roughly doubled at one point), so check before committing to a figure.

## Shape

```
                    ┌──────────────────────────────┐
   browsers ───────▶│  Container App: steel_online │
   venue machines   │  API + the frontend bundle   │
                    └──────────────┬───────────────┘
                                   │ TLS, private
                    ┌──────────────▼───────────────┐
                    │  Azure Managed Redis B0      │
                    │  the record for every event  │
                    └──────────────────────────────┘
```

**One container serves both the API and the frontend**, the way steel_app already does with
`rust-embed`. The frontend calls `/api` on its own origin by design, so one origin means no
CORS, no proxy rules and no second hostname to keep in step — and production stops being the
one shape nobody tests. Static Web Apps in front of a Container App backend works too and adds
a CDN, at the price of a second deployment target and a routing file; take that if the frontend
ever needs edge caching.

**The former address sends everybody on.** A request whose `Host` is one the deployment moved
from (`cloud_choice::RENAMED`) is answered with a permanent redirect to the same path at the new
one — pages, `/api`, downloads alike (`moved` in `steel_online/src/main.rs`). The old name's DNS
record and certificate have to stay for that to be reached.

## The proxy

Since 2026-12-21 `salg-o.hu` is proxied by Cloudflare, on its free plan: a flood is turned
away there rather than by a server of half a core, and the server's own address is not what
the name resolves to. Three things hold that together, and each fails quietly without the
others.

(**The deployment's first name, `steel.dornyayse.hu`, is gone** — taken off the container app
the same day, with its certificate. Its zone could not be put on *Full* for the other things
it serves, and on *Flexible* the name only looped. An app that was pointed at it switches
itself to the new name without asking the old one, `cloud_choice::RENAMED`; a bookmark to
it is sent on by a redirect rule in that zone, at Cloudflare's edge, which never reaches
Azure.)

- **The server takes connections from Cloudflare alone.** The container app's ingress allows
  Cloudflare's published ranges (`cloudflare.com/ips-v4`, fifteen rules named `cloudflare-NN`)
  and so refuses everybody else, this build machine included: its own
  `…azurecontainerapps.io` address answers 403. Without this the proxy protects nothing —
  the address is public — and the header below could be written by anybody. When Cloudflare
  changes its ranges (rarely, announced), the rules are replaced as one change: read the
  app's `ingress`, set `ipSecurityRestrictions`, and `PATCH` it back whole (`az rest`), so
  there is no moment with half of them.
- **Whose request it is comes from Cloudflare's header.** `STEEL_CLIENT_ADDRESS_HEADER=
  cf-connecting-ip`, set by `deploy.yml`: behind the proxy the address Azure sees is
  Cloudflare's, the same for everybody at one of its sites, and a limit counted by it would
  shut out a city for one person's guesses (`docs/RATE_LIMITS.md`).
- **A deployment is checked through the front door** (`deploy.yml`, `PUBLIC_URL`), waiting
  for the build it just made to be the one that answers.

On Cloudflare's side, and not in this repository: SSL mode **Full (strict)** (on *Flexible* it
asks the server over plain HTTP, the server redirects to HTTPS, and the name loops for ever);
**Bot Fight
Mode off** and no challenge on `/api`, ever — the apps and a tent are not browsers and cannot
answer one; Rocket Loader and email obfuscation off, which rewrite the pages. What the app
needs fits the free plan: its largest upload is 64 MB (100 allowed), a held request is 25 s
and a live stream says something every 20 s (100 s allowed).

**The certificate on Azure is Cloudflare's own for an origin**, `cloudflare-origin-salg-o-hu`
on the environment, for `salg-o.hu` and `*.salg-o.hu`, valid to **2041-12-17** (installed
2026-12-21). Azure's managed certificate cannot be renewed behind a proxy: it wants the name
to point straight at the environment and the app reachable by its certificate authority, and
neither is so any more. An origin certificate is trusted by Cloudflare and by nobody else,
which is the point of it and its one cost — with the proxy switched off, a browser reaching
the server directly refuses it. Cloudflare sends no reminder before it expires. The files it
was made from are kept off the repository, on the build machine. (Azure's managed one is
still on the environment, unbound, until it lapses on 2027-05-30.)

## What it costs

Monthly, West Europe — **what was billed**, September to November 2026 (Cost Management), not
list price. The first estimate put Redis at $13; it bills about €24, the largest line.

| What | Choice | €/month billed |
|---|---|---|
| Redis | Azure Managed Redis **B0**, 1 GB, HA on — a flat ~€0.80 a day | 23.5–24.9 |
| Compute | Container Apps, 0.5 vCPU / 1 GiB, one replica always on, **at most two** — grows with use (Nov: a race weekend) | 11–22 |
| Code signing | Trusted Signing, Basic account | 8.6–8.8 |
| Image registry | Azure Container Registry **Basic** | 4.3–4.5 |
| Backups | `steelbackups`, GRS, a few hundred MB at most | < 0.1 |
| Organisations' files | `steelfiles`, LRS, private and keyless (`ORG_FILES.md`) | < 0.1 |
| TLS + domain | Container Apps managed certificate | 0 |
| Egress, logs | a club's traffic is megabytes; Log Analytics within its free grant | 0 |
| **Total** | | **~€48–54** |

About €600 a year against a **budget of $2000 a year for everything** (about €155 a month). The
headroom pays for a second replica during a championship weekend, or a bigger Redis as races
accumulate — Redis is the line that grows, since every race stays in it (≈35–50 KB per runner
per race day, two thirds of it change history and sync bookkeeping).

**At most two replicas** (`deploy.yml` sets `--min-replicas 1 --max-replicas 2` on every
deployment): two flat out all month is about $78, three was about $111; a replica idles at about
$12 a month. Ways to spend less: GitHub
Container Registry instead of ACR (−$5), and **scale to zero** outside race season (−$15, at a
cold start on the first request — fine for a directory, wrong on a race morning, so a seasonal
switch rather than a setting).

## Monitoring

`/super-admin/monitoring` shows Redis and the container app as Azure Monitor sees them — memory
and load against the plan, operations, keys, latency; every copy of the app running, its CPU,
memory and restarts, and a line per copy over the last hour or day (`steel_event::monitoring`).

- **Production reads Azure itself**, as its managed identity (`azure_identity`), from the two
  resource ids `deploy.yml` sets on every deployment (`STEEL_MONITOR_APP_ID`,
  `STEEL_MONITOR_REDIS_ID`). It holds **Monitoring Reader** on `rg-steel` (since 2026-12-07) —
  read-only, and it covers the replica list as well as the metrics.
- **Every other server relays** (`STEEL_MONITOR_FROM`, which `dev-stack.sh` sets to production):
  it asks production's same route with the caller's own token, so production decides whether they
  are its administrator and no Azure credential lives on the test machine. Until production runs a
  version with the route, the page says production did not answer.
- One answer per range is kept a minute; Azure's metrics move by the minute and arrive a few
  minutes late.

## Durability, which is not optional

**Redis is the system of record here, not a cache.** Two layers, and they protect against
different things.

**Persistence and the replica** — on the instance itself: an append-only log written every
second (`aofEnabled`, `aofFrequency: 1s`; RDB snapshots off) and high availability (a replica
that takes over). A restart or a failed node loses at most a second. Both copy a *mistake* —
a bad migration, a bug deleting keys, a wipe — everywhere within that second, and neither
survives the resource itself going. Azure Managed Redis has no backups or point-in-time restore
of its own.

### Backups

`.github/workflows/backup.yml`, every night at 02:40 UTC (and by hand), since 2026-11-30:

- **Export** — the database's own export, one gzipped RDB file (about 8 MB, 23 000 keys at the
  start), into the private storage account **`steelbackups`**: `daily/` every night, `monthly/`
  as well on the 1st. Geo-redundant (GRS), no public access, **no account keys** — everything
  is Entra sign-in, and the export is handed a short-lived user-delegation SAS. Soft delete keeps
  a deleted blob or container 14 days.
- **Retention** — the account's lifecycle rules, not the job: daily copies 31 days; monthly ones
  moved to cool after 30 days and deleted after 400. The job never deletes.
- **Restore drill** — after every export, the newest file is loaded into a throwaway Redis 8 on
  the build machine and checked: keys, events, card reads, and an event document read as JSON.
  A backup nobody has loaded is a hope.
- **Who may do it** — its own app registration, *steel backups (GitHub Actions)*, trusted by a
  federated credential for this repository's **`backups`** environment only (main branch only),
  ids in that environment's variables. Two roles: the custom **steel Redis exporter** on
  `steel-redis` — read the database and export it, no import, write or delete — and *Storage
  Blob Data Contributor* on `steelbackups`. Nothing on the resource group.

A failed run is a failed scheduled workflow, which GitHub emails about.

**Restoring.** Download a file (`az storage blob download --auth-mode login`) and load it into
a local Redis 8 to look at it first — `redis-server --dbfilename dump.rdb`, exactly as the drill
does. Putting it back into production is `az redisenterprise database import`, which
**replaces the whole database** and needs more than the backup identity may do; do it from an
administrator's session, with the deployment stopped, after confirming the file is the one.

**The application's own copies** sit beside these: `GET /api/events/{id}/export` is a whole event
in one file, and venue machines take copies of the races they hold on a timer. They cover only
races somebody took to a machine; entries made online, accounts, roles and published results
live in the cloud alone, which is what the export above is for.

## The pipelines

All in `.github/workflows/`. Builds run on the self-hosted runners; see the root `CLAUDE.md` on
seeding their action cache.

**`ci.yml`** — every push and pull request: the Rust suites, `typecheck`, `lint`, the frontend
builds and every `check:*` script. A Redis 8 service container gives the ignored Redis suites
somewhere to run, which is how a `get_by_prefix` bug that broke every format on Redis would have
been caught before a deployment rather than by hand afterwards.

**`release.yml`** — manual, `workflow_dispatch` with `version` and `channel` (`alpha` or
`release`, deciding the tag suffix and whether the GitHub Release is a prerelease). Two jobs:

* **windows**, through the reusable `build-windows.yml` — cross-built on Linux with cargo-xwin
  against `x86_64-pc-windows-msvc`. A Windows runner is the obvious choice and the wrong one: it
  bills at 2×, and this same build runs by hand as `scripts/build-windows.sh`, so CI and a
  developer produce one artifact rather than two that differ unnoticed. It costs the MSI (WiX
  needs Windows), leaving the NSIS `-setup.exe`, which is the installer these machines want.
* **android** — JDK, SDK + NDK, `cargo tauri android build --apk`, signed from a keystore in
  secrets. Release rather than debug: 42 MB against 411 MB.

Both upload to one GitHub Release, whose asset URLs are stable — so a release becomes what the
running deployment offers with no redeploy, `STEEL_APP_DOWNLOAD_WINDOWS` / `_ANDROID` taking a
URL.

**`alpha.yml`** — automatic on every push to `main`: the Windows installer through the same
reusable workflow, replacing one rolling prerelease tagged `alpha`. A fixed tag, so the asset
URL never changes. Android is **not** built here: its signing key identifies the application for
as long as anybody has it installed, and a key handled by an unattended job on every commit is a
key with far more chances to leave in an artifact. Documentation-only pushes are skipped and a
new push cancels the run it superseded.

**`deploy.yml`** — manual, `environment: production` so GitHub asks for approval. Frontend, then
the Rust binary, then the image, then `az containerapp update` to the new tag. Authentication is
**OIDC federated credentials** — a GitHub identity with a role on the resource group — so there
is no long-lived Azure secret to leak. A deployment is one immutable image tag, so rolling back
is redeploying the previous one: thirty seconds, not a rebuild.

**Signing an APK**: an Android app updates only from the key it was signed with. The keystore is
generated once, backed up outside GitHub, and stored base64 in secrets. The throwaway key
`scripts/build-android.sh` makes is for testing and must never reach anybody.

## Secrets

| Secret | For |
|---|---|
| `AZURE_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID` | OIDC login, no password |
| `ANDROID_KEYSTORE_BASE64`, `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` | signing the APK |
| `STEEL_ONLINE_REDIS_URL` | a Container App secret, not in the repo |
| `AZURE_BACKUP_CLIENT_ID`, `AZURE_TENANT_ID`, `AZURE_SUBSCRIPTION_ID` | variables of the `backups` environment, for the backup identity (*Backups*); identifiers, not secrets |
| `firebase-service-account` | minting identities — below |

Firebase's project id and the super-admin uids are configuration rather than secrets and live in
the Container App's environment.

## The service-account key

Pairing (`steel_event::pairing`) and account creation (`firebase_accounts.rs`) mint Firebase
custom tokens, which needs the project's service-account key — the one secret here that can
*make* an identity rather than check one. It can mint a session for any account in the project,
so it lives on this server and nowhere else: not on a venue machine, not in an application, not
in the repository.

From Firebase console → Project settings → Service accounts → Generate new private key:

```bash
az containerapp secret set --name steel-online --resource-group rg-steel \
  --secrets firebase-service-account="$(cat key.json)"
az containerapp update --name steel-online --resource-group rg-steel \
  --set-env-vars FIREBASE_SERVICE_ACCOUNT_JSON=secretref:firebase-service-account
```

Then delete the local copy. Rotating is the same two commands with a new key, then revoking the
old one in the console.

**Without it the routes are not mounted** — the intended state for a checkout and for any
deployment that does not want the key: `POST /api/auth/pairing` answers 404 and both surfaces
fall back to email. Which also means a Container App rebuilt from scratch loses pairing silently,
since nothing else fails without it. The check:

```bash
curl -s -X POST https://salg-o.hu/api/auth/pairing \
  -H 'content-type: application/json' \
  -d '{"verifier_hash":"'"$(printf '0%.0s' {1..64})"'"}'
```

A code back means yes; 404 means the key is not there. It must be for the same project as
`FIREBASE_PROJECT_ID` — a mismatch mints tokens that are valid, signed, and refused at Google for
reasons that read like a client bug, so the server warns about it at startup.

## What hosting does not solve

* **A venue with no internet** still reaches none of this, which is why steel_app holds its own
  copy.
* **Scale.** One replica is right for a club, and two events timed at once by different clubs is
  still one replica's worth of traffic. The point where that stops being true is a long way off.
