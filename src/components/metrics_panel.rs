use topcoat::{
    Result,
    context::Cx,
    view::{View, component, view},
};

use crate::{
    components::{panels::refreshing, time_bar::time_bar},
    server::utils::{
        auth::read_cookie,
        charts::{self, Board},
        http_util::query_map,
        metrics,
    },
};

fn range(cx: &Cx) -> Option<(String, String)> {
    let mut q = query_map(cx);
    if let Some(pair) = q.remove("from").zip(q.remove("to")) {
        return Some(pair);
    }
    read_cookie(cx, "senn_range")?
        .split_once('~')
        .map(|(from, to)| (from.to_string(), to.to_string()))
}

#[component]
pub async fn metrics_panel(
    cx: &Cx,
    kind: &str,
    host: &str,
    #[default] name: &str,
) -> Result<impl View> {
    let board = if metrics::enabled() {
        charts::board(kind, host, name, range(cx), !refreshing(cx)).await
    } else {
        Board::default()
    };
    Ok(view! {
        if metrics::enabled() {
            <section class="metrics" data-metrics=(kind.to_string()) data-host=(host.to_string()) data-name=(name.to_string()) data-state=(board.state)>
                time_bar(label: board.label)
                <div class="chart-grid">
                    for panel in board.panels {
                        if let Some(heading) = panel.heading {
                            <h3 class="chart-group">(heading)</h3>
                        }
                        <section class=(format!("chart{}{}", if panel.graph.wide() { " wide" } else { "" }, if panel.empty.is_some() { " no-data" } else { "" }))>
                            <header>
                                <h3>(panel.graph.title)</h3>
                                <span class="chart-empty muted" hidden=(panel.empty.is_none())>(panel.empty.unwrap_or_default())</span>
                            </header>
                            <div class="chart-plot"></div>
                            <div class="chart-stats">
                                for card in panel.cards {
                                    <button type="button" class="chart-card" title=(card.label.clone())>
                                        <span class="chart-card-head">
                                            <i style=(format!("background:{}", card.color))></i>
                                            <span>(card.label)</span>
                                        </span>
                                        <b>(card.last)</b>
                                        <span class="chart-card-range">
                                            for (name, value) in ["Min", "Avg", "Max"].into_iter().zip(card.range) {
                                                <span><small>(name)</small>(value)</span>
                                            }
                                        </span>
                                    </button>
                                }
                            </div>
                        </section>
                    }
                </div>
            </section>
        } else {
            <section class="empty small">
                <p>"Metrics storage is not configured. Set " <code>"SENN_METRICS_URL"</code> " to a VictoriaMetrics instance."</p>
            </section>
        }
    })
}
