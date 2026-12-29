use std::{
    collections::{BTreeMap, HashMap},
    time::Duration,
};

use futures::{StreamExt, TryStreamExt};
use serde_json::{Map, Value, json};
use sqlx::{Row, sqlite::SqliteRow};

use super::{
    logs::{self, Filter},
    state,
};

const HOUR: i64 = 3600;
const CHUNK: i64 = 6 * HOUR;
const KEEP: i64 = 400 * 86400;
const CURSOR: &str = "traffic_rollup_cursor";
const DONE: &str = "done";
const GROWTH: f64 = 1.04;

type Key = (&'static str, i64, String, String, String);

#[derive(Default)]
pub struct Counts(HashMap<Key, (i64, i64)>);

impl Counts {
    pub fn add(&mut self, row: &Map<String, Value>) {
        let text = |key: &str| row.get(key).and_then(Value::as_str).unwrap_or_default();
        let Ok(time) = text("_time").parse::<jiff::Timestamp>() else {
            return;
        };
        let hour = time.as_second().div_euclid(HOUR) * HOUR;
        let bytes: i64 = text("bytes").parse().unwrap_or(0);
        let duration = text("duration")
            .parse::<f64>()
            .map(|d| {
                ((d * 1000.0).max(0.01).ln() / GROWTH.ln())
                    .round()
                    .to_string()
            })
            .unwrap_or_default();
        let agent = text("agent");
        for (dim, value) in [
            ("class", text("class")),
            ("time", duration.as_str()),
            ("path", text("path")),
            ("vhost", text("vhost")),
            ("client", text("client")),
            ("ua", if agent == "-" { "" } else { agent }),
            ("country", text("country")),
            ("status", text("status")),
            ("method", text("method")),
            ("name", text("service")),
        ] {
            if value.is_empty() && dim != "name" {
                continue;
            }
            let key = (
                dim,
                hour,
                text("host").into(),
                text("name").into(),
                value.into(),
            );
            let total = self.0.entry(key).or_default();
            total.0 += 1;
            total.1 += bytes;
        }
    }

    pub async fn save(self, cursor: Option<&str>) -> Result<(), sqlx::Error> {
        let mut tx = state::pool().begin().await?;
        for ((dim, hour, host, name, value), (hits, bytes)) in self.0 {
            sqlx::query("INSERT INTO traffic_rollup (dim, hour, host, name, value, hits, bytes) VALUES (?, ?, ?, ?, ?, ?, ?) ON CONFLICT DO UPDATE SET hits = hits + excluded.hits, bytes = bytes + excluded.bytes")
                .bind(dim)
                .bind(hour)
                .bind(host)
                .bind(name)
                .bind(value)
                .bind(hits)
                .bind(bytes)
                .execute(&mut *tx)
                .await?;
        }
        if let Some(cursor) = cursor {
            sqlx::query("INSERT INTO setting (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value")
                .bind(CURSOR)
                .bind(cursor)
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await
    }
}

pub fn start() {
    if !logs::enabled() {
        return;
    }
    tokio::spawn(async {
        tokio::time::sleep(logs::SEARCHABLE_AFTER * 10).await;
        while let Err(e) = backfill().await {
            tracing::warn!("traffic totals are not built yet: {e}");
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
        loop {
            let pruned = sqlx::query("DELETE FROM traffic_rollup WHERE hour < ?")
                .bind(state::now() - KEEP)
                .execute(state::pool())
                .await;
            if let Err(e) = pruned {
                tracing::warn!("old traffic totals were not removed: {e}");
            }
            tokio::time::sleep(Duration::from_secs(86400)).await;
        }
    });
}

async fn backfill() -> Result<(), String> {
    let mut cursor = match state::setting(CURSOR).await {
        Some(done) if done == DONE => return Ok(()),
        Some(cursor) => cursor.parse().map_err(|_| "bad cursor")?,
        None => (state::now() / HOUR + 2) * HOUR,
    };
    if let Some(oldest) = logs::oldest_request().await? {
        while cursor > oldest {
            let from = cursor - CHUNK;
            let mut counts = Counts::default();
            for row in logs::uncounted(from, cursor).await? {
                if let Value::Object(row) = row {
                    counts.add(&row);
                }
            }
            counts
                .save(Some(&from.to_string()))
                .await
                .map_err(|e| e.to_string())?;
            cursor = from;
        }
    }
    Counts::default()
        .save(Some(DONE))
        .await
        .map_err(|e| e.to_string())?;
    tracing::info!("traffic totals are built");
    Ok(())
}

pub async fn ready() -> bool {
    state::setting(CURSOR).await.as_deref() == Some(DONE)
}

macro_rules! scoped {
    ($select:literal, $tail:literal) => {
        concat!(
            $select,
            " FROM traffic_rollup WHERE dim = ?1 AND hour >= ?2 AND hour < ?3 AND (?4 = '' OR host = ?4) AND (?5 = '' OR name = ?5) ",
            $tail
        )
    };
}

async fn select(
    sql: &'static str,
    dim: &str,
    filter: &Filter,
    from: f64,
    to: f64,
    limit: usize,
) -> Result<Vec<SqliteRow>, sqlx::Error> {
    sqlx::query(sql)
        .bind(dim)
        .bind(from as i64 / HOUR * HOUR)
        .bind(to.ceil() as i64)
        .bind(filter.host.as_deref().unwrap_or_default())
        .bind(filter.name.as_deref().unwrap_or_default())
        .bind(limit as i64)
        .fetch_all(state::pool())
        .await
}

pub async fn names(filter: &Filter, from: f64, to: f64) -> Result<Vec<String>, sqlx::Error> {
    let sql = scoped!("SELECT DISTINCT name", "AND name != '' ORDER BY name");
    let rows = select(sql, "class", filter, from, to, 0).await?;
    Ok(rows.iter().map(|r| r.get("name")).collect())
}

fn stamp(second: i64) -> String {
    jiff::Timestamp::from_second(second)
        .map(|t| t.to_string())
        .unwrap_or_default()
}

fn quantile(histogram: &BTreeMap<i32, i64>, q: f64) -> String {
    let goal = (histogram.values().sum::<i64>() as f64 * q).ceil() as i64;
    let mut seen = 0;
    for (bucket, hits) in histogram {
        seen += hits;
        if seen >= goal {
            return format!("{:.6}", GROWTH.powi(*bucket) / 1000.0);
        }
    }
    String::new()
}

pub async fn traffic(
    filter: &Filter,
    from: f64,
    to: f64,
    step: u64,
    top: usize,
) -> Result<Value, sqlx::Error> {
    let step = step as i64;
    let mut classes: BTreeMap<(i64, String), i64> = BTreeMap::new();
    let mut volume: BTreeMap<i64, i64> = BTreeMap::new();
    let mut hours: BTreeMap<i64, i64> = BTreeMap::new();
    let (mut requests, mut client_errors, mut server_errors, mut sent) = (0, 0, 0, 0);
    let sql = scoped!(
        "SELECT hour, value, SUM(hits) AS hits, SUM(bytes) AS bytes",
        "GROUP BY hour, value"
    );
    for row in select(sql, "class", filter, from, to, 0).await? {
        let (hour, class): (i64, String) = (row.get("hour"), row.get("value"));
        let (hits, bytes): (i64, i64) = (row.get("hits"), row.get("bytes"));
        requests += hits;
        sent += bytes;
        match class.as_str() {
            "4xx" => client_errors += hits,
            "5xx" => server_errors += hits,
            _ => {}
        }
        let at = hour - hour % step;
        *classes.entry((at, class)).or_default() += hits;
        *volume.entry(at).or_default() += bytes;
        *hours.entry(hour).or_default() += hits;
    }
    if to - from < 2.0 * 86400.0 - 60.0 {
        hours.clear();
    }

    let mut timing: BTreeMap<i64, BTreeMap<i32, i64>> = BTreeMap::new();
    let mut overall: BTreeMap<i32, i64> = BTreeMap::new();
    let sql = scoped!(
        "SELECT hour, CAST(value AS INTEGER) AS bucket, SUM(hits) AS hits",
        "GROUP BY hour, bucket"
    );
    for row in select(sql, "time", filter, from, to, 0).await? {
        let (hour, bucket, hits): (i64, i32, i64) =
            (row.get("hour"), row.get("bucket"), row.get("hits"));
        *timing
            .entry(hour - hour % step)
            .or_default()
            .entry(bucket)
            .or_default() += hits;
        *overall.entry(bucket).or_default() += hits;
    }
    let timing: Vec<Value> = [
        ("p50", 0.5),
        ("p75", 0.75),
        ("p95", 0.95),
        ("p99", 0.99),
        ("max", 1.0),
    ]
    .into_iter()
    .filter(|_| !timing.is_empty())
    .map(|(name, q)| {
        let values: Vec<Value> = timing
            .iter()
            .map(|(at, histogram)| json!([at, quantile(histogram, q)]))
            .collect();
        json!({ "metric": { "__name__": name }, "values": values })
    })
    .collect();

    let distinct = async {
        let sql = scoped!("SELECT COUNT(DISTINCT value) AS hits", "");
        let rows = select(sql, "client", filter, from, to, 0).await?;
        Ok::<i64, sqlx::Error>(rows[0].get("hits"))
    };
    let lists = futures::stream::iter(logs::TOP.map(|(field, title)| async move {
            let limit = if field == "country" { 300 } else { top };
            let sql = if field == "name" {
                scoped!(
                    "SELECT name AS value, host, value AS service, SUM(hits) AS hits",
                    "AND name != '' GROUP BY host, name, service ORDER BY hits DESC, host, name, service LIMIT ?6"
                )
            } else {
                scoped!(
                    "SELECT value, '' AS host, '' AS service, SUM(hits) AS hits",
                    "GROUP BY value ORDER BY hits DESC, value LIMIT ?6"
                )
            };
            let items: Vec<Value> = select(sql, field, filter, from, to, limit)
                .await?
                .iter()
                .map(|r| {
                    json!({
                        "value": r.get::<String, _>("value"),
                        "hits": r.get::<i64, _>("hits"),
                        "host": r.get::<String, _>("host"),
                        "service": r.get::<String, _>("service"),
                    })
                })
                .collect();
            Ok::<_, sqlx::Error>(json!({ "key": field, "title": title, "items": items }))
    }))
        .buffered(3)
        .try_collect::<Vec<Value>>();
    let (clients, tops) = futures::try_join!(distinct, lists)?;

    Ok(json!({
        "from": from,
        "to": to,
        "step": step,
        "classes": classes
            .into_iter()
            .map(|((at, class), total)| json!({ "_time": stamp(at), "class": class, "total": total.to_string() }))
            .collect::<Vec<_>>(),
        "timing": timing,
        "volume": volume
            .into_iter()
            .map(|(at, total)| json!({ "_time": stamp(at), "total": total.to_string() }))
            .collect::<Vec<_>>(),
        "totals": {
            "requests": requests.to_string(),
            "client_errors": client_errors.to_string(),
            "server_errors": server_errors.to_string(),
            "bytes": sent.to_string(),
            "p95": if overall.is_empty() { String::new() } else { quantile(&overall, 0.95) },
            "clients": clients.to_string(),
        },
        "tops": tops,
        "hours": hours
            .into_iter()
            .map(|(at, total)| json!({ "_time": stamp(at), "total": total.to_string() }))
            .collect::<Vec<_>>(),
    }))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::{Counts, GROWTH, quantile};

    #[test]
    fn counts_requests_per_hour_and_keeps_quantiles_close() {
        let mut counts = Counts::default();
        let row = serde_json::json!({"_time": "2026-12-29T10:59:59.9Z", "host": "h", "name": "p", "class": "2xx", "bytes": "5", "agent": "-"});
        counts.add(row.as_object().unwrap());
        counts.add(row.as_object().unwrap());
        let hour = "2026-12-29T10:00:00Z".parse::<jiff::Timestamp>().unwrap();
        let key = (
            "class",
            hour.as_second(),
            "h".into(),
            "p".into(),
            "2xx".into(),
        );
        assert_eq!(counts.0[&key], (2, 10));
        assert!(counts.0.keys().all(|k| k.0 != "ua"));

        let mut histogram = BTreeMap::new();
        for ms in 1..=100 {
            let bucket = (f64::from(ms).ln() / GROWTH.ln()).round() as i32;
            *histogram.entry(bucket).or_insert(0) += 1;
        }
        let p95: f64 = quantile(&histogram, 0.95).parse().unwrap();
        assert!((p95 - 0.095).abs() < 0.003, "{p95}");
    }
}
