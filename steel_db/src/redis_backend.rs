use anyhow::Result;
use std::time::Duration;

use redis::aio::{ConnectionManager, ConnectionManagerConfig};
use redis::io::tcp::{socket2::TcpKeepalive, TcpSettings};
use redis::{AsyncCommands, Client, IntoConnectionInfo, JsonAsyncCommands, Value};
use serde::{de::DeserializeOwned, Serialize};

use crate::database::JsonType;

/// A connection to Redis that **reconnects by itself** — every connection steel holds to
/// Redis is one of these.
///
/// A plain multiplexed connection is opened once and never again: when the network under it
/// was cut (2026-12-04, one production copy, mid-race), every request on it answered
/// "broken pipe" until the process was restarted, while Redis itself was fine. This one
/// reopens on the first request after a drop. Keepalive and `TCP_USER_TIMEOUT` make a
/// connection the network silently stopped carrying fail within about a minute, rather
/// than hang until something is written; the response timeout bounds a single request.
pub async fn reconnecting(url: &str) -> Result<ConnectionManager> {
    let tcp = TcpSettings::default().set_keepalive(
        TcpKeepalive::new()
            .with_time(Duration::from_secs(30))
            .with_interval(Duration::from_secs(10)),
    );
    #[cfg(target_os = "linux")]
    let tcp = tcp.set_user_timeout(Duration::from_secs(60));
    let info = url.into_connection_info()?.set_tcp_settings(tcp);
    let config = ConnectionManagerConfig::new()
        .set_connection_timeout(Some(Duration::from_secs(10)))
        .set_response_timeout(Some(Duration::from_secs(30)))
        .set_number_of_retries(6)
        .set_max_delay(Duration::from_secs(5));
    Ok(ConnectionManager::new_with_config(Client::open(info)?, config).await?)
}

#[derive(Clone)]
pub(crate) struct Database {
    conn: ConnectionManager,
    /// Indexes this handle has seen complete. Per handle — so per database — rather than per
    /// process: an index name says nothing about which database it is in.
    complete: std::sync::Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

impl Database {
    pub(crate) async fn connect(url: &str) -> Result<Self> {
        let mut conn = reconnecting(url).await?;
        warn_if_not_persistent(&mut conn).await;
        Ok(Self { conn, complete: Default::default() })
    }

    pub(crate) async fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        self.get_path(key, "$").await
    }

    pub(crate) async fn set<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.set_path(key, "$", value).await
    }

    pub(crate) async fn get_path<T: DeserializeOwned>(&self, key: &str, path: &str) -> Result<Option<T>> {
        let mut conn = self.conn.clone();
        let raw: Option<String> = conn.json_get(key, path).await?;
        parse_jsonpath_result(raw)
    }

    pub(crate) async fn set_path<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<()> {
        let val = serde_json::to_value(value)?;
        let mut conn = self.conn.clone();
        let mut pipe = redis::pipe();
        pipe.atomic();
        pipe.cmd("JSON.SET").arg(key).arg(path).arg(serde_json::to_string(&val)?).ignore();
        index_add(&mut pipe, key);
        pipe.exec_async(&mut conn).await?;
        Ok(())
    }

    pub(crate) async fn delete(&self, key: &str) -> Result<()> {
        let mut conn = self.conn.clone();
        let mut pipe = redis::pipe();
        pipe.atomic();
        pipe.cmd("DEL").arg(key).ignore();
        index_remove(&mut pipe, key);
        pipe.exec_async(&mut conn).await?;
        Ok(())
    }

    pub(crate) async fn delete_path(&self, key: &str, path: &str) -> Result<()> {
        let mut conn = self.conn.clone();
        let mut pipe = redis::pipe();
        pipe.atomic();
        pipe.cmd("JSON.DEL").arg(key).arg(path).ignore();
        // Deleting the root deletes the key itself, so the index has to hear about it. Any
        // other path leaves the document in place.
        if path == "$" {
            index_remove(&mut pipe, key);
        }
        pipe.exec_async(&mut conn).await?;
        Ok(())
    }

    pub(crate) async fn arr_append<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<Option<usize>> {
        let val = serde_json::to_value(value)?;
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = conn.json_arr_append(key, path, &val).await;
        Ok(or_none(r)?.and_then(|v| first_int(v).map(|n| n as usize)))
    }

    pub(crate) async fn arr_insert<T: Serialize>(&self, key: &str, path: &str, index: i64, value: &T) -> Result<Option<usize>> {
        let val = serde_json::to_value(value)?;
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = conn.json_arr_insert(key, path, index, &val).await;
        Ok(or_none(r)?.and_then(|v| first_int(v).map(|n| n as usize)))
    }

    pub(crate) async fn arr_pop<T: DeserializeOwned>(&self, key: &str, path: &str, index: i64) -> Result<Option<T>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = conn.json_arr_pop(key, path, index).await;
        let s = match or_none(r)?.and_then(first_bulk_string) {
            None => return Ok(None),
            Some(s) => s,
        };
        Ok(Some(serde_json::from_str(&s)?))
    }

    pub(crate) async fn arr_trim(&self, key: &str, path: &str, start: i64, stop: i64) -> Result<Option<usize>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = conn.json_arr_trim(key, path, start, stop).await;
        Ok(or_none(r)?.and_then(|v| first_int(v).map(|n| n as usize)))
    }

    pub(crate) async fn arr_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = conn.json_arr_len(key, path).await;
        Ok(or_none(r)?.and_then(|v| first_int(v).map(|n| n as usize)))
    }

    pub(crate) async fn arr_index<T: Serialize>(&self, key: &str, path: &str, value: &T) -> Result<Option<i64>> {
        let val = serde_json::to_value(value)?;
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = conn.json_arr_index(key, path, &val).await;
        Ok(or_none(r)?.and_then(first_int))
    }

    pub(crate) async fn num_incr(&self, key: &str, path: &str, delta: f64) -> Result<Option<f64>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = redis::cmd("JSON.NUMINCRBY")
            .arg(key).arg(path).arg(delta)
            .query_async(&mut conn).await;
        let s = match or_none(r)?.and_then(first_bulk_string) {
            None => return Ok(None),
            Some(s) => s,
        };
        // RESP2 returns a JSON array string like "[15]" or "[11.5]"
        let arr: Vec<serde_json::Value> = serde_json::from_str(&s)?;
        Ok(arr.into_iter().next().and_then(|v| v.as_f64()))
    }

    pub(crate) async fn toggle(&self, key: &str, path: &str) -> Result<Option<bool>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = redis::cmd("JSON.TOGGLE")
            .arg(key).arg(path)
            .query_async(&mut conn).await;
        Ok(or_none(r)?.and_then(first_int).map(|n| n != 0))
    }

    pub(crate) async fn clear(&self, key: &str, path: &str) -> Result<usize> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = redis::cmd("JSON.CLEAR")
            .arg(key).arg(path)
            .query_async(&mut conn).await;
        match r {
            Ok(v) => Ok(first_int(v).map(|n| n as usize).unwrap_or(0)),
            Err(e) if is_missing_err(&e) => Ok(0),
            Err(e) => Err(e.into()),
        }
    }

    pub(crate) async fn str_append(&self, key: &str, path: &str, suffix: &str) -> Result<Option<usize>> {
        let json_str = serde_json::to_string(suffix)?;
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = redis::cmd("JSON.STRAPPEND")
            .arg(key).arg(path).arg(&json_str)
            .query_async(&mut conn).await;
        Ok(or_none(r)?.and_then(first_int).map(|n| n as usize))
    }

    pub(crate) async fn str_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = redis::cmd("JSON.STRLEN")
            .arg(key).arg(path)
            .query_async(&mut conn).await;
        Ok(or_none(r)?.and_then(first_int).map(|n| n as usize))
    }

    pub(crate) async fn obj_keys(&self, key: &str, path: &str) -> Result<Option<Vec<String>>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = redis::cmd("JSON.OBJKEYS")
            .arg(key).arg(path)
            .query_async(&mut conn).await;
        Ok(or_none(r)?.and_then(first_string_vec))
    }

    pub(crate) async fn obj_len(&self, key: &str, path: &str) -> Result<Option<usize>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = redis::cmd("JSON.OBJLEN")
            .arg(key).arg(path)
            .query_async(&mut conn).await;
        Ok(or_none(r)?.and_then(first_int).map(|n| n as usize))
    }

    pub(crate) async fn mget<T: DeserializeOwned>(&self, keys: &[&str], path: &str) -> Result<Vec<Option<T>>> {
        if keys.is_empty() {
            return Ok(vec![]);
        }
        let mut conn = self.conn.clone();
        let mut cmd = redis::cmd("JSON.MGET");
        for k in keys {
            cmd.arg(*k);
        }
        cmd.arg(path);
        let r: Value = cmd.query_async(&mut conn).await?;
        let arr = match r {
            Value::Array(a) => a,
            Value::Nil => return Ok((0..keys.len()).map(|_| None).collect()),
            _ => return Ok(vec![]),
        };
        let mut results = Vec::with_capacity(arr.len());
        for item in arr {
            match item {
                Value::Nil => results.push(None),
                Value::BulkString(s) => {
                    let raw = String::from_utf8(s).map_err(|e| anyhow::anyhow!(e))?;
                    results.push(parse_jsonpath_result(Some(raw))?);
                }
                _ => results.push(None),
            }
        }
        Ok(results)
    }

    /// A prefix listing, read from the namespace's ordered index.
    ///
    /// `ZRANGEBYLEX` over `{ns}:__keys` costs `O(log N + M)` inside the namespace, against
    /// the `O(whole keyspace)` of the `SCAN MATCH` it replaces — 117 ms on a real 10,814-key
    /// deployment, whether it matched seven thousand keys or seven hundred.
    ///
    /// **The fallback is the point.** A namespace with no index has never been written by a
    /// build that maintains one, so it scans exactly as before and stores what it found. An
    /// existing deployment therefore migrates one namespace at a time, on first use, with no
    /// step for anybody to run and no window where a listing is wrong.
    pub(crate) async fn range<T: DeserializeOwned + Send + 'static>(
        &self,
        range: crate::database::Range<'_>,
    ) -> Result<Vec<(String, T)>> {
        // One round trip where the index is complete: the names and the documents from one
        // script, rather than the index first and the documents after.
        if let Some(index) = crate::redis_index::index_of(range.prefix)
            && self.index_is_complete(&index).await?
        {
            return self.range_in_one_trip(&index, range).await;
        }
        // Narrowed *before* the fetch, which is the saving: a namespace holds its documents
        // and its change log under one prefix, and listing five hundred competitors used to
        // fetch and parse a thousand keys.
        let keys = self.keys_in(range).await?;
        if keys.is_empty() {
            return Ok(vec![]);
        }

        let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        // Lenient on purpose, and the local backend does the same: a listing crosses a whole
        // namespace, and even with the change log excluded a namespace can hold more than
        // one kind of document. Reading `plugins:` as an `InstalledPlugin` therefore meets
        // something else on the way past, and a listing that failed on it would take the
        // whole thing down.
        //
        // Skipping is safe because the caller asked for one type: a value that is not that
        // type is not one of the things being listed. `get` and `mget` still report a parse
        // failure, because there the caller named a single key and a surprise is an error
        // rather than a neighbour.
        let values: Vec<Option<T>> = self.mget_lenient(&key_refs, range.path).await?;

        Ok(keys.into_iter().zip(values)
            .filter_map(|(k, v)| v.map(|val| (k, val)))
            .collect())
    }

    /// [`range`](Self::range) as one script: `ZRANGEBYLEX` over the namespace's index, the
    /// `without` prefix and the index itself left out, then `JSON.MGET` of what is left — a
    /// listing was two round trips, and every screen and format call makes several. The keys
    /// it reads are not passed as `KEYS`, which is allowed because they share the index's
    /// hash tag and so its slot; the documents are fetched in chunks, as Lua's `unpack` has
    /// a limit on how many it spreads.
    async fn range_in_one_trip<T: DeserializeOwned + Send + 'static>(
        &self,
        index: &str,
        range: crate::database::Range<'_>,
    ) -> Result<Vec<(String, T)>> {
        let script = redis::Script::new(
            r#"
            local keys = redis.call('ZRANGEBYLEX', KEYS[1], ARGV[1], ARGV[2])
            local without = ARGV[4]
            local picked = {}
            for _, k in ipairs(keys) do
              if k ~= KEYS[1] and (without == '' or string.sub(k, 1, #without) ~= without) then
                picked[#picked + 1] = k
              end
            end
            local values = {}
            local chunk = 500
            for i = 1, #picked, chunk do
              local part = {}
              for j = i, math.min(i + chunk - 1, #picked) do part[#part + 1] = picked[j] end
              part[#part + 1] = ARGV[3]
              local got = redis.call('JSON.MGET', unpack(part))
              for _, v in ipairs(got) do values[#values + 1] = v end
            end
            return { picked, values }
            "#,
        );
        let (min, max) = crate::redis_index::lex_range(range.prefix);
        let mut conn = self.conn.clone();
        let (keys, values): (Vec<String>, Vec<Value>) = script
            .key(index)
            .arg(min)
            .arg(max)
            .arg(range.path)
            .arg(range.without.unwrap_or(""))
            .invoke_async(&mut conn)
            .await?;
        Ok(keys
            .into_iter()
            .zip(values)
            .filter_map(|(key, value)| match value {
                Value::BulkString(raw) => String::from_utf8(raw)
                    .ok()
                    .and_then(|raw| parse_jsonpath_result::<T>(Some(raw)).ok())
                    .flatten()
                    .map(|v| (key, v)),
                _ => None,
            })
            .collect())
    }

    /// How many keys the range holds, counted inside Redis.
    ///
    /// `ZLEXCOUNT` is `O(log N)` and reads no document, so this is the whole point of the
    /// index doing more than list: the answer costs the same whether the namespace holds
    /// four documents or four thousand.
    ///
    /// `without` is subtracted rather than filtered, which is exact because it is always a
    /// prefix *inside* `prefix` — the change log inside its namespace. If a caller ever
    /// passes one that is not, the assumption stops holding, so the count falls back to
    /// listing the keys and filtering them; still no documents read.
    pub(crate) async fn count(&self, range: crate::database::Range<'_>) -> Result<usize> {
        let subtractable = range.without.is_none_or(|w| w.starts_with(range.prefix));
        if let (Some(index), true) = (crate::redis_index::index_of(range.prefix), subtractable)
            && self.index_is_complete(&index).await?
        {
            let mut conn = self.conn.clone();
            let mut total = self.lex_count(&mut conn, &index, range.prefix).await?;
            if let Some(without) = range.without {
                total -= self.lex_count(&mut conn, &index, without).await?.min(total);
            }
            return Ok(total);
        }
        // No usable index, or a `without` that is not a sub-prefix. Count the keys — which
        // still beats reading the documents behind them.
        Ok(self.keys_in(range).await?.len())
    }

    /// The keys under `prefix` from `from` on, and how many keys `counted` has, **as of one
    /// instant**: one `MULTI`, where the namespace's index is complete. Both prefixes are of
    /// one namespace. Without an index the two are read one after the other.
    pub(crate) async fn keys_from_with_count(&self, prefix: &str, from: &str, counted: &str) -> Result<(Vec<String>, usize)> {
        if let Some(index) = crate::redis_index::index_of(prefix)
            && crate::redis_index::index_of(counted).as_deref() == Some(index.as_str())
            && self.index_is_complete(&index).await?
        {
            let (_, max) = crate::redis_index::lex_range(prefix);
            let (count_min, count_max) = crate::redis_index::lex_range(counted);
            let mut conn = self.conn.clone();
            let mut pipe = redis::pipe();
            pipe.atomic();
            pipe.cmd("ZRANGEBYLEX").arg(&index).arg(format!("[{from}")).arg(max);
            pipe.cmd("ZLEXCOUNT").arg(&index).arg(count_min).arg(count_max);
            let (keys, count): (Vec<String>, usize) = pipe.query_async(&mut conn).await?;
            return Ok((keys.into_iter().filter(|k| !crate::redis_index::is_index(k)).collect(), count));
        }
        let keys = self.keys_in(crate::database::Range::new(prefix)).await?.into_iter().filter(|k| k.as_str() >= from).collect();
        Ok((keys, self.count(crate::database::Range::new(counted)).await?))
    }

    /// [`count`](Self::count) for several ranges, the index counts of all of them in one
    /// pipeline. A range with no complete index, or a `without` that is not a sub-prefix,
    /// is counted on its own as before.
    pub(crate) async fn count_many(&self, ranges: &[crate::database::Range<'_>]) -> Result<Vec<usize>> {
        let mut out = vec![0usize; ranges.len()];
        // (position in `out`, has a `without` to subtract)
        let mut piped: Vec<(usize, bool)> = Vec::new();
        let mut pipe = redis::pipe();
        for (i, range) in ranges.iter().enumerate() {
            let subtractable = range.without.is_none_or(|w| w.starts_with(range.prefix));
            match crate::redis_index::index_of(range.prefix) {
                Some(index) if subtractable && self.index_is_complete(&index).await? => {
                    let (min, max) = crate::redis_index::lex_range(range.prefix);
                    pipe.cmd("ZLEXCOUNT").arg(&index).arg(min).arg(max);
                    if let Some(without) = range.without {
                        let (min, max) = crate::redis_index::lex_range(without);
                        pipe.cmd("ZLEXCOUNT").arg(&index).arg(min).arg(max);
                    }
                    piped.push((i, range.without.is_some()));
                }
                _ => out[i] = self.count(*range).await?,
            }
        }
        if !piped.is_empty() {
            let mut conn = self.conn.clone();
            let counts: Vec<usize> = pipe.query_async(&mut conn).await?;
            let mut at = counts.into_iter();
            for (i, subtract) in piped {
                let total = at.next().unwrap_or(0);
                let without = if subtract { at.next().unwrap_or(0) } else { 0 };
                out[i] = total - without.min(total);
            }
        }
        Ok(out)
    }

    /// `ZLEXCOUNT` over one prefix inside an index.
    async fn lex_count(
        &self,
        conn: &mut ConnectionManager,
        index: &str,
        prefix: &str,
    ) -> Result<usize> {
        let (min, max) = crate::redis_index::lex_range(prefix);
        Ok(redis::cmd("ZLEXCOUNT").arg(index).arg(min).arg(max).query_async(conn).await?)
    }

    /// The keys the range admits, from the index where there is one and a scan where there
    /// is not — building the index in the latter case, as a listing would.
    pub(crate) async fn keys_in(&self, range: crate::database::Range<'_>) -> Result<Vec<String>> {
        let keys = match crate::redis_index::index_of(range.prefix) {
            Some(index) => match self.indexed_keys(&index, range.prefix).await? {
                Some(keys) => keys,
                None => {
                    let keys = self.scan_keys(range.prefix).await?;
                    self.build_index(&index).await?;
                    keys
                }
            },
            None => self.scan_keys(range.prefix).await?,
        };
        Ok(keys
            .into_iter()
            .filter(|k| range.admits(k) && !crate::redis_index::is_index(k))
            .collect())
    }

    /// Up to `limit` keys under `prefix`, greatest first, each strictly before `before` when
    /// given — with their values. `ZREVRANGEBYLEX` over the namespace's index, built first if
    /// it is not complete yet; a scan, sorted, for a key with no namespace.
    pub(crate) async fn newest(
        &self,
        prefix: &str,
        before: Option<&str>,
        limit: usize,
    ) -> Result<Vec<(String, serde_json::Value)>> {
        let keys: Vec<String> = match crate::redis_index::index_of(prefix) {
            Some(index) => {
                if !self.index_is_complete(&index).await? {
                    self.keys_in(crate::database::Range::new(prefix)).await?;
                }
                let max = before.map_or_else(|| format!("[{prefix}\u{ff}"), |b| format!("({b}"));
                let mut conn = self.conn.clone();
                redis::cmd("ZREVRANGEBYLEX")
                    .arg(&index)
                    .arg(max)
                    .arg(format!("[{prefix}"))
                    .arg("LIMIT")
                    .arg(0)
                    .arg(limit)
                    .query_async(&mut conn)
                    .await?
            }
            None => {
                let mut all = self.scan_keys(prefix).await?;
                all.retain(|k| before.is_none_or(|b| k.as_str() < b));
                all.sort();
                all.into_iter().rev().take(limit).collect()
            }
        };
        let keys: Vec<String> = keys.into_iter().filter(|k| !crate::redis_index::is_index(k)).collect();
        let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
        let values: Vec<Option<serde_json::Value>> = self.mget(&refs, "$").await?;
        Ok(keys.into_iter().zip(values).filter_map(|(k, v)| v.map(|v| (k, v))).collect())
    }

    /// Whether a scan has ever declared this index usable. See
    /// [`SENTINEL`](crate::redis_index::SENTINEL).
    async fn index_is_complete(&self, index: &str) -> Result<bool> {
        // Once complete, complete for good — every write keeps it so — so it is asked once
        // per handle rather than on every read.
        let known = &self.complete;
        if known.lock().is_ok_and(|k| k.contains(index)) {
            return Ok(true);
        }
        let mut conn = self.conn.clone();
        let score: Option<f64> = conn.zscore(index, crate::redis_index::SENTINEL).await?;
        if score.is_some()
            && let Ok(mut k) = known.lock()
        {
            k.insert(index.to_owned());
        }
        Ok(score.is_some())
    }

    /// The keys under `prefix` according to the index, or `None` when there is no *complete*
    /// index.
    ///
    /// Completeness is the sentinel, not the key: writes add their own key to an index as
    /// they go, so the key existing proves only that somebody wrote here — not that anything
    /// which was here beforehand was ever recorded. See
    /// [`SENTINEL`](crate::redis_index::SENTINEL).
    async fn indexed_keys(&self, index: &str, prefix: &str) -> Result<Option<Vec<String>>> {
        if !self.index_is_complete(index).await? {
            return Ok(None);
        }
        let mut conn = self.conn.clone();
        let (min, max) = crate::redis_index::lex_range(prefix);
        let keys: Vec<String> = conn.zrangebylex(index, min, max).await?;
        Ok(Some(keys))
    }

    /// Every key under `prefix`, the old way: a cursor over the whole keyspace.
    ///
    /// Kept for the two cases that need it — a namespace not indexed yet, and a prefix with
    /// no namespace to index under — and for the tests, which compare the index against it.
    ///
    /// `COUNT` is set because the default is ten *buckets* per call, and a `MATCH` that
    /// selects nothing still pays a round trip for each of them: scanning one empty namespace
    /// of this deployment's keyspace took 10,560 calls and 370 ms, of which 20 ms was Redis
    /// and the rest was the network. A thousand at a time makes that eleven calls. Redis is
    /// single-threaded, so `COUNT` also decides how long one call can block everything else —
    /// a thousand buckets is small enough not to matter and large enough to stop the round
    /// trips dominating.
    pub(crate) async fn scan_keys(&self, prefix: &str) -> Result<Vec<String>> {
        let mut conn = self.conn.clone();
        let pattern = format!("{prefix}*");
        let opts = redis::ScanOptions::default().with_pattern(&pattern).with_count(1000);
        let mut iter = conn.scan_options::<String>(opts).await?;
        let mut keys = Vec::new();
        while let Some(key) = iter.next_item().await {
            keys.push(key?);
        }
        keys.sort();
        Ok(keys)
    }

    /// Stores what a scan found, so the next listing of this namespace does not have to.
    ///
    /// Indexes the *namespace*, not the prefix that was asked for: a listing of
    /// `{ns}:_change:` would otherwise leave an index holding only log entries, and the next
    /// listing of the documents would read it and find nothing. So it scans the namespace
    /// and stores all of it.
    /// An empty namespace gets an index too — see [`crate::redis_index::SENTINEL`]. Returning
    /// early here because the scan found nothing is what made an empty namespace scan the
    /// whole keyspace on every listing for ever, since the next call could not tell "indexed,
    /// and empty" from "never indexed".
    async fn build_index(&self, index: &str) -> Result<()> {
        let Some(namespace) = index.strip_suffix(":__keys") else { return Ok(()) };
        let all = self.scan_keys(&format!("{namespace}:")).await?;
        let all: Vec<&String> =
            all.iter().filter(|k| !crate::redis_index::is_index(k)).collect();
        let mut conn = self.conn.clone();
        let mut pipe = redis::pipe();
        pipe.atomic();
        let mut cmd = redis::cmd("ZADD");
        cmd.arg(index).arg(0).arg(crate::redis_index::SENTINEL);
        for key in &all {
            cmd.arg(0).arg(key.as_str());
        }
        pipe.add_command(cmd).ignore();
        pipe.exec_async(&mut conn).await?;
        tracing::debug!(index, keys = all.len(), "built a key index from a scan");
        Ok(())
    }

    /// As [`mget`](Self::mget), but a value that is not a `T` is `None` rather than an
    /// error. See the note in [`get_by_prefix`](Self::get_by_prefix).
    async fn mget_lenient<T: DeserializeOwned>(
        &self,
        keys: &[&str],
        path: &str,
    ) -> Result<Vec<Option<T>>> {
        if keys.is_empty() {
            return Ok(vec![]);
        }
        let mut conn = self.conn.clone();
        let mut cmd = redis::cmd("JSON.MGET");
        for k in keys {
            cmd.arg(*k);
        }
        cmd.arg(path);
        let r: Value = cmd.query_async(&mut conn).await?;
        let arr = match r {
            Value::Array(a) => a,
            Value::Nil => return Ok((0..keys.len()).map(|_| None).collect()),
            _ => return Ok(vec![]),
        };
        Ok(arr
            .into_iter()
            .map(|item| match item {
                Value::BulkString(s) => String::from_utf8(s)
                    .ok()
                    .and_then(|raw| parse_jsonpath_result::<T>(Some(raw)).ok())
                    .flatten(),
                _ => None,
            })
            .collect())
    }

    pub(crate) async fn export_prefix(&self, prefix: &str) -> Result<Vec<(String, crate::database::RawValue)>> {
        use crate::database::RawValue;
        let keys = self.scan_keys(prefix).await?;
        let mut out = Vec::with_capacity(keys.len());
        let mut conn = self.conn.clone();
        for chunk in keys.chunks(500) {
            let mut types = redis::pipe();
            for key in chunk {
                types.cmd("TYPE").arg(key);
            }
            let kinds: Vec<String> = types.query_async(&mut conn).await?;
            let mut reads = redis::pipe();
            for (key, kind) in chunk.iter().zip(&kinds) {
                if kind == "zset" {
                    reads.cmd("ZRANGE").arg(key).arg(0).arg(-1).arg("WITHSCORES");
                } else {
                    reads.cmd("JSON.GET").arg(key).arg("$");
                }
            }
            let values: Vec<Value> = reads.query_async(&mut conn).await?;
            for ((key, kind), value) in chunk.iter().zip(&kinds).zip(values) {
                if kind == "zset" {
                    let flat: Vec<String> = redis::from_redis_value(value)?;
                    let members = flat
                        .chunks(2)
                        .map(|pair| (pair[0].clone(), pair.get(1).and_then(|s| s.parse().ok()).unwrap_or(0.0)))
                        .collect();
                    out.push((key.clone(), RawValue::SortedSet { m: members }));
                } else if kind == "ReJSON-RL" {
                    let raw: Option<String> = redis::from_redis_value(value)?;
                    if let Some(v) = parse_jsonpath_result::<serde_json::Value>(raw)? {
                        out.push((key.clone(), RawValue::Json { v }));
                    }
                } else if kind != "none" {
                    anyhow::bail!("{key} is a {kind}, which an archive does not carry");
                }
            }
        }
        Ok(out)
    }

    /// Pipelined, **not** a transaction: a race's keys span many hash slots (a namespace each), and
    /// a clustered Redis — Azure Managed Redis — refuses a `MULTI` across slots (`CROSSSLOT`). The
    /// caller holds the race's lock and repeats the whole restore if one fails.
    pub(crate) async fn import_raw(&self, entries: &[(String, crate::database::RawValue)]) -> Result<()> {
        use crate::database::RawValue;
        let mut conn = self.conn.clone();
        for chunk in entries.chunks(500) {
            let mut pipe = redis::pipe();
            for (key, value) in chunk {
                match value {
                    RawValue::Json { v } => {
                        pipe.cmd("JSON.SET").arg(key).arg("$").arg(serde_json::to_string(v)?).ignore();
                    }
                    RawValue::SortedSet { m } => {
                        pipe.cmd("DEL").arg(key).ignore();
                        if !m.is_empty() {
                            let mut cmd = redis::cmd("ZADD");
                            cmd.arg(key);
                            for (member, score) in m {
                                cmd.arg(*score).arg(member);
                            }
                            pipe.add_command(cmd).ignore();
                        }
                    }
                }
            }
            pipe.exec_async(&mut conn).await?;
        }
        Ok(())
    }

    /// One `UNLINK` per key, pipelined: a command naming keys in several hash slots is refused by a
    /// cluster that does not proxy it, and these keys span a race's namespaces.
    pub(crate) async fn delete_keys(&self, keys: &[String]) -> Result<()> {
        let mut conn = self.conn.clone();
        for chunk in keys.chunks(500) {
            let mut pipe = redis::pipe();
            for key in chunk {
                pipe.cmd("UNLINK").arg(key).ignore();
            }
            pipe.exec_async(&mut conn).await?;
        }
        Ok(())
    }

    pub(crate) async fn execute_batch(&self, ops: Vec<crate::database::BatchOp>) -> Result<()> {
        use crate::database::BatchOp;
        let mut conn = self.conn.clone();
        let mut pipe = redis::pipe();
        pipe.atomic();
        for op in ops {
            match op {
                BatchOp::Set { key, value } => {
                    let json = serde_json::to_string(&value)?;
                    pipe.cmd("JSON.SET").arg(&key).arg("$").arg(json).ignore();
                    index_add(&mut pipe, &key);
                }
                BatchOp::Delete { key } => {
                    pipe.cmd("DEL").arg(&key).ignore();
                    index_remove(&mut pipe, &key);
                }
                BatchOp::SetPath { key, path, value } => {
                    let json = serde_json::to_string(&value)?;
                    pipe.cmd("JSON.SET").arg(&key).arg(&path).arg(json).ignore();
                    index_add(&mut pipe, &key);
                }
                BatchOp::DeletePath { key, path } => {
                    pipe.cmd("JSON.DEL").arg(&key).arg(&path).ignore();
                    if path == "$" {
                        index_remove(&mut pipe, &key);
                    }
                }
            }
        }
        pipe.exec_async(&mut conn).await?;
        Ok(())
    }

    pub(crate) async fn mset(&self, triples: &[(&str, &str, serde_json::Value)]) -> Result<()> {
        for (key, path, value) in triples {
            self.set_path(key, path, value).await?;
        }
        Ok(())
    }

    pub(crate) async fn commit_changes(&self, writes: Vec<crate::database::ChangeWrite>) -> Result<()> {
        // Read each pre-image first (best-effort under concurrency), then commit all
        // data + log writes in one MULTI/EXEC.
        let mut planned = Vec::with_capacity(writes.len());
        for w in writes {
            let path = w.path.unwrap_or_else(|| "$".to_owned());
            let prev: Option<serde_json::Value> = self.get_path(&w.key, &path).await?;
            if w.value.is_none() && prev.is_none() {
                continue; // no-op delete
            }
            let mut entry = w.log_entry;
            if let (Some(prev), Some(obj)) = (prev, entry.as_object_mut()) {
                obj.insert("prev_value".to_owned(), prev);
            }
            planned.push((w.key, path, w.value, w.log_key, entry));
        }
        if planned.is_empty() {
            return Ok(());
        }

        let mut conn = self.conn.clone();
        let mut pipe = redis::pipe();
        pipe.atomic();
        for (key, path, value, log_key, entry) in planned {
            pipe.cmd("JSON.SET").arg(&log_key).arg("$").arg(serde_json::to_string(&entry)?).ignore();
            index_add(&mut pipe, &log_key);
            if let Some((time_key, summary)) = crate::time_index::entry_for(&log_key, &entry) {
                pipe.cmd("JSON.SET").arg(&time_key).arg("$").arg(serde_json::to_string(&summary)?).ignore();
                index_add(&mut pipe, &time_key);
            }
            match value {
                Some(v) => {
                    pipe.cmd("JSON.SET").arg(&key).arg(&path).arg(serde_json::to_string(&v)?).ignore();
                    index_add(&mut pipe, &key);
                }
                None if path == "$" => {
                    pipe.cmd("DEL").arg(&key).ignore();
                    index_remove(&mut pipe, &key);
                }
                None => {
                    pipe.cmd("JSON.DEL").arg(&key).arg(&path).ignore();
                    if path == "$" {
                        index_remove(&mut pipe, &key);
                    }
                }
            }
        }
        pipe.exec_async(&mut conn).await?;
        Ok(())
    }

    pub(crate) async fn commit_rmw(&self, w: crate::database::RmwWrite) -> Result<Option<serde_json::Value>> {
        // Optimistic concurrency: read + compute in Rust (so semantics match the local
        // backend exactly), then a server-side compare-and-set applies the data + log
        // atomically only if the value is unchanged. Retry on a lost race.
        //
        // `expected` is the *raw* JSON.GET string we read; the script re-reads with the
        // same command and compares bytes, so there is no client/server serialization
        // mismatch and no `cjson` round-trip.
        // The index is updated inside the script, so it lands with the write it describes
        // or not at all. `KEYS[3]` is empty for an untagged key, which is the unindexed case.
        let script = redis::Script::new(
            r#"
            local cur = redis.call('JSON.GET', KEYS[1], ARGV[1])
            if cur ~= ARGV[2] then return 0 end
            redis.call('JSON.SET', KEYS[2], '$', ARGV[4])
            redis.call('JSON.SET', KEYS[1], ARGV[1], ARGV[3])
            if KEYS[3] ~= '' then
              redis.call('ZADD', KEYS[3], 0, KEYS[1], 0, KEYS[2])
            end
            if KEYS[4] ~= '' then
              redis.call('JSON.SET', KEYS[4], '$', ARGV[5])
              if KEYS[3] ~= '' then redis.call('ZADD', KEYS[3], 0, KEYS[4]) end
            end
            return 1
            "#,
        );
        let mut conn = self.conn.clone();
        const MAX_ATTEMPTS: u32 = 100;

        for attempt in 0..MAX_ATTEMPTS {
            let cur_str: Option<String> = redis::cmd("JSON.GET")
                .arg(&w.key).arg(&w.path)
                .query_async(&mut conn).await?;
            let current: Option<serde_json::Value> = parse_jsonpath_result(cur_str.clone())?;

            let (new_value, return_value) = match crate::ops::compute_mutation(&w.mutation, current.as_ref())? {
                None => return Ok(None), // no-op: missing/wrong-typed target
                Some(pair) => pair,
            };

            let mut entry = w.log_entry.clone();
            if let (Some(prev), Some(obj)) = (current, entry.as_object_mut()) {
                obj.insert("prev_value".to_owned(), prev);
            }

            let (time_key, summary) = crate::time_index::entry_for(&w.log_key, &entry).unwrap_or_default();
            let applied: i64 = script
                .key(&w.key)
                .key(&w.log_key)
                .key(crate::redis_index::index_of(&w.key).unwrap_or_default())
                .key(&time_key)
                .arg(&w.path)
                .arg(cur_str.expect("current was Some, so JSON.GET returned a value"))
                .arg(serde_json::to_string(&new_value)?)
                .arg(serde_json::to_string(&entry)?)
                .arg(serde_json::to_string(&summary)?)
                .invoke_async(&mut conn)
                .await?;

            if applied == 1 {
                return Ok(return_value);
            }
            // A concurrent writer changed the value between our read and the CAS.
            // Back off with jitter so a burst of contenders spreads out and drains.
            backoff(attempt).await;
        }
        Err(anyhow::anyhow!("commit_rmw: too much contention on key '{}'", w.key))
    }

    pub(crate) async fn type_of(&self, key: &str, path: &str) -> Result<Option<JsonType>> {
        let mut conn = self.conn.clone();
        let r: redis::RedisResult<Value> = redis::cmd("JSON.TYPE")
            .arg(key).arg(path)
            .query_async(&mut conn).await;
        match r? {
            Value::Nil => Ok(None),
            v => match first_bulk_string(v) {
                None => Ok(None),
                Some(s) => parse_type_string(&s),
            },
        }
    }
}

// Exponential backoff (capped) with jitter, for retrying a lost compare-and-set.
async fn backoff(attempt: u32) {
    let capped = attempt.min(6); // cap the exponential growth at ~6.4ms base
    let base_us = 100u64 << capped;
    let jitter = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos() as u64 % base_us.max(1))
        .unwrap_or(0);
    tokio::time::sleep(std::time::Duration::from_micros(base_us + jitter)).await;
}

// Maps a missing-key/path server error to Ok(None); passes other errors through.
fn or_none(result: redis::RedisResult<Value>) -> Result<Option<Value>> {
    match result {
        Ok(v) => Ok(Some(v)),
        Err(e) if is_missing_err(&e) => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn is_missing_err(e: &redis::RedisError) -> bool {
    matches!(e.kind(), redis::ErrorKind::Server(_)) && e.to_string().contains("exist")
}

// Extracts the first integer from a Redis reply, handling both scalar Int and Array([Int, ...]).
fn first_int(v: Value) -> Option<i64> {
    match v {
        Value::Int(n) => Some(n),
        Value::Array(arr) => arr.into_iter().find_map(|item| match item {
            Value::Int(n) => Some(n),
            _ => None,
        }),
        _ => None,
    }
}

// Extracts the first bulk string, handling both scalar BulkString and Array([BulkString, ...]).
fn first_bulk_string(v: Value) -> Option<String> {
    match v {
        Value::BulkString(s) => String::from_utf8(s).ok(),
        Value::Array(arr) => arr.into_iter().find_map(|item| match item {
            Value::BulkString(s) => String::from_utf8(s).ok(),
            _ => None,
        }),
        _ => None,
    }
}

fn parse_jsonpath_result<T: DeserializeOwned>(raw: Option<String>) -> Result<Option<T>> {
    let s = match raw {
        None => return Ok(None),
        Some(s) => s,
    };
    // Straight into what was asked for: through a tree of `Value`s first, every document read
    // was built twice — and a card read, or a document wanted as a `Value`, three times over.
    let arr: Vec<T> = serde_json::from_str(&s)?;
    Ok(arr.into_iter().next())
}

// Extracts Vec<String> from Array([Array([BulkString, ...])]) (JSONPath obj_keys format).
fn first_string_vec(v: Value) -> Option<Vec<String>> {
    match v {
        Value::Array(outer) => outer.into_iter().next().and_then(|inner| match inner {
            Value::Array(items) => items.into_iter().map(|item| match item {
                Value::BulkString(s) => String::from_utf8(s).ok(),
                _ => None,
            }).collect::<Option<Vec<String>>>(),
            _ => None,
        }),
        _ => None,
    }
}

fn parse_type_string(s: &str) -> Result<Option<JsonType>> {
    let t = match s {
        "null" => JsonType::Null,
        "boolean" => JsonType::Boolean,
        "integer" => JsonType::Integer,
        "number" => JsonType::Number,
        "string" => JsonType::String,
        "object" => JsonType::Object,
        "array" => JsonType::Array,
        _ => return Err(anyhow::anyhow!("unknown JSON type: {}", s)),
    };
    Ok(Some(t))
}

/// Says so, loudly, if this Redis is keeping everything in memory and nothing on disk.
///
/// A deployment whose Redis has both snapshotting and the append-only file turned off
/// loses every event it holds when the process restarts — and it will do so silently,
/// looking perfectly healthy right up until the moment somebody restarts a container.
/// That configuration is Redis's *default* in several distributions, so it is not an
/// exotic mistake; it is the one an operator makes by not knowing to look.
///
/// A warning rather than a refusal: an in-memory Redis is a legitimate choice for a test
/// rig or a cache, and steel is not in a position to tell that apart from a mistake. What
/// it can do is make sure nobody finds out by accident.
async fn warn_if_not_persistent(conn: &mut ConnectionManager) {
    // `CONFIG GET` on a managed Redis may be refused outright. That is not a fault: it is
    // a service whose durability somebody else is responsible for, and guessing would be
    // worse than saying nothing.
    let appendonly: Option<String> = redis::cmd("CONFIG")
        .arg("GET")
        .arg("appendonly")
        .query_async::<std::collections::HashMap<String, String>>(conn)
        .await
        .ok()
        .and_then(|map| map.get("appendonly").cloned());
    let save: Option<String> = redis::cmd("CONFIG")
        .arg("GET")
        .arg("save")
        .query_async::<std::collections::HashMap<String, String>>(conn)
        .await
        .ok()
        .and_then(|map| map.get("save").cloned());

    let (Some(appendonly), Some(save)) = (appendonly, save) else {
        tracing::debug!("this Redis will not say how it persists; assuming somebody else knows");
        return;
    };

    let aof_on = appendonly.eq_ignore_ascii_case("yes");
    let snapshots_on = !save.trim().is_empty();
    if aof_on || snapshots_on {
        tracing::info!(
            appendonly = %appendonly,
            save = %save,
            "Redis is persisting to disk"
        );
        return;
    }

    tracing::warn!(
        "this Redis has both the append-only file and snapshotting turned off: everything \
         stored here is lost when it restarts. Set `appendonly yes` (with \
         `appendfsync everysec`) or a `save` policy, or point STEEL_ONLINE_REDIS_URL at a \
         Redis somebody is backing up."
    );
}

/// Records `key` in its namespace's index, as part of the write that created it.
///
/// A no-op for a key with no `{namespace}` tag: those are not indexed and their listings
/// keep scanning. The score is always 0 — a sorted set with one score is an *ordered set of
/// strings*, which is what `ZRANGEBYLEX` reads.
fn index_add(pipe: &mut redis::Pipeline, key: &str) {
    if let Some(index) = crate::redis_index::index_of(key) {
        pipe.cmd("ZADD").arg(index).arg(0).arg(key).ignore();
    }
}

/// Removes `key` from its namespace's index, as part of the delete that removed it.
fn index_remove(pipe: &mut redis::Pipeline, key: &str) {
    if let Some(index) = crate::redis_index::index_of(key) {
        pipe.cmd("ZREM").arg(index).arg(key).ignore();
    }
}
