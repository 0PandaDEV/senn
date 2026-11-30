use serde_json::json;
use topcoat::{
    Result,
    context::Cx,
    router::{response::Response, route},
};

use crate::server::utils::{http_util::json, logging::plain, release};

#[route(POST "/api/agents/check")]
pub async fn check(cx: &Cx) -> Result<Response> {
    let _ = cx;
    release::refresh()
        .await
        .map_err(|e| plain(502, &format!("Release lookup failed: {e}")))?;
    Ok(json(&json!({ "ok": true })))
}
