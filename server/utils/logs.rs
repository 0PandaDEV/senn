use std::{cmp::Reverse, sync::LazyLock, time::Duration};

use serde_json::{Map, Value, json};
use tokio::sync::Semaphore;

use crate::proto::LogLine;

use super::{access, config::config, geo, rollup::Counts, state};

static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(35))
        .build()
        .expect("http client")
});

static QUERIES: Semaphore = Semaphore::const_new(2);

pub const SEARCHABLE_AFTER: Duration = Duration::from_secs(1);

pub const TOP: [(&str, &str); 8] = [
    ("path", "Paths"),
    ("vhost", "Domains"),
    ("client", "Visitors"),
    ("ua", "User agents"),
    ("country", "Countries"),
    ("status", "Status codes"),
    ("method", "Methods"),
    ("name", "Proxies"),
];

pub fn enabled() -> bool {
    config().logs_url.is_some()
}

fn url(path: &str) -> Result<String, String> {
    let base = config()
        .logs_url
        .as_deref()
        .ok_or("Log storage is not configured")?;
    Ok(format!("{base}{path}"))
}

fn row(host: &str, line: LogLine) -> Map<String, Value> {
    let mut out = Map::new();
    if !line.proxy.is_empty()
        && let Some(fields) = access::parse(&line.proxy, &line.msg)
    {
        out = fields;
        if let Some(country) = out
            .get("client")
            .and_then(Value::as_str)
            .and_then(geo::country)
        {
            out.insert("country".into(), json!(country));
        }
        out.insert("proxy".into(), json!(line.proxy));
    }
    for (key, value) in [
        ("_time", line.t),
        ("_msg", line.msg),
        ("host", host.to_string()),
        ("source", line.source),
        ("name", line.name),
        ("stack", line.stack),
        ("service", line.service),
    ] {
        out.insert(key.into(), json!(value));
    }
    if out["source"] == "container" {
        out.insert("container".into(), out["name"].clone());
    }
    out
}

pub async fn ingest(host: &str, lines: Vec<LogLine>) -> bool {
    let Ok(endpoint) = url("/insert/jsonline?_stream_fields=host,source,container,stack,service")
    else {
        return false;
    };
    let mut counts = Counts::default();
    let body: Vec<String> = lines
        .into_iter()
        .filter(|line| line.source == "container")
        .map(|line| {
            let mut fields = row(host, line);
            if fields.contains_key("kind") {
                counts.add(&fields);
                fields.insert("rolled".into(), json!("1"));
            }
            Value::Object(fields).to_string()
        })
        .collect();
    let sent = CLIENT.post(endpoint).body(body.join("\n")).send().await;
    match sent.and_then(|r| r.error_for_status()) {
        Ok(_) => {
            if let Err(e) = counts.save(None).await {
                tracing::warn!("traffic totals were not updated: {e}");
            }
            true
        }
        Err(e) => {
            tracing::warn!("log storage did not accept logs: {e}");
            false
        }
    }
}

pub fn quote(text: &str) -> String {
    Value::from(text).to_string()
}

fn pattern(term: &str) -> String {
    let mut out = String::from("(?i)");
    for c in term.chars() {
        if "\\.+*?()|[]{}^$".contains(c) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

#[derive(Default)]
pub struct Filter {
    pub host: Option<String>,
    pub source: Option<String>,
    pub name: Option<String>,
    pub country: Option<String>,
    pub exact: Vec<(&'static str, String)>,
    pub agent: Option<String>,
    pub text: String,
}

impl Filter {
    pub fn only_host_and_name(&self) -> bool {
        self.source.is_none()
            && self.country.is_none()
            && self.agent.is_none()
            && self.exact.is_empty()
            && self.text.trim().is_empty()
    }

    fn query(&self) -> String {
        let mut parts: Vec<String> = [("host", &self.host), ("source", &self.source)]
            .into_iter()
            .filter_map(|(key, value)| value.as_ref().map(|v| format!("{{{key}={}}}", quote(v))))
            .collect();
        if let Some(name) = &self.name {
            let list: Vec<String> = name.split(',').map(quote).collect();
            parts.push(format!("name:in({})", list.join(",")));
        }
        if let Some(code) = &self.country {
            parts.push(format!("country:={}", quote(code)));
        }
        parts.extend(
            self.exact
                .iter()
                .map(|(key, value)| format!("{key}:={}", quote(value))),
        );
        let mut words: Vec<&str> = self.text.split_whitespace().collect();
        words.sort_by_key(|w| Reverse(w.len()));
        parts.extend(words.iter().map(|w| format!("~{}", quote(&pattern(w)))));
        if parts.is_empty() {
            "*".into()
        } else {
            parts.join(" ")
        }
    }
}

async fn post(path: &str, form: &[(&str, String)]) -> Result<String, String> {
    let _slot = QUERIES.acquire().await.map_err(|e| e.to_string())?;
    let response = CLIENT
        .post(url(path)?)
        .form(form)
        .send()
        .await
        .map_err(|_| "Log storage is unreachable".to_string())?;
    let ok = response.status().is_success();
    let body = response.text().await.map_err(|e| e.to_string())?;
    if ok {
        Ok(body)
    } else {
        tracing::warn!("log query failed: {body}");
        Err("Log query failed".into())
    }
}

async fn rows(
    query: String,
    from: f64,
    end: String,
    limit: Option<usize>,
) -> Result<Vec<Value>, String> {
    let mut form = vec![
        ("query", query),
        ("start", format!("{from:.9}")),
        ("end", end),
    ];
    if let Some(n) = limit {
        form.push(("limit", n.to_string()));
    }
    let body = post("/select/logsql/query", &form).await?;
    Ok(body
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect())
}

pub async fn search(
    filter: &Filter,
    from: f64,
    end: String,
    limit: usize,
) -> Result<Vec<Value>, String> {
    let mut found = rows(filter.query(), from, end, Some(limit)).await?;
    found.sort_by_cached_key(|r| {
        r["_time"]
            .as_str()
            .and_then(|t| t.parse::<jiff::Timestamp>().ok())
    });
    Ok(found)
}

pub async fn names(filter: &Filter, from: f64, to: f64) -> Result<Vec<String>, String> {
    let form = [
        ("query", format!("{} kind:=http", filter.query())),
        ("field", "name".to_string()),
        ("start", format!("{from:.9}")),
        ("end", format!("{to:.9}")),
    ];
    let body = post("/select/logsql/field_values", &form).await?;
    let data: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = data["values"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["value"].as_str().map(String::from))
        .collect();
    names.sort();
    Ok(names)
}

pub async fn containers(
    filter: &Filter,
    from: f64,
    to: f64,
) -> Result<Vec<(String, String)>, String> {
    let query = format!("{} | stats by (stack, name) count() total", filter.query());
    let text = |row: &Value, key: &str| row[key].as_str().unwrap_or_default().to_string();
    let mut found: Vec<(String, String)> = rows(query, from, format!("{to:.9}"), None)
        .await?
        .iter()
        .map(|row| (text(row, "stack"), text(row, "name")))
        .collect();
    found.sort_by(|a, b| (a.0.is_empty(), a).cmp(&(b.0.is_empty(), b)));
    Ok(found)
}

async fn range(query: String, from: f64, to: f64, step: u64) -> Result<Value, String> {
    let form = [
        ("query", query),
        ("start", format!("{from:.3}")),
        ("end", format!("{to:.3}")),
        ("step", format!("{step}s")),
    ];
    let body = post("/select/logsql/stats_query_range", &form).await?;
    let data: Value = serde_json::from_str(&body).map_err(|e| e.to_string())?;
    Ok(data["data"]["result"].clone())
}

const AGENT: &str =
    r#"(?:User-Agent":\[?"|" [0-9]{3} (?:[0-9]+|-) "[^"]*" ")(?P<agent>(?:[^"\\]|\\.)*)"#;

fn agents() -> String {
    format!(
        r#"| extract_regexp if (agent:"") {} from _msg"#,
        quote(AGENT)
    )
}

pub async fn oldest_request() -> Result<Option<i64>, String> {
    let query = "kind:=http | stats min(_time) t".to_string();
    let found = rows(query, 0.0, format!("{}", state::now() + 86400), None).await?;
    Ok(found
        .first()
        .and_then(|r| r["t"].as_str())
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map(|t| t.as_second()))
}

pub async fn uncounted(from: i64, to: i64) -> Result<Vec<Value>, String> {
    let query = format!(
        r#"kind:=http rolled:"" {} | fields _time, host, name, service, path, vhost, client, country, status, class, method, bytes, duration, agent"#,
        agents()
    );
    rows(query, from as f64, to.to_string(), None).await
}

pub async fn traffic(
    filter: &Filter,
    from: f64,
    to: f64,
    step: u64,
    top: usize,
) -> Result<Value, String> {
    let mut base = format!("{} kind:=http", filter.query());
    if let Some(agent) = &filter.agent {
        let agent = quote(agent);
        base = format!(
            "{base} (agent:={agent} or *{agent}*) {} | filter agent:={agent}",
            agents()
        );
    }
    let classes = rows(
        format!("{base} | stats by (_time:{step}s, class) count() total"),
        from,
        format!("{to:.9}"),
        None,
    );
    let timing = range(
        format!(
            "{base} duration:* | stats quantile(0.5, duration) p50, quantile(0.75, duration) p75, quantile(0.95, duration) p95, quantile(0.99, duration) p99, max(duration) max"
        ),
        from,
        to,
        step,
    );
    let volume = rows(
        format!("{base} | stats by (_time:{step}s) sum(bytes) total"),
        from,
        format!("{to:.9}"),
        None,
    );
    let hours = async {
        if to - from < 2.0 * 86400.0 - 60.0 {
            return Ok(Vec::new());
        }
        let query = format!("{base} | stats by (_time:1h) count() total");
        rows(query, from, format!("{to:.9}"), None).await
    };
    let totals = rows(
        format!(
            "{base} | stats count() requests, count() if (class:=\"4xx\") client_errors, count() if (class:=\"5xx\") server_errors, sum(bytes) bytes, quantile(0.95, duration) if (duration:*) p95, count_uniq(client) clients"
        ),
        from,
        format!("{to:.9}"),
        None,
    );
    let tops = futures::future::try_join_all(TOP.map(|(field, title)| {
        let limit = if field == "country" { 300 } else { top };
        let (source, column) = if field == "ua" {
            let source = format!("{base} {} | filter agent:* !agent:=\"-\"", agents());
            (source, "agent")
        } else {
            (format!("{base} {field}:*"), field)
        };
        let by = if field == "name" {
            "host, name, service"
        } else {
            column
        };
        let query = format!(
            "{source} | stats by ({by}) count() hits | sort by (hits desc, {by}) limit {limit}"
        );
        async move {
            let found = rows(query, from, format!("{to:.9}"), None).await?;
            let items: Vec<Value> = found
                .iter()
                .map(|r| {
                    json!({
                        "value": r[column],
                        "hits": r["hits"],
                        "host": r["host"],
                        "service": r["service"],
                    })
                })
                .collect();
            Ok::<_, String>(json!({ "key": field, "title": title, "items": items }))
        }
    }));
    let (classes, timing, volume, totals, tops, hours) =
        futures::try_join!(classes, timing, volume, totals, tops, hours)?;
    Ok(json!({
        "from": from,
        "to": to,
        "step": step,
        "classes": classes,
        "timing": timing,
        "volume": volume,
        "totals": totals.first(),
        "tops": tops,
        "hours": hours,
    }))
}

#[cfg(test)]
mod tests {
    use super::Filter;

    #[test]
    fn search_text_cannot_break_out_of_the_query() {
        let filter = Filter {
            host: Some("a\"} or *".into()),
            text: "foo.bar \"|".into(),
            exact: vec![("path", "/a\" or *".into())],
            ..Default::default()
        };
        assert_eq!(
            filter.query(),
            r#"{host="a\"} or *"} path:="/a\" or *" ~"(?i)foo\\.bar" ~"(?i)\"\\|""#
        );
    }
}
