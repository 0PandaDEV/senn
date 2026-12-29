use topcoat::{
    Result,
    context::Cx,
    router::{response::Response, route},
};

use super::search_get::{filter, span};
use crate::server::utils::{
    http_util::{json, query_map},
    logging::plain,
    logs,
};

#[route(GET "/api/logs/traffic")]
pub async fn traffic(cx: &Cx) -> Result<Response> {
    let q = query_map(cx);
    let (from, to) = span(&q)?;
    let step = q
        .get("step")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or(60)
        .max(((to - from) / 1000.0).ceil() as u64)
        .max(1);
    let top = q
        .get("top")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 5000);
    let data = logs::traffic(&filter(&q), from, to, step, top)
        .await
        .map_err(|e| plain(502, &e))?;
    Ok(json(&data))
}
