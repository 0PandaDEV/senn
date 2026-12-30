use std::collections::HashMap;

use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};

use super::{
    countries,
    logs::{self, Filter},
    rollup, state,
};

pub const LINES: usize = 500;
const STEPS: [u64; 17] = [
    1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 900, 1800, 3600, 7200, 21600, 43200, 86400,
];
const CLASSES: [&str; 5] = ["#c58ae0", "#46c27f", "#7aa7ff", "#e3a857", "#f0706d"];
const SHARES: [&str; 8] = [
    "#7aa7ff", "#46c27f", "#e3a857", "#d98fb4", "#6ccbd9", "#c58ae0", "#b5c46c", "#f0706d",
];
const OTHER: &str = "#8d8986";
const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

pub struct Line {
    pub at: String,
    pub host: String,
    pub name: String,
    pub date: String,
    pub time: String,
    pub source: String,
    pub message: String,
}

#[derive(Default)]
pub struct Lines {
    pub containers: Vec<(String, Vec<String>)>,
    pub rows: Vec<Line>,
}

pub struct Tile {
    pub label: &'static str,
    pub value: String,
    pub warn: bool,
}

pub struct Bar {
    pub value: String,
    pub label: String,
    pub hits: String,
    pub share: f64,
    pub pressed: bool,
}

pub struct Slice {
    pub label: String,
    pub color: String,
    pub percent: String,
    pub hits: String,
}

pub enum Top {
    List {
        key: String,
        title: String,
        items: Vec<Bar>,
    },
    Donut {
        title: String,
        total: String,
        gradient: String,
        rows: Vec<Slice>,
    },
}

pub struct Heat {
    pub day: &'static str,
    pub hours: Vec<(String, f64)>,
}

#[derive(Default)]
pub struct Traffic {
    pub names: Vec<String>,
    pub tiles: Vec<Tile>,
    pub countries: Option<Top>,
    pub tops: Vec<Top>,
    pub heat: Vec<Heat>,
    pub note: String,
    pub data: String,
}

pub fn zone(name: Option<String>) -> TimeZone {
    name.and_then(|n| TimeZone::get(&n).ok())
        .unwrap_or_else(TimeZone::system)
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_default()
}

fn number(value: &Value) -> Option<f64> {
    value
        .as_f64()
        .or_else(|| value.as_str()?.parse().ok())
        .filter(|v| v.is_finite())
}

pub fn stamp(at: &str, zone: &TimeZone) -> (String, String) {
    at.parse::<Timestamp>()
        .map(|t| {
            let local = t.to_zoned_datetime(zone.clone());
            (
                local.strftime("%Y-%m-%d ").to_string(),
                local.strftime("%H:%M:%S").to_string(),
            )
        })
        .unwrap_or_default()
}

pub fn strip_ansi(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' && chars.as_str().starts_with('[') {
            let rest = &chars.as_str()[1..];
            let end = rest.find(|c: char| !(c.is_ascii_digit() || c == ';'));
            if let Some(end) = end
                && rest.as_bytes()[end].is_ascii_alphabetic()
            {
                chars = rest[end + 1..].chars();
                continue;
            }
        }
        out.push(c);
    }
    out
}

pub async fn lines(hosts: &HashMap<String, String>, zone: &TimeZone) -> Result<Lines, String> {
    let filter = Filter {
        source: Some("container".into()),
        ..Default::default()
    };
    let to = state::now() as f64 + 60.0;
    let (containers, rows) = futures::try_join!(
        logs::containers(&filter, 0.0, to),
        logs::search(&filter, 0.0, format!("{to:.9}"), LINES),
    )?;
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for (stack, name) in containers {
        match groups.last_mut() {
            Some(group) if group.0 == stack => group.1.push(name),
            _ => groups.push((stack, vec![name])),
        }
    }
    let rows = rows
        .iter()
        .map(|row| {
            let (at, host, name) = (text(row, "_time"), text(row, "host"), text(row, "name"));
            let (stack, service) = (text(row, "stack"), text(row, "service"));
            let place = if stack.is_empty() || service.is_empty() {
                name.to_string()
            } else {
                format!("{stack}/{service}")
            };
            let (date, time) = stamp(at, zone);
            Line {
                at: at.to_string(),
                host: host.to_string(),
                name: name.to_string(),
                date,
                time,
                source: format!("{} {place}", hosts.get(host).map_or(host, String::as_str)),
                message: strip_ansi(text(row, "_msg")),
            }
        })
        .collect();
    Ok(Lines {
        containers: groups,
        rows,
    })
}

fn count(v: f64) -> String {
    format!("{}", v.round() as i64)
}

fn bytes(v: f64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = v;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    let digits = if v >= 100.0 || i == 0 {
        0
    } else if v >= 10.0 {
        1
    } else {
        2
    };
    let mut out = format!("{v:.digits$}");
    if out.contains('.') {
        out = out.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    format!("{out} {}", UNITS[i])
}

fn tiles(totals: &Value) -> Vec<Tile> {
    let get = |key: &str| number(&totals[key]).unwrap_or(0.0);
    let tile = |label, value, warn| Tile { label, value, warn };
    let p95 = match number(&totals["p95"]) {
        Some(s) if s < 0.001 => "<1 ms".to_string(),
        Some(s) => format!("{:.0} ms", s * 1000.0),
        None => "–".to_string(),
    };
    vec![
        tile("Requests", count(get("requests")), false),
        tile("Visitors (IPs)", count(get("clients")), false),
        tile(
            "4xx",
            count(get("client_errors")),
            get("client_errors") > 0.0,
        ),
        tile(
            "5xx",
            count(get("server_errors")),
            get("server_errors") > 0.0,
        ),
        tile("Sent", bytes(get("bytes")), false),
        tile("Response p95", p95, false),
    ]
}

fn list(top: &Value, total: f64, chosen: Option<&String>) -> Top {
    let key = text(top, "key");
    let mut items: Vec<(String, String, f64)> = top["items"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|item| {
            let value = text(item, "value");
            let label = if key == "country" {
                countries::name(value)
            } else {
                value
            };
            (
                value.to_string(),
                label.to_string(),
                number(&item["hits"]).unwrap_or(0.0),
            )
        })
        .collect();
    items.sort_by(|a, b| b.2.total_cmp(&a.2).then_with(|| a.1.cmp(&b.1)));
    Top::List {
        key: key.to_string(),
        title: text(top, "title").to_string(),
        items: items
            .into_iter()
            .map(|(value, label, hits)| Bar {
                pressed: chosen == Some(&value),
                share: if total > 0.0 {
                    hits / total * 100.0
                } else {
                    0.0
                },
                hits: count(hits),
                value,
                label,
            })
            .collect(),
    }
}

fn donut(top: &Value, total: f64, hosts: &HashMap<String, String>, one_host: bool) -> Top {
    let key = text(top, "key");
    let mut ranks: HashMap<char, usize> = HashMap::new();
    let mut slices: Vec<(String, String, f64)> = top["items"]
        .as_array()
        .into_iter()
        .flatten()
        .enumerate()
        .map(|(n, item)| {
            let mut label = text(item, "value").to_string();
            if key == "name" {
                if let Some(unit) = text(item, "service").strip_suffix(".service") {
                    label = unit.to_string();
                }
                if !one_host {
                    let host = text(item, "host");
                    let host = hosts.get(host).map_or(host, String::as_str);
                    label = format!("{host} {label}");
                }
            }
            let color = if key == "status" {
                let class = label.chars().next().unwrap_or_default();
                let rank = ranks.entry(class).or_default();
                let base = class
                    .to_digit(10)
                    .and_then(|d| CLASSES.get((d as usize).wrapping_sub(1)))
                    .unwrap_or(&OTHER);
                let shade = (*rank * 22).min(66);
                *rank += 1;
                format!("color-mix(in srgb, {base}, #000 {shade}%)")
            } else {
                SHARES[n % SHARES.len()].to_string()
            };
            (label, color, number(&item["hits"]).unwrap_or(0.0))
        })
        .collect();
    let rest = total - slices.iter().map(|s| s.2).sum::<f64>();
    if rest > 0.0 {
        slices.push(("Other".into(), OTHER.into(), rest));
    }
    let part = |hits: f64| {
        if total > 0.0 {
            hits / total * 100.0
        } else {
            0.0
        }
    };
    let mut at = 0.0;
    let stops: Vec<String> = slices
        .iter()
        .map(|(_, color, hits)| {
            let from = at;
            at += part(*hits);
            format!("{color} {from}% {at}%")
        })
        .collect();
    Top::Donut {
        title: text(top, "title").to_string(),
        total: count(total),
        gradient: if stops.is_empty() {
            "var(--element-hover) 0 100%".into()
        } else {
            stops.join(", ")
        },
        rows: slices
            .into_iter()
            .map(|(label, color, hits)| Slice {
                percent: format!("{}%", part(hits).round()),
                hits: count(hits),
                label,
                color,
            })
            .collect(),
    }
}

fn heat(hours: &Value, zone: &TimeZone) -> Vec<Heat> {
    let Some(hours) = hours.as_array().filter(|h| !h.is_empty()) else {
        return Vec::new();
    };
    let mut grid = [[0.0_f64; 24]; 7];
    for row in hours {
        if let Ok(at) = text(row, "_time").parse::<Timestamp>() {
            let at = at.to_zoned_datetime(zone.clone());
            let day = at.weekday().to_monday_zero_offset() as usize;
            grid[day][at.hour() as usize] += number(&row["total"]).unwrap_or(0.0);
        }
    }
    let max = grid.iter().flatten().fold(1.0_f64, |a, b| a.max(*b));
    grid.iter()
        .zip(DAYS)
        .map(|(row, day)| Heat {
            day,
            hours: row
                .iter()
                .enumerate()
                .map(|(hour, n)| {
                    (
                        format!("{day} {hour:02}:00 · {n} requests"),
                        if *n > 0.0 { 15.0 + n / max * 85.0 } else { 0.0 },
                    )
                })
                .collect(),
        })
        .collect()
}

pub async fn traffic(
    filter: Filter,
    q: &HashMap<String, String>,
    hosts: &HashMap<String, String>,
    zone: &TimeZone,
) -> Result<Traffic, String> {
    let param = |key: &str| {
        q.get(key)
            .and_then(|v| v.parse::<f64>().ok())
            .filter(|v| v.is_finite() && *v >= 0.0)
    };
    let to = param("to").unwrap_or(state::now() as f64);
    let from = param("from").unwrap_or((to - 3600.0).max(0.0));
    let step = q
        .get("step")
        .and_then(|v| v.parse::<u64>().ok())
        .unwrap_or_else(|| {
            STEPS
                .into_iter()
                .find(|s| *s as f64 >= (to - from) / 90.0)
                .unwrap_or(86400)
        })
        .max(((to - from) / 1000.0).ceil() as u64)
        .max(1);
    let top = q
        .get("top")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(100)
        .clamp(1, 5000);
    let base = Filter {
        name: None,
        text: String::new(),
        host: filter.host.clone(),
        source: filter.source.clone(),
        country: filter.country.clone(),
        exact: filter.exact.clone(),
        agent: filter.agent.clone(),
    };
    let ready = rollup::ready().await;
    let data = async {
        if step % 3600 == 0 && filter.only_host_and_name() && ready {
            rollup::traffic(&filter, from, to, step, top)
                .await
                .map_err(|e| e.to_string())
        } else {
            logs::traffic(&filter, from, to, step, top).await
        }
    };
    let names = async {
        if to - from >= 2.0 * 86400.0 - 60.0 && base.only_host_and_name() && ready {
            rollup::names(&base, from, to)
                .await
                .map_err(|e| e.to_string())
        } else {
            logs::names(&base, from, to).await
        }
    };
    let (data, mut names) = futures::try_join!(data, names)?;
    if let Some(chosen) = &filter.name
        && !names.contains(chosen)
    {
        names.push(chosen.clone());
    }

    let total = number(&data["totals"]["requests"]).unwrap_or(0.0);
    let found = data["tops"].as_array().cloned().unwrap_or_default();
    let country = found.iter().find(|t| t["key"] == "country");
    let empty = Vec::new();
    let placed = country
        .and_then(|t| t["items"].as_array())
        .unwrap_or(&empty);
    let known: f64 = placed.iter().filter_map(|i| number(&i["hits"])).sum();
    let tops = found
        .iter()
        .filter(|t| t["key"] != "country")
        .filter(|t| t["items"].as_array().is_some_and(|i| !i.is_empty()))
        .map(|t| match text(t, "key") {
            "status" | "method" | "name" => donut(t, total, hosts, filter.host.is_some()),
            key => list(t, total, q.get(key)),
        })
        .collect();
    Ok(Traffic {
        names,
        tiles: tiles(&data["totals"]),
        countries: country.map(|t| list(t, total, q.get("country"))),
        tops,
        heat: heat(&data["hours"], zone),
        note: if total > known {
            format!(
                "{} requests from local or unknown addresses are not on the map",
                count(total - known)
            )
        } else {
            String::new()
        },
        data: json!({
            "from": data["from"],
            "to": data["to"],
            "step": data["step"],
            "classes": data["classes"],
            "timing": data["timing"],
            "volume": data["volume"],
            "countries": placed,
        })
        .to_string(),
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn server_formats_match_the_browser() {
        assert_eq!(super::bytes(0.0), "0 B");
        assert_eq!(super::bytes(1536.0), "1.5 KiB");
        assert_eq!(super::bytes(10.0 * 1024.0 * 1024.0), "10 MiB");
        assert_eq!(super::strip_ansi("\u{1b}[1;32mok\u{1b}[0m [x]"), "ok [x]");
    }
}
