use topcoat::{
    Result,
    context::Cx,
    router::{response::Response, route},
};

use super::search_get::{filter, span};
use crate::server::utils::{
    http_util::{json, query_map},
    logging::plain,
    logs::{self, Filter},
    rollup,
};

#[route(GET "/api/logs/names")]
pub async fn names(cx: &Cx) -> Result<Response> {
    let q = query_map(cx);
    let (from, to) = span(&q)?;
    let base = Filter {
        name: None,
        text: String::new(),
        ..filter(&q)
    };
    let traffic = q.contains_key("traffic");
    let totals = traffic
        && to - from >= 2.0 * 86400.0 - 60.0
        && base.only_host_and_name()
        && rollup::ready().await;
    let found = if totals {
        rollup::names(&base, from, to)
            .await
            .map_err(|e| plain(500, &e.to_string()))?
    } else {
        logs::names(&base, traffic, from, to)
            .await
            .map_err(|e| plain(502, &e))?
    };
    Ok(json(&found))
}
