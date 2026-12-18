# Files an organisation hosts

An organisation can keep drivers and documents on steel for others to download — a printer's
USB driver, a station's manual. `steel_event/src/org_files.rs`, the organisation's *Files* page
(`steel_ui/src/routes/organisations.$org.files.tsx`).

## Who may do what

| | Who |
|---|---|
| Let an organisation host files | a global administrator, on the organisation's *Settings* page (`PUT /api/super-admin/organisations/{id}/uploads`) |
| Upload, retitle, re-share, delete | the organisation's administrators, once it may host files |
| Download | as each file says: its **members**, **anybody signed in**, or **anybody** |

A refusal is a `404`, as everywhere (`http_error`): a members' file is not advertised to anybody
else.

**Files are not scanned for malware, by decision** (2026-12-03). The defence is the allow-list
of organisations, an allow-list of types (`zip 7z exe msi inf cat sys pdf txt apk`), a 25 MB cap,
100 files per organisation, and the SHA-256 shown beside every file and sent with every download
(`x-content-sha256`). A download is always an attachment (`Content-Disposition`, `nosniff`), never
rendered.

## Where the bytes are

Steel decides access; storage only obeys. The list is in the database (`org_files` namespace,
`{org_id}:{file_id}`); the bytes are in a private Azure container that only steel_online reaches:

- Storage account **`steelfiles`** (rg-steel, West Europe, Standard_LRS, Hot): no public access,
  **shared keys off**, blob and container soft delete 14 days. Container **`files`**, blobs at
  `{org_id}/{file_id}`.
- steel_online's **system-assigned managed identity** has *Storage Blob Data Contributor* on that
  **container** only. It asks the Container App's identity endpoint (`IDENTITY_ENDPOINT`,
  `IDENTITY_HEADER`) for a storage token and calls the blob REST API with it: no key, no SAS.
- **Uploads and downloads both pass through steel_online.** No link to the bytes exists outside
  a request steel has checked, and the role can stay scoped to one container (a signed download
  link would need a user-delegation key, granted at the account). Drivers are small; at a
  championship's scale the proxying is not a load worth designing around.

Configuration: `STEEL_FILES_AZURE_ACCOUNT=steelfiles` (and `STEEL_FILES_AZURE_CONTAINER`, default
`files`) on the deployment; `STEEL_FILES_DIR` for a directory instead, which the dev stack uses.
Neither set: the pages say the server has nowhere to keep files.

Cost: storage at about €0.02 per GB-month, operations negligible, and downloads inside Azure's
first 100 GB of monthly egress — cents a month for a shelf of drivers.

**Licensing is the uploader's to mind.** Some vendors forbid redistributing their drivers;
linking to the vendor's page is the alternative.
