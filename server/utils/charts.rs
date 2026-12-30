use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::Value;

use super::{
    metrics::{self, Query},
    state,
};

const POINTS: f64 = 120.0;
const STEPS: [u64; 22] = [
    1, 2, 3, 5, 6, 10, 15, 20, 30, 60, 120, 180, 300, 600, 900, 1800, 3600, 7200, 10800, 21600,
    43200, 86400,
];
const PALETTE: [&str; 8] = [
    "#7aa7ff", "#46c27f", "#e3a857", "#d98fb4", "#6ccbd9", "#c58ae0", "#b5c46c", "#f0706d",
];
const QUICK: [(&str, &str); 12] = [
    ("now-5m", "Last 5 minutes"),
    ("now-15m", "Last 15 minutes"),
    ("now-30m", "Last 30 minutes"),
    ("now-1h", "Last 1 hour"),
    ("now-3h", "Last 3 hours"),
    ("now-6h", "Last 6 hours"),
    ("now-12h", "Last 12 hours"),
    ("now-24h", "Last 24 hours"),
    ("now-2d", "Last 2 days"),
    ("now-7d", "Last 7 days"),
    ("now-30d", "Last 30 days"),
    ("now-90d", "Last 90 days"),
];

#[derive(Clone, Copy, Serialize)]
pub struct Def {
    id: &'static str,
    metric: &'static str,
    label: &'static str,
    scale: f64,
    dashed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    by: Option<&'static str>,
}

impl Def {
    const fn by(mut self, by: &'static str) -> Self {
        self.by = Some(by);
        self
    }

    const fn bits(mut self) -> Self {
        self.scale = 8.0;
        self
    }

    const fn dashed(mut self) -> Self {
        self.dashed = true;
        self
    }

    fn grouped(&self) -> Option<&'static str> {
        self.by
            .filter(|by| !["sum", "count", "stopped"].contains(by))
    }
}

#[derive(Clone, Copy, Serialize)]
pub struct Graph {
    pub group: &'static str,
    pub title: &'static str,
    pub unit: &'static str,
    log: bool,
    mirror: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    hint: Option<&'static str>,
    defs: &'static [Def],
}

impl Graph {
    const fn hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }

    pub fn wide(&self) -> bool {
        self.defs.len() > 3
            || self
                .defs
                .iter()
                .any(|d| matches!(d.by, Some("container" | "service")))
    }
}

const fn def(id: &'static str, metric: &'static str, label: &'static str) -> Def {
    Def {
        id,
        metric,
        label,
        scale: 1.0,
        dashed: false,
        by: None,
    }
}

const fn line(
    group: &'static str,
    title: &'static str,
    unit: &'static str,
    defs: &'static [Def],
) -> Graph {
    Graph {
        group,
        title,
        unit,
        log: false,
        mirror: false,
        hint: None,
        defs,
    }
}

const fn log(
    group: &'static str,
    title: &'static str,
    unit: &'static str,
    defs: &'static [Def],
) -> Graph {
    let mut graph = line(group, title, unit, defs);
    graph.log = true;
    graph
}

const fn mirror(
    group: &'static str,
    title: &'static str,
    unit: &'static str,
    defs: &'static [Def],
) -> Graph {
    let mut graph = line(group, title, unit, defs);
    graph.mirror = true;
    graph
}

const HOST: &[Graph] = &[
    line(
        "CPU",
        "CPU",
        "percent",
        &[def("cpu", "senn_host_cpu_percent", "CPU")],
    ),
    line(
        "CPU",
        "Load average",
        "number",
        &[
            def("l1", "senn_host_load1", "1 min"),
            def("l5", "senn_host_load5", "5 min"),
            def("l15", "senn_host_load15", "15 min"),
        ],
    ),
    line(
        "CPU",
        "CPU breakdown",
        "percent",
        &[
            def("user", "senn_host_cpu_user_percent", "User"),
            def("system", "senn_host_cpu_system_percent", "System"),
            def("iowait", "senn_host_cpu_iowait_percent", "I/O wait"),
            def("steal", "senn_host_cpu_steal_percent", "Steal"),
            def("irq", "senn_host_cpu_irq_percent", "IRQ"),
        ],
    ),
    line(
        "CPU",
        "Pressure",
        "percent",
        &[
            def("pc", "senn_host_pressure_cpu_percent", "CPU"),
            def("pm", "senn_host_pressure_memory_percent", "Memory"),
            def(
                "pmf",
                "senn_host_pressure_memory_full_percent",
                "Memory (full)",
            ),
            def("pi", "senn_host_pressure_io_percent", "I/O"),
            def("pif", "senn_host_pressure_io_full_percent", "I/O (full)"),
        ],
    )
    .hint("Pressure stall info is off in this kernel. Boot with psi=1 to enable it."),
    line(
        "Memory",
        "Memory",
        "bytes",
        &[
            def("used", "senn_host_mem_used_bytes", "Used"),
            def("cached", "senn_host_mem_cached_bytes", "Cached"),
            def("buffers", "senn_host_mem_buffers_bytes", "Buffers"),
            def("free", "senn_host_mem_free_bytes", "Free"),
            def("total", "senn_host_mem_total_bytes", "Total").dashed(),
        ],
    ),
    line(
        "Memory",
        "Swap",
        "bytes",
        &[
            def("used", "senn_host_swap_used_bytes", "Used"),
            def("total", "senn_host_swap_total_bytes", "Total").dashed(),
        ],
    ),
    line(
        "Memory",
        "Swap activity",
        "rate",
        &[
            def("in", "senn_host_swap_in_bytes_per_second", "Swap in"),
            def("out", "senn_host_swap_out_bytes_per_second", "Swap out"),
        ],
    ),
    line(
        "Disk",
        "Disk usage",
        "bytes",
        &[
            def("used", "senn_host_disk_used_bytes", "Used"),
            def("total", "senn_host_disk_total_bytes", "Total").dashed(),
        ],
    ),
    mirror(
        "Disk",
        "Disk throughput",
        "rate",
        &[
            def("read", "senn_host_io_read_bytes_per_second", "Read"),
            def("write", "senn_host_io_write_bytes_per_second", "Write"),
        ],
    ),
    log(
        "Disk",
        "Disk operations",
        "ops",
        &[
            def("read", "senn_host_io_read_ops_per_second", "Reads"),
            def("write", "senn_host_io_write_ops_per_second", "Writes"),
        ],
    ),
    line(
        "Disk",
        "Disk busy",
        "percent",
        &[def("busy", "senn_host_io_busy_percent", "Busiest disk")],
    ),
    mirror(
        "Network",
        "Network traffic",
        "bits",
        &[
            def("rx", "senn_host_net_rx_bytes_per_second", "In").bits(),
            def("tx", "senn_host_net_tx_bytes_per_second", "Out").bits(),
        ],
    ),
    log(
        "Network",
        "Network packets",
        "ops",
        &[
            def("rx", "senn_host_net_rx_packets_per_second", "In"),
            def("tx", "senn_host_net_tx_packets_per_second", "Out"),
        ],
    ),
    log(
        "Network",
        "Network errors and drops",
        "ops",
        &[
            def("rx", "senn_host_net_rx_errors_per_second", "In"),
            def("tx", "senn_host_net_tx_errors_per_second", "Out"),
        ],
    ),
    log(
        "System",
        "Processes",
        "number",
        &[
            def("total", "senn_host_processes_total", "Total"),
            def("running", "senn_host_processes_running", "Running"),
            def("blocked", "senn_host_processes_blocked", "Blocked"),
        ],
    ),
    line(
        "System",
        "TCP connections",
        "number",
        &[def("tcp", "senn_host_tcp_connections", "In use")],
    ),
    line(
        "System",
        "Open files",
        "number",
        &[def("files", "senn_host_open_files", "File handles")],
    ),
    log(
        "System",
        "Context switches and interrupts",
        "ops",
        &[
            def(
                "ctx",
                "senn_host_context_switches_per_second",
                "Context switches",
            ),
            def("irq", "senn_host_interrupts_per_second", "Interrupts"),
        ],
    ),
    line(
        "System",
        "Temperature",
        "celsius",
        &[def(
            "temp",
            "senn_host_temperature_celsius",
            "Hottest sensor",
        )],
    )
    .hint("This host exposes no temperature sensor."),
    line(
        "System",
        "Uptime",
        "duration",
        &[def("up", "senn_host_uptime_seconds", "Uptime")],
    ),
    line(
        "Docker",
        "Containers",
        "count",
        &[
            def("running", "senn_container_running", "Running").by("sum"),
            def("stopped", "senn_container_running", "Not running").by("stopped"),
        ],
    ),
    line(
        "Docker",
        "Restarting containers",
        "count",
        &[def("restarting", "senn_container_restarting", "Restarting").by("sum")],
    ),
    log(
        "Docker",
        "Docker objects",
        "count",
        &[
            def("images", "senn_host_docker_images", "Images"),
            def("volumes", "senn_host_docker_volumes", "Volumes"),
            def("networks", "senn_host_docker_networks", "Networks"),
        ],
    ),
    line(
        "Docker",
        "Image storage",
        "bytes",
        &[def("size", "senn_host_docker_images_bytes", "Images")],
    ),
    line(
        "Per container",
        "Container CPU",
        "percent",
        &[def("cpu", "senn_container_cpu_percent", "CPU").by("container")],
    ),
    line(
        "Per container",
        "Container memory",
        "bytes",
        &[def("mem", "senn_container_mem_bytes", "Memory").by("container")],
    ),
    line(
        "Per container",
        "Container memory of limit",
        "percent",
        &[def("memp", "senn_container_mem_percent", "Memory").by("container")],
    ),
    line(
        "Per container",
        "Container network in",
        "bits",
        &[def("rx", "senn_container_net_rx_bytes_per_second", "In")
            .by("container")
            .bits()],
    ),
    line(
        "Per container",
        "Container network out",
        "bits",
        &[def("tx", "senn_container_net_tx_bytes_per_second", "Out")
            .by("container")
            .bits()],
    ),
    line(
        "Per container",
        "Container disk read",
        "rate",
        &[def("read", "senn_container_io_read_bytes_per_second", "Read").by("container")],
    ),
    line(
        "Per container",
        "Container disk write",
        "rate",
        &[def("write", "senn_container_io_write_bytes_per_second", "Write").by("container")],
    ),
    log(
        "Per container",
        "Container processes",
        "number",
        &[def("pids", "senn_container_pids", "Processes").by("container")],
    ),
];

const STACK: &[Graph] = &[
    line(
        "Resources",
        "CPU",
        "percent",
        &[def("cpu", "senn_container_cpu_percent", "CPU").by("service")],
    ),
    log(
        "Resources",
        "CPU throttling",
        "ops",
        &[def(
            "thr",
            "senn_container_cpu_throttled_per_second",
            "Throttled periods",
        )
        .by("service")],
    ),
    line(
        "Resources",
        "Memory",
        "bytes",
        &[def("mem", "senn_container_mem_bytes", "Memory").by("service")],
    ),
    log(
        "Resources",
        "Processes",
        "number",
        &[def("pids", "senn_container_pids", "Processes").by("service")],
    ),
    mirror(
        "Network",
        "Network traffic",
        "bits",
        &[
            def("rx", "senn_container_net_rx_bytes_per_second", "In")
                .by("sum")
                .bits(),
            def("tx", "senn_container_net_tx_bytes_per_second", "Out")
                .by("sum")
                .bits(),
        ],
    ),
    log(
        "Network",
        "Network packets",
        "ops",
        &[
            def("rx", "senn_container_net_rx_packets_per_second", "In").by("sum"),
            def("tx", "senn_container_net_tx_packets_per_second", "Out").by("sum"),
        ],
    ),
    mirror(
        "Disk",
        "Disk throughput",
        "rate",
        &[
            def("read", "senn_container_io_read_bytes_per_second", "Read").by("sum"),
            def("write", "senn_container_io_write_bytes_per_second", "Write").by("sum"),
        ],
    ),
    log(
        "Disk",
        "Disk operations",
        "ops",
        &[
            def("read", "senn_container_io_read_ops_per_second", "Reads").by("sum"),
            def("write", "senn_container_io_write_ops_per_second", "Writes").by("sum"),
        ],
    ),
    line(
        "State",
        "Containers",
        "count",
        &[
            def("running", "senn_container_running", "Running").by("sum"),
            def("stopped", "senn_container_running", "Not running").by("stopped"),
        ],
    ),
    line(
        "State",
        "Health checks",
        "count",
        &[
            def("ok", "senn_container_healthy", "Healthy").by("sum"),
            def("bad", "senn_container_healthy", "Unhealthy").by("stopped"),
        ],
    ),
    line(
        "State",
        "Restarting containers",
        "count",
        &[def("restarting", "senn_container_restarting", "Restarting").by("sum")],
    ),
];

const CONTAINER: &[Graph] = &[
    line(
        "Resources",
        "CPU",
        "percent",
        &[def("cpu", "senn_container_cpu_percent", "CPU")],
    ),
    log(
        "Resources",
        "CPU throttling",
        "ops",
        &[def(
            "thr",
            "senn_container_cpu_throttled_per_second",
            "Throttled periods",
        )],
    ),
    line(
        "Resources",
        "Memory",
        "bytes",
        &[
            def("mem", "senn_container_mem_bytes", "Memory"),
            def("limit", "senn_container_mem_limit_bytes", "Limit").dashed(),
        ],
    ),
    line(
        "Resources",
        "Memory of limit",
        "percent",
        &[def("memp", "senn_container_mem_percent", "Memory")],
    ),
    log(
        "Resources",
        "Processes",
        "number",
        &[def("pids", "senn_container_pids", "Processes")],
    ),
    mirror(
        "Network",
        "Network traffic",
        "bits",
        &[
            def("rx", "senn_container_net_rx_bytes_per_second", "In").bits(),
            def("tx", "senn_container_net_tx_bytes_per_second", "Out").bits(),
        ],
    ),
    log(
        "Network",
        "Network packets",
        "ops",
        &[
            def("rx", "senn_container_net_rx_packets_per_second", "In"),
            def("tx", "senn_container_net_tx_packets_per_second", "Out"),
        ],
    ),
    mirror(
        "Disk",
        "Disk throughput",
        "rate",
        &[
            def("read", "senn_container_io_read_bytes_per_second", "Read"),
            def("write", "senn_container_io_write_bytes_per_second", "Write"),
        ],
    ),
    log(
        "Disk",
        "Disk operations",
        "ops",
        &[
            def("read", "senn_container_io_read_ops_per_second", "Reads"),
            def("write", "senn_container_io_write_ops_per_second", "Writes"),
        ],
    ),
    line(
        "State",
        "State",
        "count",
        &[
            def("running", "senn_container_running", "Running"),
            def("restarting", "senn_container_restarting", "Restarting"),
            def("healthy", "senn_container_healthy", "Healthy"),
        ],
    ),
];

pub struct Card {
    pub label: String,
    pub color: &'static str,
    pub last: String,
    pub range: [String; 3],
    max: f64,
}

pub struct Panel {
    pub graph: Graph,
    pub heading: Option<&'static str>,
    pub cards: Vec<Card>,
    pub empty: Option<String>,
}

#[derive(Default)]
pub struct Board {
    pub label: String,
    pub panels: Vec<Panel>,
    pub state: String,
}

fn seconds(expression: &str) -> Option<u64> {
    let rest = expression.strip_prefix("now-")?;
    let unit = match rest.chars().last()? {
        's' => 1,
        'm' => 60,
        'h' => 3600,
        'd' => 86400,
        'w' => 604800,
        'M' => 2_592_000,
        'y' => 31_536_000,
        _ => return None,
    };
    rest[..rest.len() - 1]
        .parse::<u64>()
        .ok()?
        .checked_mul(unit)
        .filter(|s| *s > 0 && *s <= 86400 * 800)
}

fn trim(v: f64, digits: usize) -> String {
    let out = format!("{v:.digits$}");
    if out.contains('.') {
        out.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        out
    }
}

fn scaled(v: f64, base: f64, units: &[&str]) -> String {
    let mut value = v.abs();
    let mut i = 0;
    while value >= base && i < units.len() - 1 {
        value /= base;
        i += 1;
    }
    let digits = if value >= 100.0 || (i == 0 && !(units[0] == "/s" && value < 10.0)) {
        0
    } else if value >= 10.0 {
        1
    } else {
        2
    };
    let sign = if v < 0.0 { "-" } else { "" };
    format!("{sign}{} {}", trim(value, digits), units[i])
}

fn duration(v: f64) -> String {
    let mut rest = v.abs().round() as u64;
    let mut parts = Vec::new();
    for (size, name) in [(86400, "d"), (3600, "h"), (60, "m"), (1, "s")] {
        if rest >= size {
            parts.push(format!("{}{name}", rest / size));
            rest %= size;
        }
        if parts.len() == 2 {
            break;
        }
    }
    if parts.is_empty() {
        "0s".into()
    } else {
        parts.join(" ")
    }
}

pub fn format(v: f64, unit: &str) -> String {
    match unit {
        "ops" => scaled(v, 1000.0, &["/s", "k/s", "M/s", "G/s"]),
        "celsius" => format!("{} °C", trim(v, 1)),
        "duration" => duration(v),
        "percent" => format!("{}%", trim(v, if v >= 100.0 { 0 } else { 1 })),
        "bytes" => scaled(v, 1024.0, &["B", "KiB", "MiB", "GiB", "TiB"]),
        "rate" => scaled(v, 1024.0, &["B/s", "KiB/s", "MiB/s", "GiB/s", "TiB/s"]),
        "bits" => scaled(
            v,
            1000.0,
            &["bit/s", "kbit/s", "Mbit/s", "Gbit/s", "Tbit/s"],
        ),
        "count" => format!("{}", v.round() as i64),
        _ => trim(v, if v.abs() >= 100.0 { 0 } else { 2 }),
    }
}

fn short(v: f64) -> Value {
    if v == 0.0 || !v.is_finite() {
        return 0.into();
    }
    let factor = 10f64.powi(3 - v.abs().log10().floor() as i32);
    ((v * factor).round() / factor).into()
}

fn cards(graph: &Graph, replies: &[Value], from: f64, to: f64) -> Vec<Card> {
    let mut found = Vec::new();
    for (index, (def, reply)) in graph.defs.iter().zip(replies).enumerate() {
        let Some(series) = reply["series"].as_array() else {
            continue;
        };
        let mut series: Vec<(String, &Value)> = series
            .iter()
            .map(|s| {
                let key = def
                    .grouped()
                    .and_then(|by| s["labels"][by].as_str())
                    .unwrap_or_default();
                (key.to_string(), s)
            })
            .collect();
        if def.grouped().is_some() {
            series.sort_by(|a, b| a.0.cmp(&b.0));
        } else {
            series.truncate(1);
        }
        for (i, (key, series)) in series.into_iter().enumerate() {
            let points: Vec<[f64; 4]> = series["points"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    Some([
                        p[0].as_f64()?,
                        p[1].as_f64()? * def.scale,
                        p[2].as_f64()? * def.scale,
                        p[3].as_f64()? * def.scale,
                    ])
                })
                .filter(|p| p[0] >= from && p[0] <= to)
                .collect();
            let grouped = def.grouped().is_some();
            let label = match (grouped, key.is_empty()) {
                (true, false) => key,
                (true, true) => "(none)".into(),
                (false, _) => def.label.into(),
            };
            let stats = points.last().map(|last| {
                let min = points.iter().fold(f64::INFINITY, |a, p| a.min(p[2]));
                let max = points.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[3]));
                let avg = points.iter().map(|p| p[1]).sum::<f64>() / points.len() as f64;
                (last[3], min, avg, max)
            });
            let show = |v: Option<f64>| v.map_or_else(|| "–".into(), |v| format(v, graph.unit));
            found.push(Card {
                label,
                color: PALETTE[if grouped { i } else { index } % PALETTE.len()],
                last: show(stats.map(|s| s.0)),
                range: [
                    show(stats.map(|s| s.1)),
                    show(stats.map(|s| s.2)),
                    show(stats.map(|s| s.3)),
                ],
                max: stats.map_or(f64::NEG_INFINITY, |s| s.3),
            });
        }
    }
    found.sort_by(|a, b| b.max.total_cmp(&a.max));
    found
}

async fn replies(
    graph: &Graph,
    host: &str,
    name: &BTreeMap<&str, String>,
    from: f64,
    to: f64,
    step: u64,
) -> Result<Vec<Value>, String> {
    futures::future::try_join_all(graph.defs.iter().map(|def| {
        let container = def.metric.starts_with("senn_container");
        let scope = |key: &str| container.then(|| name.get(key).cloned()).flatten();
        let query = Query {
            host: host.to_string(),
            metric: def.metric.to_string(),
            from,
            to,
            step: step as f64,
            container: scope("container"),
            stack: scope("stack"),
            service: None,
            by: def.by.map(String::from),
        };
        async move {
            let mut reply = metrics::query(query).await.map_err(|(_, e)| e)?;
            for series in reply["series"].as_array_mut().into_iter().flatten() {
                for point in series["points"].as_array_mut().into_iter().flatten() {
                    for value in point.as_array_mut().into_iter().flatten().skip(1) {
                        *value = short(value.as_f64().unwrap_or(0.0));
                    }
                }
            }
            Ok::<_, String>(reply)
        }
    }))
    .await
}

pub async fn board(
    kind: &str,
    host: &str,
    name: &str,
    range: Option<(String, String)>,
    query: bool,
) -> Board {
    let graphs = match kind {
        "host" => HOST,
        "stack" => STACK,
        "container" => CONTAINER,
        _ => &[],
    };
    let (from_expression, length) = range
        .filter(|(_, to)| to == "now")
        .and_then(|(from, _)| seconds(&from).map(|length| (from, length)))
        .unwrap_or_else(|| ("now-1h".into(), 3600));
    let label = QUICK
        .iter()
        .find(|(from, _)| *from == from_expression)
        .map_or_else(
            || format!("{from_expression} to now"),
            |(_, label)| label.to_string(),
        );
    let to = state::now() as f64;
    let from = to - length as f64;
    let wanted = length as f64 / POINTS;
    let step = STEPS
        .into_iter()
        .find(|s| *s as f64 >= wanted)
        .unwrap_or(86400);
    let mut scope = BTreeMap::new();
    if kind == "stack" || kind == "container" {
        scope.insert(
            if kind == "stack" {
                "stack"
            } else {
                "container"
            },
            name.to_string(),
        );
    }
    let found = if query {
        futures::future::join_all(
            graphs
                .iter()
                .map(|graph| replies(graph, host, &scope, from, to, step)),
        )
        .await
    } else {
        graphs.iter().map(|_| Ok(Vec::new())).collect()
    };
    let mut group = "";
    let panels = graphs
        .iter()
        .zip(&found)
        .map(|(graph, reply)| {
            let heading = (graph.group != group).then_some(graph.group);
            group = graph.group;
            let cards = reply
                .as_ref()
                .map(|r| cards(graph, r, from, to))
                .unwrap_or_default();
            let empty = match reply {
                Err(e) => Some(e.clone()),
                Ok(r) if !r.is_empty() && cards.iter().all(|c| c.max == f64::NEG_INFINITY) => {
                    Some(graph.hint.unwrap_or("No data in this range").to_string())
                }
                Ok(_) => None,
            };
            Panel {
                graph: *graph,
                heading,
                cards,
                empty,
            }
        })
        .collect();
    let replies: Vec<Option<&Vec<Value>>> = found.iter().map(|r| r.as_ref().ok()).collect();
    let state = serde_json::json!({
        "graphs": graphs,
        "from": from,
        "to": to,
        "replies": query.then_some(replies),
    })
    .to_string();
    Board {
        label,
        panels,
        state,
    }
}

#[cfg(test)]
mod tests {
    use super::format;

    #[test]
    fn server_formats_match_the_browser() {
        assert_eq!(format(0.0, "percent"), "0%");
        assert_eq!(format(1536.0, "bytes"), "1.5 KiB");
        assert_eq!(format(0.5, "ops"), "0.5 /s");
        assert_eq!(format(90061.0, "duration"), "1d 1h");
        assert_eq!(super::seconds("now-7d"), Some(604800));
    }
}
