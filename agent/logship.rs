use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex},
    time::Duration,
};

use futures::StreamExt;
use serde_json::Value;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    sync::mpsc,
    task::JoinSet,
};

use crate::{
    docker, handlers,
    proto::{ContainerInfo, FromAgent, LogLine},
};
use handlers::Ctx;

const FILE: &str = "log-cursors.json";
const JOURNAL: &str = "journal";
const PAUSED: &str = "paused";
const SINCE: &str = "since";
const BACKFILL: u32 = 1000;
const BATCH_LINES: usize = 500;
const BATCH_BYTES: usize = 512 * 1024;
const LINE_BYTES: usize = 16 * 1024;
const QUEUE: usize = 1000;
const ACK_WAIT: Duration = Duration::from_secs(30);
const RETRY: Duration = Duration::from_secs(5);
const GATHER: Duration = Duration::from_millis(250);
const DISCOVER: Duration = Duration::from_secs(5);

type Cursors = BTreeMap<String, String>;
type Read = Arc<Mutex<Cursors>>;

struct Item {
    key: String,
    cursor: String,
    line: LogLine,
}

pub async fn run(
    ctx: Arc<Ctx>,
    out: mpsc::UnboundedSender<FromAgent>,
    mut acks: mpsc::UnboundedReceiver<(u64, bool)>,
) {
    let path = ctx.state_dir.join(FILE);
    let mut seq = 0;
    loop {
        while !ctx.config().collect_logs {
            pause(&path);
            tokio::time::sleep(DISCOVER).await;
        }
        let disabled = async {
            while ctx.config().collect_logs {
                tokio::time::sleep(DISCOVER).await;
            }
        };
        tokio::select! {
            () = ship(&ctx, &path, &out, &mut acks, &mut seq) => return,
            () = disabled => {}
        }
    }
}

async fn ship(
    ctx: &Arc<Ctx>,
    path: &Path,
    out: &mpsc::UnboundedSender<FromAgent>,
    acks: &mut mpsc::UnboundedReceiver<(u64, bool)>,
    seq: &mut u64,
) {
    let mut saved = load(path);
    if saved.remove(PAUSED).is_some() {
        saved.insert(SINCE.into(), jiff::Timestamp::now().to_string());
        save(path, &saved);
    }
    let read: Read = Arc::new(Mutex::new(saved.clone()));
    let (tx, mut rx) = mpsc::channel::<Item>(QUEUE);
    let mut readers = JoinSet::new();
    readers.spawn(containers(ctx.clone(), read, tx.clone()));
    let since = saved
        .get(SINCE)
        .and_then(|t| t.parse::<jiff::Timestamp>().ok())
        .map(|t| t.as_second());
    readers.spawn(journal(saved.get(JOURNAL).cloned(), since, tx));
    while let Some(first) = rx.recv().await {
        tokio::time::sleep(GATHER).await;
        let mut bytes = first.line.msg.len();
        let mut batch = vec![first];
        while batch.len() < BATCH_LINES && bytes < BATCH_BYTES {
            let Ok(item) = rx.try_recv() else { break };
            bytes += item.line.msg.len();
            batch.push(item);
        }
        let lines: Vec<LogLine> = batch.iter().map(|i| i.line.clone()).collect();
        loop {
            *seq += 1;
            let msg = FromAgent::Logs {
                seq: *seq,
                lines: lines.clone(),
            };
            if out.send(msg).is_err() {
                return;
            }
            let ack = tokio::time::timeout(ACK_WAIT, async {
                while let Some((n, ok)) = acks.recv().await {
                    if n == *seq {
                        return ok;
                    }
                }
                false
            });
            if matches!(ack.await, Ok(true)) {
                break;
            }
            tokio::time::sleep(RETRY).await;
        }
        for item in batch {
            saved.insert(item.key, item.cursor);
        }
        save(path, &saved);
    }
}

fn load(path: &Path) -> Cursors {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn pause(path: &Path) {
    let saved = load(path);
    if !saved.is_empty() && !saved.contains_key(PAUSED) {
        save(path, &Cursors::from([(PAUSED.into(), String::new())]));
    }
}

fn save(path: &Path, cursors: &Cursors) {
    let Ok(text) = serde_json::to_string(cursors) else {
        return;
    };
    let staged = path.with_extension("tmp");
    if let Err(e) = std::fs::write(&staged, text).and_then(|_| std::fs::rename(&staged, path)) {
        tracing::warn!("could not save log position: {e}");
    }
}

fn proxy(name: &str) -> Option<String> {
    ["traefik", "caddy", "nginx"]
        .into_iter()
        .find(|p| name.contains(p))
        .map(String::from)
}

fn image_proxy(image: &str) -> Option<String> {
    let image = image.split('@').next().unwrap_or(image);
    let last = image.rsplit('/').next().unwrap_or(image);
    proxy(last.split(':').next().unwrap_or(last))
}

fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(LINE_BYTES));
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' && chars.peek() == Some(&'[') {
            chars.next();
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
            continue;
        }
        if out.len() + c.len_utf8() > LINE_BYTES {
            break;
        }
        if c != '\r' {
            out.push(c);
        }
    }
    out
}

async fn containers(ctx: Arc<Ctx>, read: Read, tx: mpsc::Sender<Item>) {
    let mut followers = JoinSet::new();
    let mut active: HashMap<tokio::task::Id, (String, String)> = HashMap::new();
    let mut drained: HashSet<String> = HashSet::new();
    let mut tick = tokio::time::interval(DISCOVER);
    let mut dirs = HashMap::new();
    let mut ticks = 0u64;
    loop {
        tokio::select! {
            Some(done) = followers.join_next_with_id() => {
                let id = match done {
                    Ok((id, ())) => id,
                    Err(e) => e.id(),
                };
                if let Some((_, container)) = active.remove(&id) {
                    drained.insert(container);
                }
            }
            _ = tick.tick() => {
                if ticks % 12 == 0 {
                    dirs = handlers::stacks(&ctx).await.1;
                }
                ticks += 1;
                let samples = HashMap::new();
                let Ok(list) = docker::containers(&ctx.docker, &dirs, &samples).await else {
                    continue;
                };
                for c in list {
                    let name = crate::proto::stable_name(&c.name).to_string();
                    let running = c.state == "running";
                    if running {
                        drained.remove(&c.id);
                    }
                    if drained.contains(&c.id) || active.values().any(|(n, _)| *n == name) {
                        continue;
                    }
                    let id = c.id.clone();
                    let handle = followers.spawn(follow(ctx.clone(), c, name.clone(), read.clone(), tx.clone()));
                    active.insert(handle.id(), (name, id));
                }
            }
        }
    }
}

async fn follow(ctx: Arc<Ctx>, c: ContainerInfo, name: String, read: Read, tx: mpsc::Sender<Item>) {
    let key = format!("c:{name}");
    let after = {
        let read = read.lock().expect("cursor lock");
        read.get(&key)
            .or_else(|| read.get(SINCE))
            .and_then(|t| t.parse::<jiff::Timestamp>().ok())
    };
    let since = after.map(|t| t.as_second() as i32);
    let proxy = image_proxy(&c.image);
    let mut logs = std::pin::pin!(docker::logs(&ctx.docker, &c.id, BACKFILL, true, since));
    while let Some(Ok(chunk)) = logs.next().await {
        for raw in chunk.split('\n') {
            let Some((stamp, msg)) = raw.split_once(' ') else {
                continue;
            };
            let Ok(at) = stamp.parse::<jiff::Timestamp>() else {
                continue;
            };
            let msg = clean(msg);
            if after.is_some_and(|a| at <= a) || msg.is_empty() {
                continue;
            }
            let item = Item {
                key: key.clone(),
                cursor: stamp.to_string(),
                line: LogLine {
                    t: stamp.to_string(),
                    source: "container".into(),
                    name: name.clone(),
                    stack: c.stack.clone().unwrap_or_default(),
                    service: c.service.clone().unwrap_or_default(),
                    proxy: proxy.clone().unwrap_or_default(),
                    msg,
                },
            };
            if tx.send(item).await.is_err() {
                return;
            }
            read.lock()
                .expect("cursor lock")
                .insert(key.clone(), stamp.to_string());
        }
    }
}

fn field(entry: &Value, key: &str) -> Option<String> {
    match entry.get(key)? {
        Value::String(s) => Some(s.clone()),
        Value::Array(bytes) => {
            let bytes: Vec<u8> = bytes
                .iter()
                .filter_map(|b| b.as_u64().map(|b| b as u8))
                .collect();
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        _ => None,
    }
}

fn journal_item(entry: &Value) -> Option<Item> {
    if entry.get("CONTAINER_NAME").is_some() {
        return None;
    }
    let cursor = field(entry, "__CURSOR")?;
    let micros: i64 = field(entry, "__REALTIME_TIMESTAMP")?.parse().ok()?;
    let t = jiff::Timestamp::from_microsecond(micros).ok()?.to_string();
    let unit = field(entry, "_SYSTEMD_UNIT").unwrap_or_default();
    let name = field(entry, "SYSLOG_IDENTIFIER")
        .or_else(|| field(entry, "_COMM"))
        .unwrap_or_else(|| "system".into());
    let msg = clean(&field(entry, "MESSAGE")?);
    if msg.is_empty() {
        return None;
    }
    Some(Item {
        key: JOURNAL.into(),
        cursor,
        line: LogLine {
            t,
            source: "host".into(),
            proxy: proxy(&unit).unwrap_or_default(),
            name,
            stack: String::new(),
            service: unit,
            msg,
        },
    })
}

async fn journal(mut cursor: Option<String>, since: Option<i64>, tx: mpsc::Sender<Item>) {
    loop {
        let mut command = tokio::process::Command::new("journalctl");
        command.args(["--follow", "--output=json", "--quiet", "--all"]);
        match (&cursor, since) {
            (Some(c), _) => command.args(["--no-tail", &format!("--after-cursor={c}")]),
            (None, Some(s)) => command.args(["--no-tail", &format!("--since=@{s}")]),
            (None, None) => command.arg(format!("--lines={BACKFILL}")),
        };
        let child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(e) => {
                tracing::warn!("host logs are not collected, journalctl failed: {e}");
                return;
            }
        };
        let Some(stdout) = child.stdout.take() else {
            return;
        };
        let mut lines = BufReader::new(stdout).lines();
        let mut got = false;
        while let Ok(Some(line)) = lines.next_line().await {
            let Some(item) = serde_json::from_str(&line)
                .ok()
                .and_then(|v| journal_item(&v))
            else {
                continue;
            };
            got = true;
            cursor = Some(item.cursor.clone());
            if tx.send(item).await.is_err() {
                return;
            }
        }
        if !got && child.wait().await.is_ok_and(|s| !s.success()) {
            cursor = None;
        }
        tokio::time::sleep(RETRY).await;
    }
}

#[cfg(test)]
mod tests {
    use super::journal_item;

    #[test]
    fn only_the_system_unit_marks_a_host_line_as_proxy() {
        let entry = |unit: &str| {
            serde_json::json!({
                "__CURSOR": "c",
                "__REALTIME_TIMESTAMP": "1800000000000000",
                "_SYSTEMD_UNIT": unit,
                "SYSLOG_IDENTIFIER": "nginx",
                "MESSAGE": "x",
            })
        };
        let proxy = |unit| journal_item(&entry(unit)).unwrap().line.proxy;
        assert_eq!(proxy("nginx.service"), "nginx");
        assert_eq!(proxy("user@1000.service"), "");
        assert_eq!(proxy("session-3.scope"), "");
    }
}
