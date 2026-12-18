use std::{collections::BTreeMap, path::Path};

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::instrument;

use crate::Core;

/// On-disk representation of a namespace snapshot.
/// Keys are relative (without the `namespace:` prefix).
#[derive(Serialize, Deserialize)]
struct BackupFile {
    namespace: String,
    /// Sorted by key for stable, human-readable diffs.
    entries: BTreeMap<String, Value>,
}

impl Core {
    /// Write every key in `namespace` (data + change entries) to a UTF-8 YAML file.
    #[instrument(level = "info", skip(self, file_path))]
    pub async fn backup(&self, namespace: &str, file_path: impl AsRef<Path>) -> Result<()> {
        let prefix = crate::core::helpers::db_namespace_prefix(namespace);
        let raw = self.db.get_by_prefix::<Value>(&prefix, "$").await?;

        let entries: BTreeMap<String, Value> = raw
            .into_iter()
            .map(|(full_key, val)| {
                let rel = full_key.strip_prefix(&prefix).unwrap_or(&full_key).to_owned();
                (rel, val)
            })
            .collect();

        tracing::info!(namespace, count = entries.len(), "writing backup");

        let file = BackupFile { namespace: namespace.to_owned(), entries };
        let yaml = serde_yaml::to_string(&file)?;
        tokio::fs::write(file_path, yaml.as_bytes()).await?;
        Ok(())
    }

    /// Export every key in `namespace` whose relative key starts with `prefix`
    /// (data entries **and** their change tracks) to a UTF-8 YAML file.
    ///
    /// Change entries live at `_change:{key}:{ts}:{seq}`, so they do not share the
    /// data key's prefix; this scans both `{prefix}` and `_change:{prefix}` so the
    /// matching data keys and their history are exported together. The on-disk
    /// format matches [`Core::backup`], so an export is importable via
    /// [`Core::import`]. Pass `prefix = ""` to export the whole namespace.
    #[instrument(level = "info", skip(self, file_path))]
    pub async fn export(
        &self,
        namespace: &str,
        prefix: &str,
        file_path: impl AsRef<Path>,
    ) -> Result<()> {
        // The namespace is a Redis hash tag in the stored key — see `Core`'s `db_key` —
        // so a scan has to carry the braces or it matches nothing.
        let ns_prefix = crate::core::helpers::db_namespace_prefix(namespace);
        let data_prefix = format!("{ns_prefix}{prefix}");
        let change_prefix = format!("{ns_prefix}_change:{prefix}");

        let mut entries: BTreeMap<String, Value> = BTreeMap::new();
        for scan in [&data_prefix, &change_prefix] {
            let raw = self.db.get_by_prefix::<Value>(scan, "$").await?;
            for (full_key, val) in raw {
                let rel = full_key.strip_prefix(&ns_prefix).unwrap_or(&full_key).to_owned();
                entries.insert(rel, val);
            }
        }

        tracing::info!(namespace, prefix, count = entries.len(), "exporting");

        let file = BackupFile { namespace: namespace.to_owned(), entries };
        let yaml = serde_yaml::to_string(&file)?;
        tokio::fs::write(file_path, yaml.as_bytes()).await?;
        Ok(())
    }

    /// Restore a namespace from a YAML backup file.
    ///
    /// Fails immediately if **any** key in the backup's namespace already exists
    /// in the database — no partial writes occur in that case.
    #[instrument(level = "info", skip(self, file_path))]
    pub async fn import(&self, file_path: impl AsRef<Path>) -> Result<()> {
        let bytes = tokio::fs::read(file_path).await?;
        let content = std::str::from_utf8(&bytes)?;
        let file: BackupFile = serde_yaml::from_str(content)?;

        let namespace = &file.namespace;
        let prefix = crate::core::helpers::db_namespace_prefix(namespace);

        let existing = self.db.get_by_prefix::<Value>(&prefix, "$").await?;
        if !existing.is_empty() {
            bail!(
                "namespace '{namespace}' already has {} key(s) in the database; \
                 import aborted (no data was written)",
                existing.len()
            );
        }

        tracing::info!(namespace, count = file.entries.len(), "importing backup");

        for (rel_key, value) in &file.entries {
            self.db.set(&crate::core::helpers::db_key(namespace, rel_key), value).await?;
        }
        Ok(())
    }
}
