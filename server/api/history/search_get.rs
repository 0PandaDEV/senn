use std::collections::HashMap;

use serde_json::json;
use topcoat::{
    Result,
    context::Cx,
    router::{response::Response, route},
};

use crate::server::utils::{
    http_util::{json, query_map},
    logging::plain,
    logs::{self, Filter},
    state,
};

pub fn filter(q: &HashMap<String, String>) -> Filter {
    let text = |key: &str| q.get(key).cloned().filter(|v| !v.is_empty());
    Filter {
        host: text("host"),
        source: text("source"),
        name: text("name"),
        country: text("country"),
        exact: ["path", "vhost", "client"]
            .into_iter()
            .filter_map(|key| text(key).map(|value| (key, value)))
            .collect(),
        agent: text("ua"),
        text: text("q").unwrap_or_default(),
    }
}

pub fn span(q: &HashMap<String, String>) -> Result<(f64, f64)> {
    if !logs::enabled() {
        return Err(plain(404, "Log storage is not configured"));
    }
    let number = |key: &str| {
        q.get(key)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite())
    };
    let to = number("to").unwrap_or(state::now() as f64 + 60.0);
    Ok((number("from").unwrap_or(to - 86400.0).max(0.0), to.max(0.0)))
}

#[route(GET "/api/logs/search")]
pub async fn search(cx: &Cx) -> Result<Response> {
    let q = query_map(cx);
    let (from, to) = span(&q)?;
    let limit = q
        .get("limit")
        .and_then(|v| v.parse().ok())
        .unwrap_or(500)
        .clamp(1, 2000);
    let end = q
        .get("until")
        .and_then(|v| v.parse::<jiff::Timestamp>().ok())
        .and_then(|t| t.checked_add(jiff::SignedDuration::from_nanos(1)).ok())
        .map_or_else(|| format!("{to:.9}"), |t| t.to_string());
    let lines = logs::search(&filter(&q), from, end, limit)
        .await
        .map_err(|e| plain(502, &e))?;
    Ok(json(
        &json!({ "full": lines.len() >= limit, "lines": lines }),
    ))
}
