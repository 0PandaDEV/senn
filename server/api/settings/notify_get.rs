use serde_json::json;
use topcoat::{
    Result,
    context::Cx,
    router::{response::Response, route},
};

use crate::server::utils::{http_util::json, notify};

#[route(GET "/api/settings/notify")]
pub async fn read(cx: &Cx) -> Result<Response> {
    let _ = cx;
    Ok(json(&json!({ "targets": notify::current().targets })))
}
