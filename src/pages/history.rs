use std::collections::HashMap;

use topcoat::{
    Result,
    context::Cx,
    router::{page, request::headers},
    view::{View, component, view},
};

use crate::{
    app::{PageMeta, meta},
    components::time_bar::time_bar,
    layouts::shell::shell,
    server::{
        api::history::search_get::filter,
        utils::{
            auth::read_cookie,
            http_util::query_map,
            logs,
            report::{self, Top},
            state,
        },
    },
};

#[component]
async fn top_card(cx: &Cx, top: Top) -> Result<impl View> {
    let _ = cx;
    Ok(view! {
        match top {
            Top::List { key, title, items } => {
                <section class="history-card" data-card=(key.clone()) data-key=(key.clone())>
                    <header>
                        <h3>(title)</h3>
                        <span class="muted">"Requests"</span>
                    </header>
                    <ul class="history-bars">
                        for item in items {
                            <li role="button" tabindex="0" aria-pressed=(item.pressed.to_string()) data-filter=(key.clone()) data-value=(item.value) title=(item.label.clone()) style=(format!("--share:{}%", item.share))>
                                <span>(item.label)</span>
                                <b class="num">(item.hits)</b>
                            </li>
                        }
                    </ul>
                </section>
            }
            Top::Donut { title, total, gradient, rows } => {
                <section class="history-card" data-key=(title.clone())>
                    <header>
                        <h3>(title)</h3>
                        <span class="muted">"Requests"</span>
                    </header>
                    <div class="history-donut">
                        <div class="donut">
                            <i style=(format!("background:conic-gradient({gradient})"))></i>
                            <b class="num">(total)</b>
                        </div>
                        <ul>
                            for row in rows {
                                <li title=(row.label.clone())>
                                    <i style=(format!("background:{}", row.color))></i>
                                    <span>(row.label)</span>
                                    <small class="num">(row.percent)</small>
                                    <b class="num">(row.hits)</b>
                                </li>
                            }
                        </ul>
                    </div>
                </section>
            }
        }
    })
}

#[component]
async fn history(cx: &Cx, kind: &str) -> Result<impl View> {
    let is_search = kind == "search";
    let records = state::agents().await;
    let agents: Vec<(String, String)> = records.into_iter().map(|a| (a.id, a.name)).collect();
    let hosts: HashMap<String, String> = agents.iter().cloned().collect();
    let q = query_map(cx);
    let chosen_host = q.get("host").cloned().unwrap_or_default();
    let chosen_name = q.get("name").cloned().unwrap_or_default();
    let zone = report::zone(read_cookie(cx, "senn_tz"));
    let wanted = logs::enabled() && !headers(cx).contains_key("x-senn-live");

    let mut lines = report::Lines::default();
    let mut stats = report::Traffic::default();
    let mut error = String::new();
    if wanted && is_search {
        match report::lines(&hosts, &zone).await {
            Ok(found) => lines = found,
            Err(e) => error = e,
        }
    } else if wanted {
        match report::traffic(filter(&q), &q, &hosts, &zone).await {
            Ok(found) => stats = found,
            Err(e) => error = e,
        }
    }
    let flat = matches!(lines.containers.as_slice(), [(stack, _)] if stack.is_empty());
    let (loose, groups) = if flat {
        (
            lines.containers.pop().map(|g| g.1).unwrap_or_default(),
            Vec::new(),
        )
    } else {
        (Vec::new(), lines.containers)
    };
    let widest = lines
        .rows
        .iter()
        .map(|line| line.source.chars().count())
        .max()
        .unwrap_or(0)
        .clamp(8, 48);
    let status = match lines.rows.len() {
        0 => "No matching logs".to_string(),
        n => format!("{n} lines"),
    };
    let full = lines.rows.len() >= report::LINES;

    Ok(view! {
        if logs::enabled() {
            <section class="metrics history" id=(format!("history-{kind}")) data-history=(kind.to_string())>
                if !is_search {
                    time_bar(label: "Last 1 hour".to_string())
                }
                <div class="history-filters">
                    <div>
                        <select data-select="" data-history-host="" aria-label="Host">
                            <option value="">"All hosts"</option>
                            for (id, name) in agents {
                                <option value=(id.clone()) selected=(id == chosen_host)>(name)</option>
                            }
                        </select>
                    </div>
                    <div>
                        <select data-select="" data-history-name="" aria-label=(if is_search { "Containers" } else { "Service" }) data-multiple=(is_search.then_some(""))>
                            <option value="">(if is_search { "All containers" } else { "All proxies" })</option>
                            for name in loose {
                                <option value=(name.clone())>(name)</option>
                            }
                            for (stack, names) in groups {
                                <optgroup label=(if stack.is_empty() { "Other containers".to_string() } else { stack })>
                                    for name in names {
                                        <option value=(name.clone())>(name)</option>
                                    }
                                </optgroup>
                            }
                            for name in stats.names {
                                <option value=(name.clone()) selected=(name == chosen_name)>(name)</option>
                            }
                        </select>
                    </div>
                    <input type="search" class="history-text" data-history-text="" placeholder=(if is_search { "Search logs" } else { "Search IP, path, country" }) aria-label="Search">
                </div>
                <p class="banner bad" data-history-error="" hidden=(error.is_empty())>(error)</p>
                <div data-history-out="">
                    if is_search {
                        <div class="logs">
                            <div class="logs-bar">
                                <button type="button" class="button" data-older="" hidden=(!full)>"Load older"</button>
                                <label class="check inline">
                                    <input type="checkbox" class="logs-follow" checked=(true)>
                                    <span>"Follow"</span>
                                </label>
                                <label class="check inline">
                                    <input type="checkbox" class="logs-time" checked=(true)>
                                    <span>"Time"</span>
                                </label>
                                <span class="logs-status muted">(status)</span>
                            </div>
                            <div class="logs-body" tabindex="0" style=(format!("--src-w:{widest}ch"))>
                                for line in lines.rows {
                                    <div class="log" data-t=(line.at) data-host=(line.host) data-name=(line.name)>
                                        <span class="time"><span class="date">(line.date)</span>(line.time)</span>
                                        <span class="source">(line.source)</span>
                                        <span class="message">(line.message)</span>
                                    </div>
                                }
                            </div>
                        </div>
                    } else {
                        <div class="history-stats">
                            for tile in stats.tiles {
                                <div class=(if tile.warn { "stat-tile warn" } else { "stat-tile" })>
                                    <span>(tile.label)</span>
                                    <b>(tile.value)</b>
                                </div>
                            }
                        </div>
                        <div class="history-charts">
                            for title in ["Requests", "Response time (ms)", "Sent"] {
                                <section class="chart">
                                    <header><h3>(title)</h3></header>
                                    <div class="chart-plot"></div>
                                    <div class="chart-stats"></div>
                                </section>
                            }
                        </div>
                        <div class="history-busy">
                            if !stats.heat.is_empty() {
                                <section class="history-card" data-key="Busiest hours">
                                    <header>
                                        <h3>"Busiest hours"</h3>
                                        <span class="muted">"Requests by weekday and hour"</span>
                                    </header>
                                    <div class="history-heat">
                                        for row in stats.heat {
                                            <span>(row.day)</span>
                                            for (title, heat) in row.hours {
                                                <i title=(title) style=(format!("--heat:{heat}%"))></i>
                                            }
                                        }
                                        <span></span>
                                        for hour in ["00:00", "06:00", "12:00", "18:00"] {
                                            <small>(hour)</small>
                                        }
                                    </div>
                                </section>
                            }
                        </div>
                        <div class="history-geo">
                            <div class="history-countries">
                                if let Some(top) = stats.countries {
                                    top_card(top: top)
                                }
                            </div>
                            <section class="history-card">
                                <header>
                                    <h3>"Map"</h3>
                                    <a class="muted" href="https://db-ip.com" target="_blank" rel="noreferrer">"IP Geolocation by DB-IP"</a>
                                </header>
                                <div class="history-map">
                                    <div class="history-zoom">
                                        <button type="button" class="button" data-zoom-in="" aria-label="Zoom in">"+"</button>
                                        <button type="button" class="button" data-zoom-out="" aria-label="Zoom out">"−"</button>
                                        <button type="button" class="button" data-zoom-reset="">"Reset"</button>
                                    </div>
                                </div>
                                <p class="muted small">(stats.note)</p>
                            </section>
                        </div>
                        <div class="history-tops">
                            for top in stats.tops {
                                top_card(top: top)
                            }
                        </div>
                    }
                </div>
                if !is_search {
                    <div hidden=(true) data-history-data=(stats.data)></div>
                }
            </section>
        } else {
            <section class="empty small">
                <p>"Log storage is not configured. Set " <code>"SENN_LOGS_URL"</code> " to a VictoriaLogs instance."</p>
            </section>
        }
    })
}

#[page("/logs", with(meta("Logs · Senn")), with(PageMeta { public: false }))]
pub async fn search(cx: &Cx) -> Result<impl View> {
    let _ = cx;
    Ok(view! {
        shell(section: "logs",
            <div>
                <header class="page-head">
                    <div class="title">
                        <h1>"Logs"</h1>
                        <p class="sub">"Stored container logs from every host"</p>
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
