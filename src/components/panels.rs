use topcoat::{
    Result,
    context::Cx,
    router::request::headers,
    view::{View, component, view},
};

use crate::{
    components::ui::icon::{Icon, icon},
    server::utils::{
        auth::read_cookie,
        report::zone,
        snapshot::{self, Files},
    },
};

pub fn refreshing(cx: &Cx) -> bool {
    headers(cx).contains_key("x-senn-live")
}

#[component]
async fn code_editor(cx: &Cx, class: &str) -> Result<impl View> {
    let _ = cx;
    Ok(view! {
        <div class=(format!("editor {class}"))>
            <div class="editor-gutter">
                <div class="editor-lines">
                    <div>"1"</div>
                </div>
            </div>
            <div class="editor-body">
                <div class="editor-view">
                    <pre class="editor-highlight" aria-hidden="true"></pre>
                    <textarea class="editor-input" spellcheck="false" wrap="off" autocapitalize="off" autocomplete="off"></textarea>
                </div>
            </div>
        </div>
    })
}

#[component]
pub async fn log_panel(
    cx: &Cx,
    agent: &str,
    url: String,
    #[default] store: Option<String>,
    #[default] container: Option<String>,
    #[default] stack: Option<String>,
) -> Result<impl View> {
    let multi = stack.is_some();
    let lines = if refreshing(cx) {
        Vec::new()
    } else {
        let zone = zone(read_cookie(cx, "senn_tz"));
        snapshot::tail(agent, container, stack, &zone).await
    };
    let widest = lines
        .iter()
        .map(|line| line.source.chars().count())
        .max()
        .unwrap_or(0)
        .clamp(8, 48);
    Ok(view! {
        <div class="logs" data-logs=(url) data-multi=(multi.then_some("")) data-store=(store)>
            <div class="logs-bar">
                <input type="search" class="logs-filter" placeholder="Filter" aria-label="Filter">
                <button type="button" class="button logs-older">"Load older"</button>
                <label class="check inline">
                    <input type="checkbox" class="logs-follow" checked=(true)>
                    <span>"Follow"</span>
                </label>
                <label class="check inline">
                    <input type="checkbox" class="logs-time" checked=(true)>
                    <span>"Time"</span>
                </label>
                <span class="logs-status muted"></span>
            </div>
            <div class="logs-body" tabindex="0" style=(format!("--src-w:{widest}ch"))>
                for line in lines {
                    <div class="log" data-at=(line.at) data-from=(line.source.clone())>
                        <span class="time"><span class="date">(line.date)</span>(line.time)</span>
                        if !line.source.is_empty() {
                            <span class="source">(line.source)</span>
                        }
                        <span class="message">(line.message)</span>
                    </div>
                }
            </div>
        </div>
    })
}

#[component]
pub async fn files_panel(cx: &Cx, agent: String, root: String, abs: String) -> Result<impl View> {
    let files = if refreshing(cx) {
        Files::default()
    } else {
        snapshot::files(&agent, &root).await
    };
    let abs = abs.trim_end_matches('/').to_string();
    let disk = |path: &str| {
        if abs.is_empty() {
            path.to_string()
        } else {
            format!("{abs}/{path}")
        }
    };
    let crumbs = match (abs.is_empty(), root.is_empty()) {
        (false, _) => disk(&root),
        (true, false) => root.clone(),
        (true, true) => "/".to_string(),
    };
    let opened = files.open;
    let title = opened.as_deref().map(disk);
    Ok(view! {
        <div class="files" data-files="" data-agent=(agent) data-root=(root) data-abs=(abs.clone()) data-state=(files.state) data-loading=(opened.is_some().then_some(""))>
            <div class="files-list">
                <div class="files-crumbs" data-mid="">(crumbs)</div>
                <div class="files-tools">
                    <button type="button" class="button" data-act="new-file">"New file"</button>
                    <button type="button" class="button" data-act="new-dir">"New folder"</button>
                </div>
                <div class="files-entries">
                    if files.listed && files.entries.is_empty() {
                        <div class="entry-empty muted">"Empty folder"</div>
                    }
                    for e in files.entries {
                        <div class=(if opened.as_deref() == Some(e.path.as_str()) { "entry open" } else { "entry" }) style="--depth:0" data-dir=(e.dir.then(|| e.path.clone())) data-file=((!e.dir).then(|| e.path.clone()))>
                            <span class="glyph" data-kind=(e.kind)>
                                if e.dir {
                                    icon(name: Icon::Folder)
                                } else {
                                    icon(name: Icon::File)
                                }
                            </span>
                            <span class="name" data-mid="">(e.name)</span>
                            if !e.dir {
                                <span class="size">(e.size)</span>
                            }
                            <span class="actions">
                                <button type="button" data-ren=(e.path.clone()) title="Rename" aria-label="Rename">icon(name: Icon::Pencil, size: 14)</button>
                                <button type="button" data-del=(e.path) title="Delete" aria-label="Delete">icon(name: Icon::Trash, size: 14)</button>
                            </span>
                        </div>
                    }
                </div>
            </div>
            <div class="files-editor">
                <div class="files-head">
                    <span class=(if title.is_some() { "files-name" } else { "files-name muted" }) data-mid="">(title.clone().unwrap_or_else(|| "No file open".into()))</span>
                    <span class="files-dirty" title="Unsaved changes" aria-label="Unsaved changes" hidden=(true)></span>
                    <button type="button" class="button primary" data-act="save" disabled=(true)>"Save"</button>
                </div>
                code_editor(class: "files-text")
                <pre class="files-error" hidden=(true)></pre>
            </div>
        </div>
    })
}

#[component]
pub async fn env_panel(
    cx: &Cx,
    agent: String,
    stack: String,
    dir: String,
    compose: String,
) -> Result<impl View> {
    let _ = cx;
    Ok(view! {
        <div class="env" data-env="" data-agent=(agent) data-stack=(stack) data-dir=(dir.clone()) data-compose=(compose) data-loading="" inert=(true)>
            <div class="env-head">
                <div class="env-path"><code data-mid="">(dir) "/.env"</code></div>
                <div class="env-actions">
                    <button type="button" class="button" data-env-add="">"Add variable"</button>
                    <button type="button" class="button" data-env-save="" disabled=(true)>"Save"</button>
                    <button type="button" class="button primary" data-env-apply="" title="Save pending changes and run compose up">"Redeploy"</button>
                </div>
            </div>
            <div class="env-missing" hidden=(true)></div>
            <div class="env-split">
                <div class="env-file">
                    <div class="env-file-head">
                        <select class="env-file-pick" data-select="env-file-select" data-mid-label="" aria-label="File"></select>
                        <span class="files-dirty" title="Unsaved changes" aria-label="Unsaved changes" hidden=(true)></span>
                        <button type="button" class="button" data-env-file-save="" disabled=(true)>"Save file"</button>
                    </div>
                    code_editor(class: "env-editor")
                </div>
                <div class="env-vars">
                    <div class="env-rows">
                        for _ in 0..3 {
                            <div class="env-row">
                                <span class="skeleton"></span>
                                <span class="skeleton"></span>
                                <span class="skeleton"></span>
                            </div>
                        }
                    </div>
                </div>
            </div>
        </div>
    })
}
