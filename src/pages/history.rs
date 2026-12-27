use topcoat::{
    Result,
    context::Cx,
    router::page,
    view::{View, component, view},
};

use crate::{
    app::{PageMeta, meta},
    layouts::shell::shell,
    server::utils::{logs, state},
};

#[component]
async fn history(cx: &Cx, kind: &str) -> Result<impl View> {
    let _ = cx;
    let records = state::agents().await;
    let silent = !records.iter().any(|a| a.config.collect_logs);
    let agents: Vec<(String, String)> = records.into_iter().map(|a| (a.id, a.name)).collect();
    Ok(view! {
        if logs::enabled() {
            <section class="metrics history" data-history=(kind.to_string())>
                <div class="metrics-bar">
                    <div class="history-filters">
                    <div>
                        <select data-select="" data-history-host="" aria-label="Host">
                            <option value="">"All hosts"</option>
                            for (id, name) in agents {
                                <option value=(id)>(name)</option>
                            }
                        </select>
                    </div>
                    if kind == "search" {
                        <div>
                            <select data-select="" data-history-source="" aria-label="Source">
                                <option value="">"All sources"</option>
                                <option value="container">"Containers"</option>
                                <option value="host">"Host logs"</option>
                            </select>
                        </div>
                    }
                    <div>
                        <select data-select="" data-history-name="" aria-label="Service">
                            <option value="">(if kind == "search" { "Everything" } else { "All proxies" })</option>
                        </select>
                    </div>
                    <input type="search" class="history-text" data-history-text="" placeholder=(if kind == "search" { "Search logs" } else { "Search IP, path, country" }) aria-label="Search">
                    </div>
                </div>
                if silent {
                    <p class="banner">"No host is sending logs. Turn it on under " <a href="/agents">"Agents"</a> ", Edit."</p>
                }
                <p class="banner bad" data-history-error="" hidden=(true)></p>
                <div data-history-out=""></div>
            </section>
        } else {
            <section class="empty small">
                <p>"Log storage is not configured. Set " <code>"SENN_LOGS_URL"</code> " to a VictoriaLogs instance."</p>
            </section>
        }
    })
}

#[page("/logs", with(meta("Log search · Senn")), with(PageMeta { public: false }))]
pub async fn search(cx: &Cx) -> Result<impl View> {
    let _ = cx;
    Ok(view! {
        shell(section: "logs",
            <div>
                <header class="page-head">
                    <div class="title">
                        <h1>"Log search"</h1>
                        <p class="sub">"Stored logs from every host and container"</p>
                    </div>
                </header>
                history(kind: "search")
            </div>
        )
    })
}

#[page("/traffic", with(meta("Traffic · Senn")), with(PageMeta { public: false }))]
pub async fn traffic(cx: &Cx) -> Result<impl View> {
    let _ = cx;
    Ok(view! {
        shell(section: "traffic",
            <div>
                <header class="page-head">
                    <div class="title">
                        <h1>"Traffic"</h1>
                        <p class="sub">"From Caddy, nginx and Traefik access logs"</p>
                    </div>
                </header>
                history(kind: "traffic")
            </div>
        )
    })
}
