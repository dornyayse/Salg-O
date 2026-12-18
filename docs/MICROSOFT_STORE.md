# Microsoft Store

The desktop app is listed in the Microsoft Store as **Salg-O**, an *EXE or MSI* product. The
Store hosts nothing for such a product: a submission names an **installer URL on our blob**, and
the Store downloads it from there and runs it silently (`/S`) every time somebody installs.

## Updates come from the app, not the Store

The Store updates only MSIX packages. An EXE product installed from it is an ordinary installed
program afterwards, and a new submission changes only what *new* installs get. So the Store
build keeps steel's own updater (`docs/AUTO_UPDATE.md`) and follows the **stable** channel; a
new submission is still made for each stable release, so first installs start current.

MSIX would hand updates to the Store, at the price of a second packaging pipeline and a
container (virtualised AppData, an install under `WindowsApps`) whose effect on the local
server, the firewall prompt and the station would only be learnt at a venue. Not taken.

## Two installers from one build

`build-windows.yml` with `store: true` (run by `store.yml`, by hand) differs from the website's
installer in two places:

| | Website (`alpha.yml`, `release.yml`) | Store (`store.yml`) |
|---|---|---|
| WebView2 | fetched during setup if missing (`downloadBootstrapper`) | **inside the installer** (`offlineInstaller`), which the Store requires; about 130 MB more |
| Updates from | the alpha or stable channel | stable |
| Where it is put | `{channel}/builds/`, alphas deleted after 60 days | `store/builds/<version>-<commit>/`, never deleted or overwritten |

Same application otherwise — one identifier, one install folder — so a Store install and a
website install are one installation, and either installer updates the other.

## Submitting

The first submission is by hand in Partner Center: the package URL from `store.yml`'s summary,
silent switch `/S`, the listing (Hungarian and English, as on Google Play), desktop screenshots,
`https://salg-o.hu/privacy`, the age rating, category Sports.

Later submissions are meant to go through the Store submission API for EXE/MSI products
(`https://api.store.microsoft.com`), as an Entra application linked to Partner Center with the
**Manager** role (Developer is refused with "Insufficient Privileges"). The repository holds its
`MS_STORE_CLIENT_SECRET` and, as variables, `MS_STORE_TENANT_ID`, `MS_STORE_CLIENT_ID`,
`MS_STORE_SELLER_ID` and `MS_STORE_PRODUCT_ID`. The API cannot see a product before its first
submission ("No Product Found"), which is why that one is by hand.
