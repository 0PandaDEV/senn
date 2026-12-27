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
    let found = logs::names(&base, traffic, from, to)
        .await
        .map_err(|e| plain(502, &e))?;
    Ok(json(&found))
}
