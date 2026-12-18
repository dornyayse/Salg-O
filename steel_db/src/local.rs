use std::{path::Path, sync::Arc};

use anyhow::{anyhow, Result};
use redb::{Database as RedbDatabase, ReadableDatabase, ReadableTable, TableDefinition};
use serde::{de::DeserializeOwned, Serialize};

use crate::database::JsonType;
use crate::ops::{clamp_index, json_clear, resolve_index};

const TABLE: TableDefinition<&str, &str> = TableDefinition::new("steel_local_store");

#[derive(Clone)]
pub(crate) struct Database {
    db: Arc<RedbDatabase>,
}

impl Database {
    pub(crate) fn open(path: impl AsRef<Path>) -> Result<Self> {
        let db = RedbDatabase::create(path)?;
        Ok(Self { db: Arc::new(db) })
    }

    pub(crate) async fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        let json = tokio::task::spawn_blocking(move || -> Result<Option<String>> {
            let rtx = db.begin_read()?;
            let table = match rtx.open_table(TABLE) {
                Ok(t) => t,
                Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
                Err(e) => return Err(anyhow!(e)),
            };
            Ok(table.get(key.as_str())?.map(|g| g.value().to_owned()))
        })
        .await??;

        match json {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    pub(crate) async fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        let json = serde_json::to_string(value)?;
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let wtx = db.begin_write()?;
            {
                let mut table = wtx.open_table(TABLE)?;
                table.insert(key.as_str(), json.as_str())?;
            }
            wtx.commit()?;
            Ok(())
        })
        .await??;
        Ok(())
    }

    pub(crate) async fn get_path<T: DeserializeOwned>(&self, key: &str, path: &str) -> Result<Option<T>> {
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        let json = tokio::task::spawn_blocking(move || -> Result<Option<String>> {
            let rtx = db.begin_read()?;
            let table = match rtx.open_table(TABLE) {
                Ok(t) => t,
                Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
                Err(e) => return Err(anyhow!(e)),
            };
            Ok(table.get(key.as_str())?.map(|g| g.value().to_owned()))
        })
        .await??;

        let s = match json {
            None => return Ok(None),
            Some(s) => s,
        };
        let doc: serde_json::Value = serde_json::from_str(&s)?;
        let ptr = jsonpath_to_pointer(path);
        let sub = if ptr.is_empty() { Some(&doc) } else { doc.pointer(&ptr) };
        sub.map(|v| serde_json::from_value(v.clone())).transpose().map_err(Into::into)
    }

    pub(crate) async fn set_path<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<()> {
        let ptr = jsonpath_to_pointer(path);
        let new_val = serde_json::to_value(value)?;
        let db = Arc::clone(&self.db);
        let key = key.to_owned();

        tokio::task::spawn_blocking(move || -> Result<()> {
            let existing: Option<String> = {
                let rtx = db.begin_read()?;
                match rtx.open_table(TABLE) {
                    Ok(table) => table.get(key.as_str())?.map(|g| g.value().to_owned()),
                    Err(redb::TableError::TableDoesNotExist(_)) => None,
                    Err(e) => return Err(anyhow!(e)),
                }
            };

            let mut doc: serde_json::Value = match existing {
                Some(s) => serde_json::from_str(&s)?,
                None => {
                    if ptr.is_empty() {
                        serde_json::Value::Null
                    } else {
                        return Err(anyhow!("key '{}' does not exist; create the root value first", key));
                    }
                }
            };

            if ptr.is_empty() {
                doc = new_val;
            } else {
                *doc.pointer_mut(&ptr)
                    .ok_or_else(|| anyhow!("path not found in document"))? = new_val;
            }

            let updated = serde_json::to_string(&doc)?;
            let wtx = db.begin_write()?;
            {
                let mut table = wtx.open_table(TABLE)?;
                table.insert(key.as_str(), updated.as_str())?;
            }
            wtx.commit()?;
            Ok(())
        })
        .await??;

        Ok(())
    }

    pub(crate) async fn delete(&self, key: &str) -> Result<()> {
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let wtx = db.begin_write()?;
            {
                let mut table = wtx.open_table(TABLE)?;
                table.remove(key.as_str())?;
            }
            wtx.commit()?;
            Ok(())
        })
        .await??;
        Ok(())
    }

    pub(crate) async fn delete_path(&self, key: &str, path: &str) -> Result<()> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();

        tokio::task::spawn_blocking(move || -> Result<()> {
            let existing: Option<String> = {
                let rtx = db.begin_read()?;
                match rtx.open_table(TABLE) {
                    Ok(table) => table.get(key.as_str())?.map(|g| g.value().to_owned()),
                    Err(redb::TableError::TableDoesNotExist(_)) => return Ok(()),
                    Err(e) => return Err(anyhow!(e)),
                }
            };

            let s = match existing {
                None => return Ok(()),
                Some(s) => s,
            };

            let mut doc: serde_json::Value = serde_json::from_str(&s)?;

            if ptr.is_empty() {
                let wtx = db.begin_write()?;
                {
                    let mut table = wtx.open_table(TABLE)?;
                    table.remove(key.as_str())?;
                }
                wtx.commit()?;
                return Ok(());
            }

            let (parent_ptr, field) = ptr.rsplit_once('/').unwrap_or(("", &ptr));
            let parent = if parent_ptr.is_empty() {
                &mut doc
            } else {
                doc.pointer_mut(parent_ptr)
                    .ok_or_else(|| anyhow!("path not found in document"))?
            };

            match parent {
                serde_json::Value::Object(map) => { map.remove(field); }
                serde_json::Value::Array(arr) => {
                    let idx: usize = field.parse()
                        .map_err(|_| anyhow!("invalid array index '{}'", field))?;
                    if idx < arr.len() { arr.remove(idx); }
                }
                _ => return Err(anyhow!("path not found in document")),
            }

            let updated = serde_json::to_string(&doc)?;
            let wtx = db.begin_write()?;
            {
                let mut table = wtx.open_table(TABLE)?;
                table.insert(key.as_str(), updated.as_str())?;
            }
            wtx.commit()?;
            Ok(())
        })
        .await??;

        Ok(())
    }

    pub(crate) async fn arr_append<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<Option<usize>> {
        let new_val = serde_json::to_value(value)?;
        self.mutate_arr(key, path, move |arr| {
            arr.push(new_val);
            Ok(arr.len())
        })
        .await
    }

    pub(crate) async fn arr_insert<T: Serialize>(&self, key: &str, path: &str, index: i64, value: &T) -> Result<Option<usize>> {
        let new_val = serde_json::to_value(value)?;
        self.mutate_arr(key, path, move |arr| {
            let len = arr.len();
            if (index as usize) > len {
                return Err(anyhow!("index out of bounds"));
            }
            arr.insert(index as usize, new_val);
            Ok(arr.len())
        })
        .await
    }

    pub(crate) async fn arr_pop<T: DeserializeOwned>(&self, key: &str, path: &str, index: i64) -> Result<Option<T>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();

        let popped: Option<serde_json::Value> = tokio::task::spawn_blocking(move || -> Result<Option<serde_json::Value>> {
            let existing = read_raw(&db, &key)?;
            let s = match existing {
                None => return Ok(None),
                Some(s) => s,
            };
            let mut doc: serde_json::Value = serde_json::from_str(&s)?;
            let arr = match get_arr_mut(&mut doc, &ptr) {
                None => return Ok(None),
                Some(a) => a,
            };
            if arr.is_empty() {
                return Ok(None);
            }
            let idx = resolve_index(index, arr.len())
                .ok_or_else(|| anyhow!("index out of bounds"))?;
            let val = arr.remove(idx);
            let updated = serde_json::to_string(&doc)?;
            write_raw(&db, &key, &updated)?;
            Ok(Some(val))
        })
        .await??;

        popped.map(|v| serde_json::from_value(v)).transpose().map_err(Into::into)
    }

    pub(crate) async fn arr_trim(&self, key: &str, path: &str, start: i64, stop: i64) -> Result<Option<usize>> {
        self.mutate_arr(key, path, move |arr| {
            let len = arr.len();
            let s = clamp_index(start, len);
            let e = clamp_index(stop, len);
            if s > e || len == 0 {
                arr.clear();
            } else {
                *arr = arr.drain(s..=e).collect();
            }
            Ok(arr.len())
        })
        .await
    }

    pub(crate) async fn arr_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();

        tokio::task::spawn_blocking(move || -> Result<Option<usize>> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(None),
                Some(s) => s,
            };
            let doc: serde_json::Value = serde_json::from_str(&s)?;
            let target = if ptr.is_empty() { Some(&doc) } else { doc.pointer(&ptr) };
            Ok(target.and_then(|v| v.as_array()).map(|a| a.len()))
        })
        .await?
    }

    pub(crate) async fn arr_index<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<Option<i64>> {
        let search = serde_json::to_value(value)?;
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();

        tokio::task::spawn_blocking(move || -> Result<Option<i64>> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(None),
                Some(s) => s,
            };
            let doc: serde_json::Value = serde_json::from_str(&s)?;
            let target = if ptr.is_empty() { Some(&doc) } else { doc.pointer(&ptr) };
            let arr = match target.and_then(|v| v.as_array()) {
                None => return Ok(None),
                Some(a) => a,
            };
            let idx = arr.iter().position(|v| v == &search)
                .map(|i| i as i64)
                .unwrap_or(-1);
            Ok(Some(idx))
        })
        .await?
    }

    pub(crate) async fn num_incr(&self, key: &str, path: &str, delta: f64) -> Result<Option<f64>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        // **Read inside the write transaction**, so it is atomic as `JSON.NUMINCRBY` is: redb has
        // one writer at a time. A read in a transaction of its own let two increments read the
        // same number — a replication session handed one position to two writes.
        tokio::task::spawn_blocking(move || -> Result<Option<f64>> {
            let wtx = db.begin_write()?;
            let new_val = {
                let mut table = wtx.open_table(TABLE)?;
                let current = table.get(key.as_str())?.map(|g| g.value().to_owned());
                let Some(s) = current else { return Ok(None) };
                let mut doc: serde_json::Value = serde_json::from_str(&s)?;
                let Some(node) = get_node_mut(&mut doc, &ptr) else { return Ok(None) };
                let Some(n) = node.as_f64() else { return Ok(None) };
                let new_val = n + delta;
                *node = serde_json::json!(new_val);
                table.insert(key.as_str(), serde_json::to_string(&doc)?.as_str())?;
                new_val
            };
            wtx.commit()?;
            Ok(Some(new_val))
        })
        .await?
    }

    pub(crate) async fn toggle(&self, key: &str, path: &str) -> Result<Option<bool>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Option<bool>> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(None),
                Some(s) => s,
            };
            let mut doc: serde_json::Value = serde_json::from_str(&s)?;
            let node = match get_node_mut(&mut doc, &ptr) {
                None => return Ok(None),
                Some(v) => v,
            };
            let new_val = match node.as_bool() {
                None => return Ok(None),
                Some(b) => !b,
            };
            *node = serde_json::Value::Bool(new_val);
            write_raw(&db, &key, &serde_json::to_string(&doc)?)?;
            Ok(Some(new_val))
        })
        .await?
    }

    pub(crate) async fn clear(&self, key: &str, path: &str) -> Result<usize> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || -> Result<usize> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(0),
                Some(s) => s,
            };
            let mut doc: serde_json::Value = serde_json::from_str(&s)?;
            let node = match get_node_mut(&mut doc, &ptr) {
                None => return Ok(0),
                Some(v) => v,
            };
            let cleared = json_clear(node);
            if cleared {
                write_raw(&db, &key, &serde_json::to_string(&doc)?)?;
            }
            Ok(cleared as usize)
        })
        .await?
    }

    pub(crate) async fn str_append(&self, key: &str, path: &str, suffix: &str) -> Result<Option<usize>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        let suffix = suffix.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Option<usize>> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(None),
                Some(s) => s,
            };
            let mut doc: serde_json::Value = serde_json::from_str(&s)?;
            let node = match get_node_mut(&mut doc, &ptr) {
                None => return Ok(None),
                Some(v) => v,
            };
            let new_str = match node.as_str() {
                None => return Ok(None),
                Some(s) => format!("{}{}", s, suffix),
            };
            let len = new_str.len();
            *node = serde_json::Value::String(new_str);
            write_raw(&db, &key, &serde_json::to_string(&doc)?)?;
            Ok(Some(len))
        })
        .await?
    }

    pub(crate) async fn str_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Option<usize>> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(None),
                Some(s) => s,
            };
            let doc: serde_json::Value = serde_json::from_str(&s)?;
            Ok(get_node(&doc, &ptr).and_then(|v| v.as_str()).map(|s| s.len()))
        })
        .await?
    }

    pub(crate) async fn obj_keys(&self, key: &str, path: &str) -> Result<Option<Vec<String>>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Option<Vec<String>>> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(None),
                Some(s) => s,
            };
            let doc: serde_json::Value = serde_json::from_str(&s)?;
            Ok(get_node(&doc, &ptr).and_then(|v| v.as_object()).map(|m| m.keys().cloned().collect()))
        })
        .await?
    }

    pub(crate) async fn obj_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Option<usize>> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(None),
                Some(s) => s,
            };
            let doc: serde_json::Value = serde_json::from_str(&s)?;
            Ok(get_node(&doc, &ptr).and_then(|v| v.as_object()).map(|m| m.len()))
        })
        .await?
    }

    /// A prefix listing, done inside one read transaction.
    ///
    /// redb keys are ordered, so this is a range from the prefix with an early break — the
    /// cost is the number of keys *matched*, not the number stored. `without` is checked
    /// before the value is parsed, which is the expensive half: skipping the change log
    /// while listing documents halves both the reads and the JSON.
    pub(crate) async fn range<T: DeserializeOwned + Send + 'static>(
        &self,
        range: crate::database::Range<'_>,
    ) -> Result<Vec<(String, T)>> {
        let ptr = jsonpath_to_pointer(range.path);
        let db = Arc::clone(&self.db);
        let prefix = range.prefix.to_owned();
        let without = range.without.map(str::to_owned);

        tokio::task::spawn_blocking(move || -> Result<Vec<(String, T)>> {
            let rtx = db.begin_read()?;
            let table = match rtx.open_table(TABLE) {
                Ok(t) => t,
                Err(redb::TableError::TableDoesNotExist(_)) => return Ok(vec![]),
                Err(e) => return Err(anyhow!(e)),
            };

            let mut results = Vec::new();
            for entry in table.range(prefix.as_str()..)? {
                let (k, v) = entry?;
                let key = k.value();
                if !key.starts_with(prefix.as_str()) {
                    break;
                }
                if without.as_deref().is_some_and(|w| key.starts_with(w)) {
                    continue;
                }
                let doc: serde_json::Value = serde_json::from_str(v.value())?;
                if let Some(node) = get_node(&doc, &ptr)
                    && let Ok(val) = serde_json::from_value::<T>(node.clone())
                {
                    results.push((key.to_owned(), val));
                }
            }
            Ok(results)
        })
        .await?
    }

    /// The keys the range holds, in order, without reading a value.
    pub(crate) async fn keys(&self, range: crate::database::Range<'_>) -> Result<Vec<String>> {
        let db = Arc::clone(&self.db);
        let prefix = range.prefix.to_owned();
        let without = range.without.map(str::to_owned);

        tokio::task::spawn_blocking(move || -> Result<Vec<String>> {
            let rtx = db.begin_read()?;
            let table = match rtx.open_table(TABLE) {
                Ok(t) => t,
                Err(redb::TableError::TableDoesNotExist(_)) => return Ok(vec![]),
                Err(e) => return Err(anyhow!(e)),
            };

            let mut found = Vec::new();
            for entry in table.range(prefix.as_str()..)? {
                let (k, _) = entry?;
                let key = k.value();
                if !key.starts_with(prefix.as_str()) {
                    break;
                }
                if without.as_deref().is_some_and(|w| key.starts_with(w)) {
                    continue;
                }
                found.push(key.to_owned());
            }
            Ok(found)
        })
        .await?
    }

    /// Up to `limit` keys under `prefix`, newest (greatest) first, each strictly before
    /// `before` when given — with their values. A backwards walk of the ordered table.
    pub(crate) async fn newest(
        &self,
        prefix: &str,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, serde_json::Value)>> {
        let db = Arc::clone(&self.db);
        let prefix = prefix.to_owned();
        let end = before.map_or_else(|| format!("{prefix}\u{ff}"), str::to_owned);
        tokio::task::spawn_blocking(move || -> Result<Vec<(String, serde_json::Value)>> {
            let rtx = db.begin_read()?;
            let table = match rtx.open_table(TABLE) {
                Ok(t) => t,
                Err(redb::TableError::TableDoesNotExist(_)) => return Ok(vec![]),
                Err(e) => return Err(anyhow!(e)),
            };
            let mut found = Vec::new();
            for entry in table.range(prefix.as_str()..end.as_str())?.rev() {
                if found.len() >= limit {
                    break;
                }
                let (k, v) = entry?;
                if !k.value().starts_with(prefix.as_str()) {
                    break;
                }
                found.push((k.value().to_owned(), serde_json::from_str(v.value())?));
            }
            Ok(found)
        })
        .await?
    }

    /// How many keys the range holds, without reading a value.
    ///
    /// redb's keys are ordered, so this walks the range and stops — the same shape as
    /// `range`, minus the part that costs: no value is fetched from the table and no JSON is
    /// parsed. The Redis side answers the same question with `ZLEXCOUNT`.
    pub(crate) async fn count(&self, range: crate::database::Range<'_>) -> Result<usize> {
        let db = Arc::clone(&self.db);
        let prefix = range.prefix.to_owned();
        let without = range.without.map(str::to_owned);

        tokio::task::spawn_blocking(move || -> Result<usize> {
            let rtx = db.begin_read()?;
            let table = match rtx.open_table(TABLE) {
                Ok(t) => t,
                Err(redb::TableError::TableDoesNotExist(_)) => return Ok(0),
                Err(e) => return Err(anyhow!(e)),
            };

            let mut found = 0;
            for entry in table.range(prefix.as_str()..)? {
                let (k, _) = entry?;
                let key = k.value();
                if !key.starts_with(prefix.as_str()) {
                    break;
                }
                if without.as_deref().is_some_and(|w| key.starts_with(w)) {
                    continue;
                }
                found += 1;
            }
            Ok(found)
        })
        .await?
    }

    /// Reads many keys in **one** read transaction.
    ///
    /// It used to be a loop over `get_path`, which meant a `spawn_blocking` hop and a fresh
    /// redb read transaction per key — so reading three hundred documents was three hundred
    /// of each. It also meant the reads were not of one moment: a write landing half way
    /// through gave the caller a mixture of before and after. One transaction is both faster
    /// and a single consistent snapshot, which is what the Redis side has always given.
    pub(crate) async fn mget<T: DeserializeOwned + Send + 'static>(
        &self,
        keys: &[&str],
        path: &str,
    ) -> Result<Vec<Option<T>>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let keys: Vec<String> = keys.iter().map(|k| (*k).to_owned()).collect();

        tokio::task::spawn_blocking(move || -> Result<Vec<Option<T>>> {
            let rtx = db.begin_read()?;
            let table = match rtx.open_table(TABLE) {
                Ok(t) => t,
                Err(redb::TableError::TableDoesNotExist(_)) => {
                    return Ok(keys.iter().map(|_| None).collect());
                }
                Err(e) => return Err(anyhow!(e)),
            };

            let mut out = Vec::with_capacity(keys.len());
            for key in &keys {
                let Some(raw) = table.get(key.as_str())? else {
                    out.push(None);
                    continue;
                };
                let doc: serde_json::Value = serde_json::from_str(raw.value())?;
                out.push(match get_node(&doc, &ptr) {
                    // A named key that is not a `T` is an error, exactly as `get` treats it:
                    // the caller asked for this one, so a surprise is a mistake rather than
                    // a neighbour to skip.
                    Some(node) => Some(serde_json::from_value::<T>(node.clone())?),
                    None => None,
                });
            }
            Ok(out)
        })
        .await?
    }

    pub(crate) async fn mset(&self, triples: &[(&str, &str, serde_json::Value)]) -> Result<()> {
        for (key, path, value) in triples {
            self.set_path(key, path, value).await?;
        }
        Ok(())
    }

    pub(crate) async fn export_prefix(&self, prefix: &str) -> Result<Vec<(String, crate::database::RawValue)>> {
        let db = Arc::clone(&self.db);
        let prefix = prefix.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Vec<(String, crate::database::RawValue)>> {
            let rtx = db.begin_read()?;
            let table = match rtx.open_table(TABLE) {
                Ok(t) => t,
                Err(redb::TableError::TableDoesNotExist(_)) => return Ok(Vec::new()),
                Err(e) => return Err(anyhow!(e)),
            };
            let mut out = Vec::new();
            for item in table.range(prefix.as_str()..)? {
                let (key, value) = item?;
                if !key.value().starts_with(prefix.as_str()) {
                    break;
                }
                let v: serde_json::Value = serde_json::from_str(value.value())?;
                out.push((key.value().to_owned(), crate::database::RawValue::Json { v }));
            }
            Ok(out)
        })
        .await?
    }

    pub(crate) async fn import_raw(&self, entries: &[(String, crate::database::RawValue)]) -> Result<()> {
        let db = Arc::clone(&self.db);
        let entries = entries.to_vec();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let wtx = db.begin_write()?;
            {
                let mut table = wtx.open_table(TABLE)?;
                for (key, value) in &entries {
                    match value {
                        crate::database::RawValue::Json { v } => {
                            table.insert(key.as_str(), serde_json::to_string(v)?.as_str())?;
                        }
                        // redb keeps no key indexes; an archive from Redis carries them, and
                        // here they mean nothing.
                        crate::database::RawValue::SortedSet { .. } => {}
                    }
                }
            }
            wtx.commit()?;
            Ok(())
        })
        .await?
    }

    pub(crate) async fn delete_keys(&self, keys: &[String]) -> Result<()> {
        let db = Arc::clone(&self.db);
        let keys = keys.to_vec();
        tokio::task::spawn_blocking(move || -> Result<()> {
            let wtx = db.begin_write()?;
            {
                let mut table = wtx.open_table(TABLE)?;
                for key in &keys {
                    table.remove(key.as_str())?;
                }
            }
            wtx.commit()?;
            Ok(())
        })
        .await?
    }

    pub(crate) async fn execute_batch(&self, ops: Vec<crate::database::BatchOp>) -> Result<()> {
        use crate::database::BatchOp;
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || -> Result<()> {
            let wtx = db.begin_write()?;
            {
                let mut table = wtx.open_table(TABLE)?;
                for op in ops {
                    match op {
                        BatchOp::Set { key, value } => {
                            let json = serde_json::to_string(&value)?;
                            table.insert(key.as_str(), json.as_str())?;
                        }
                        BatchOp::Delete { key } => {
                            table.remove(key.as_str())?;
                        }
                        BatchOp::SetPath { key, path, value } => {
                            let ptr = jsonpath_to_pointer(&path);
                            let raw = table.get(key.as_str())?.map(|g| g.value().to_owned());
                            let mut doc: serde_json::Value = match raw {
                                Some(s) => serde_json::from_str(&s)?,
                                None => {
                                    if ptr.is_empty() {
                                        serde_json::Value::Null
                                    } else {
                                        return Err(anyhow!("key '{}' does not exist; create the root value first", key));
                                    }
                                }
                            };
                            if ptr.is_empty() {
                                doc = value;
                            } else {
                                *doc.pointer_mut(&ptr)
                                    .ok_or_else(|| anyhow!("path not found in document"))? = value;
                            }
                            let json = serde_json::to_string(&doc)?;
                            table.insert(key.as_str(), json.as_str())?;
                        }
                        BatchOp::DeletePath { key, path } => {
                            let ptr = jsonpath_to_pointer(&path);
                            let raw = table.get(key.as_str())?.map(|g| g.value().to_owned());
                            let s = match raw {
                                None => continue,
                                Some(s) => s,
                            };
                            if ptr.is_empty() {
                                table.remove(key.as_str())?;
                                continue;
                            }
                            let mut doc: serde_json::Value = serde_json::from_str(&s)?;
                            let (parent_ptr, field) = ptr.rsplit_once('/').unwrap_or(("", &ptr[..]));
                            let parent = if parent_ptr.is_empty() {
                                &mut doc
                            } else {
                                doc.pointer_mut(parent_ptr)
                                    .ok_or_else(|| anyhow!("path not found in document"))?
                            };
                            match parent {
                                serde_json::Value::Object(map) => { map.remove(field); }
                                serde_json::Value::Array(arr) => {
                                    let idx: usize = field.parse()
                                        .map_err(|_| anyhow!("invalid array index '{}'", field))?;
                                    if idx < arr.len() { arr.remove(idx); }
                                }
                                _ => return Err(anyhow!("path not found in document")),
                            }
                            let json = serde_json::to_string(&doc)?;
                            table.insert(key.as_str(), json.as_str())?;
                        }
                    }
                }
            }
            wtx.commit()?;
            Ok(())
        })
        .await??;
        Ok(())
    }

    pub(crate) async fn commit_changes(&self, writes: Vec<crate::database::ChangeWrite>) -> Result<()> {
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || -> Result<()> {
            let wtx = db.begin_write()?;
            {
                let mut table = wtx.open_table(TABLE)?;
                for w in writes {
                    let ptr = jsonpath_to_pointer(w.path.as_deref().unwrap_or("$"));
                    let raw = table.get(w.key.as_str())?.map(|g| g.value().to_owned());
                    let doc_opt: Option<serde_json::Value> = match &raw {
                        Some(s) => Some(serde_json::from_str(s)?),
                        None => None,
                    };
                    // Pre-image at the path, captured inside this transaction.
                    let prev: Option<serde_json::Value> = match &doc_opt {
                        Some(doc) if ptr.is_empty() => Some(doc.clone()),
                        Some(doc) => doc.pointer(&ptr).cloned(),
                        None => None,
                    };

                    // Deleting something that is already absent writes nothing.
                    if w.value.is_none() && prev.is_none() {
                        continue;
                    }

                    // Write the log entry with prev_value injected.
                    let mut entry = w.log_entry;
                    if let (Some(prev), Some(obj)) = (prev, entry.as_object_mut()) {
                        obj.insert("prev_value".to_owned(), prev);
                    }
                    table.insert(w.log_key.as_str(), serde_json::to_string(&entry)?.as_str())?;
                    if let Some((time_key, summary)) = crate::time_index::entry_for(&w.log_key, &entry) {
                        table.insert(time_key.as_str(), serde_json::to_string(&summary)?.as_str())?;
                    }

                    // Apply the data mutation in the same transaction.
                    match w.value {
                        Some(value) => {
                            if ptr.is_empty() {
                                table.insert(w.key.as_str(), serde_json::to_string(&value)?.as_str())?;
                            } else {
                                let mut doc = doc_opt.ok_or_else(|| {
                                    anyhow!("key '{}' does not exist; create the root value first", w.key)
                                })?;
                                set_at_pointer(&mut doc, &ptr, value)?;
                                table.insert(w.key.as_str(), serde_json::to_string(&doc)?.as_str())?;
                            }
                        }
                        None => {
                            if ptr.is_empty() {
                                table.remove(w.key.as_str())?;
                            } else {
                                let mut doc = doc_opt.expect("prev was Some, so the document exists");
                                let (parent_ptr, field) = ptr.rsplit_once('/').unwrap_or(("", &ptr[..]));
                                let parent = if parent_ptr.is_empty() {
                                    &mut doc
                                } else {
                                    doc.pointer_mut(parent_ptr)
                                        .ok_or_else(|| anyhow!("path not found in document"))?
                                };
                                match parent {
                                    serde_json::Value::Object(map) => { map.remove(field); }
                                    serde_json::Value::Array(arr) => {
                                        let idx: usize = field.parse()
                                            .map_err(|_| anyhow!("invalid array index '{}'", field))?;
                                        if idx < arr.len() { arr.remove(idx); }
                                    }
                                    _ => return Err(anyhow!("path not found in document")),
                                }
                                table.insert(w.key.as_str(), serde_json::to_string(&doc)?.as_str())?;
                            }
                        }
                    }
                }
            }
            wtx.commit()?;
            Ok(())
        })
        .await??;
        Ok(())
    }

    pub(crate) async fn commit_rmw(&self, w: crate::database::RmwWrite) -> Result<Option<serde_json::Value>> {
        let db = Arc::clone(&self.db);
        tokio::task::spawn_blocking(move || -> Result<Option<serde_json::Value>> {
            let wtx = db.begin_write()?;
            let ret;
            {
                let mut table = wtx.open_table(TABLE)?;
                let ptr = jsonpath_to_pointer(&w.path);
                let raw = table.get(w.key.as_str())?.map(|g| g.value().to_owned());
                let doc_opt: Option<serde_json::Value> = match &raw {
                    Some(s) => Some(serde_json::from_str(s)?),
                    None => None,
                };
                // Pre-image at the path, read inside this write transaction.
                let current: Option<serde_json::Value> = match &doc_opt {
                    Some(doc) if ptr.is_empty() => Some(doc.clone()),
                    Some(doc) => doc.pointer(&ptr).cloned(),
                    None => None,
                };

                match crate::ops::compute_mutation(&w.mutation, current.as_ref())? {
                    None => ret = None, // no-op: nothing written
                    Some((new_value, return_value)) => {
                        // Log entry with prev_value injected.
                        let mut entry = w.log_entry;
                        if let (Some(prev), Some(obj)) = (current, entry.as_object_mut()) {
                            obj.insert("prev_value".to_owned(), prev);
                        }
                        table.insert(w.log_key.as_str(), serde_json::to_string(&entry)?.as_str())?;
                        if let Some((time_key, summary)) = crate::time_index::entry_for(&w.log_key, &entry) {
                            table.insert(time_key.as_str(), serde_json::to_string(&summary)?.as_str())?;
                        }

                        // Write the new value at the path (current was Some, so doc exists).
                        if ptr.is_empty() {
                            table.insert(w.key.as_str(), serde_json::to_string(&new_value)?.as_str())?;
                        } else {
                            let mut doc = doc_opt.expect("current was Some, so the document exists");
                            set_at_pointer(&mut doc, &ptr, new_value)?;
                            table.insert(w.key.as_str(), serde_json::to_string(&doc)?.as_str())?;
                        }
                        ret = return_value;
                    }
                }
            }
            wtx.commit()?;
            Ok(ret)
        })
        .await?
    }

    pub(crate) async fn type_of(&self, key: &str, path: &str) -> Result<Option<JsonType>> {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();
        tokio::task::spawn_blocking(move || -> Result<Option<JsonType>> {
            let s = match read_raw(&db, &key)? {
                None => return Ok(None),
                Some(s) => s,
            };
            let doc: serde_json::Value = serde_json::from_str(&s)?;
            Ok(get_node(&doc, &ptr).map(json_type_of))
        })
        .await?
    }

    // Reads the array at `ptr` inside the stored JSON, applies `f`, writes back, returns length.
    async fn mutate_arr<F>(&self, key: &str, path: &str, f: F) -> Result<Option<usize>>
    where
        F: FnOnce(&mut Vec<serde_json::Value>) -> Result<usize> + Send + 'static,
    {
        let ptr = jsonpath_to_pointer(path);
        let db = Arc::clone(&self.db);
        let key = key.to_owned();

        tokio::task::spawn_blocking(move || -> Result<Option<usize>> {
            let existing = read_raw(&db, &key)?;
            let s = match existing {
                None => return Ok(None),
                Some(s) => s,
            };
            let mut doc: serde_json::Value = serde_json::from_str(&s)?;
            let arr = match get_arr_mut(&mut doc, &ptr) {
                None => return Ok(None),
                Some(a) => a,
            };
            let len = f(arr)?;
            let updated = serde_json::to_string(&doc)?;
            write_raw(&db, &key, &updated)?;
            Ok(Some(len))
        })
        .await?
    }
}

fn read_raw(db: &RedbDatabase, key: &str) -> Result<Option<String>> {
    let rtx = db.begin_read()?;
    let table = match rtx.open_table(TABLE) {
        Ok(t) => t,
        Err(redb::TableError::TableDoesNotExist(_)) => return Ok(None),
        Err(e) => return Err(anyhow!(e)),
    };
    Ok(table.get(key)?.map(|g| g.value().to_owned()))
}

fn write_raw(db: &RedbDatabase, key: &str, json: &str) -> Result<()> {
    let wtx = db.begin_write()?;
    {
        let mut table = wtx.open_table(TABLE)?;
        table.insert(key, json)?;
    }
    wtx.commit()?;
    Ok(())
}

// Sets `value` at JSON pointer `ptr`, creating the final object field if it is
// missing (the parent must already exist). Mirrors RedisJSON's JSON.SET leaf
// semantics, so the two backends agree — and so reverting a `delete_path` can
// re-create the removed field.
fn set_at_pointer(doc: &mut serde_json::Value, ptr: &str, value: serde_json::Value) -> Result<()> {
    let (parent_ptr, field) = ptr.rsplit_once('/').unwrap_or(("", ptr));
    let parent = if parent_ptr.is_empty() {
        &mut *doc
    } else {
        doc.pointer_mut(parent_ptr)
            .ok_or_else(|| anyhow!("path not found in document"))?
    };
    match parent {
        serde_json::Value::Object(map) => {
            map.insert(field.to_owned(), value);
            Ok(())
        }
        serde_json::Value::Array(arr) => {
            let idx: usize = field.parse().map_err(|_| anyhow!("invalid array index '{}'", field))?;
            if idx < arr.len() {
                arr[idx] = value;
                Ok(())
            } else if idx == arr.len() {
                arr.push(value);
                Ok(())
            } else {
                Err(anyhow!("index out of bounds"))
            }
        }
        _ => Err(anyhow!("path not found in document")),
    }
}

fn get_arr_mut<'a>(doc: &'a mut serde_json::Value, ptr: &str) -> Option<&'a mut Vec<serde_json::Value>> {
    let target = if ptr.is_empty() { Some(doc) } else { doc.pointer_mut(ptr) };
    target?.as_array_mut()
}

fn get_node<'a>(doc: &'a serde_json::Value, ptr: &str) -> Option<&'a serde_json::Value> {
    if ptr.is_empty() { Some(doc) } else { doc.pointer(ptr) }
}

fn get_node_mut<'a>(doc: &'a mut serde_json::Value, ptr: &str) -> Option<&'a mut serde_json::Value> {
    if ptr.is_empty() { Some(doc) } else { doc.pointer_mut(ptr) }
}

fn json_type_of(v: &serde_json::Value) -> JsonType {
    match v {
        serde_json::Value::Null => JsonType::Null,
        serde_json::Value::Bool(_) => JsonType::Boolean,
        serde_json::Value::Number(n) if n.is_i64() || n.is_u64() => JsonType::Integer,
        serde_json::Value::Number(_) => JsonType::Number,
        serde_json::Value::String(_) => JsonType::String,
        serde_json::Value::Array(_) => JsonType::Array,
        serde_json::Value::Object(_) => JsonType::Object,
    }
}

// Converts JSONPath ($.a[0].b) to JSON Pointer (/a/0/b) for serde_json::Value::pointer.
fn jsonpath_to_pointer(path: &str) -> String {
    let s = path.strip_prefix('$').unwrap_or(path);
    let mut out = String::new();
    for ch in s.chars() {
        match ch {
            '.' => out.push('/'),
            '[' => out.push('/'),
            ']' => {}
            c => out.push(c),
        }
    }
    out
}
