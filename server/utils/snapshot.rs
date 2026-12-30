use std::time::Duration;

use jiff::{Timestamp, tz::TimeZone};
use serde_json::{Value, json};

use crate::proto::Op;

use super::{
    hub::{self, StreamMsg},
    report::{Line, stamp, strip_ansi},
};

const TAIL: u32 = 200;
const WAIT: Duration = Duration::from_secs(3);
const COMPOSE: [&str; 4] = [
    "compose.yaml",
    "compose.yml",
    "docker-compose.yaml",
    "docker-compose.yml",
];

pub struct Entry {
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub kind: &'static str,
    pub size: String,
}

#[derive(Default)]
pub struct Files {
    pub entries: Vec<Entry>,
    pub listed: bool,
    pub open: Option<String>,
    pub state: Option<String>,
}

async fn ask(agent: &str, op: Op) -> Result<Value, String> {
    tokio::time::timeout(WAIT, hub::request(agent, op))
        .await
        .map_err(|_| "Agent did not answer in time".to_string())?
}

fn split(at: &str) -> bool {
    let b = at.as_bytes();
    b.len() > 10 && b[..4].iter().all(u8::is_ascii_digit) && b[4] == b'-' && b[10] == b'T'
}

fn exact(at: &str) -> String {
    let Some(rest) = at.strip_suffix('Z') else {
        return at.to_string();
    };
    let (whole, fraction) = rest.split_once('.').unwrap_or((rest, ""));
    format!("{whole}.{fraction:0<9}Z")
}

fn line(raw: &str, multi: bool, zone: &TimeZone) -> Line {
    let mut text = strip_ansi(raw).replace('\r', "");
    let mut source = String::new();
    if multi
        && !split(&text)
        && let Some((label, rest)) = text.split_once('\t')
    {
        source = label.to_string();
        text = rest.to_string();
    }
    let mut at = String::new();
    if split(&text)
        && let Some((head, rest)) = text.split_once(' ')
        && head.len() > 20
    {
        at = head.to_string();
        text = rest.to_string();
    }
    let (date, time) = stamp(&at, zone);
    Line {
        at: if at.parse::<Timestamp>().is_ok() {
            exact(&at)
        } else {
            at
        },
        host: String::new(),
        name: String::new(),
        date,
        time,
        source,
        message: text,
    }
}

pub async fn tail(
    agent: &str,
    container: Option<String>,
    stack: Option<String>,
    zone: &TimeZone,
) -> Vec<Line> {
    let multi = stack.is_some();
    let op = Op::Logs {
        container,
        stack,
        containers: Vec::new(),
        tail: TAIL,
        follow: false,
    };
    let Ok(mut handle) = hub::open_stream(agent, op, true) else {
        return Vec::new();
    };
    let mut lines = Vec::new();
    let _ = tokio::time::timeout(WAIT, async {
        while let Some(StreamMsg::Chunk(chunk)) = handle.rx.recv().await {
            lines.push(line(&chunk, multi, zone));
        }
    })
    .await;
    if multi {
        lines.sort_by(|a, b| a.at.cmp(&b.at));
    }
    lines
}

fn language(name: &str) -> &'static str {
    let name = name.to_lowercase();
    if name == ".env" || name.starts_with(".env.") || name.ends_with(".env") {
        return "env";
    }
    if name == "dockerfile" || name.starts_with("dockerfile.") || name.ends_with(".dockerfile") {
        return "docker";
    }
    match name.rsplit_once('.').map_or("", |(_, ext)| ext) {
        "yml" | "yaml" => "yaml",
        "json" => "json",
        "sh" | "bash" | "zsh" => "shell",
        "conf" | "cfg" | "ini" | "toml" | "properties" => "conf",
        "md" | "txt" => "doc",
        "js" | "ts" | "py" | "rb" | "go" | "rs" | "php" | "lua" => "code",
        "html" | "css" | "xml" | "svg" => "markup",
        _ => "other",
    }
}

fn size(n: u64) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1_048_576 => format!("{:.1} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

fn join(root: &str, name: &str) -> String {
    if root.is_empty() {
        name.to_string()
    } else {
        format!("{root}/{name}")
    }
}

pub async fn files(agent: &str, root: &str) -> Files {
    let Ok(found) = ask(agent, Op::ListDir { path: root.into() }).await else {
        return Files::default();
    };
    let entries: Vec<Entry> = found
        .as_array()
        .into_iter()
        .flatten()
        .map(|e| {
            let name = e["name"].as_str().unwrap_or_default().to_string();
            let dir = e["kind"] == "dir";
            Entry {
                path: join(root, &name),
                kind: if dir { "dir" } else { language(&name) },
                size: size(e["size"].as_u64().unwrap_or(0)),
                dir,
                name,
            }
        })
        .collect();
    let compose = COMPOSE
        .iter()
        .find_map(|c| entries.iter().find(|e| !e.dir && e.name == *c));
    Files {
        open: compose.map(|entry| entry.path.clone()),
        entries,
        listed: true,
        state: Some(json!({ "entries": found }).to_string()),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn stamps_sort_as_text() {
        assert_eq!(
            super::exact("2026-01-01T00:00:00.5Z"),
            "2026-01-01T00:00:00.500000000Z"
        );
    }
}
