use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};

use bollard::{Docker, query_parameters::InspectImageOptions};
use futures::{
    StreamExt,
    stream::{self, BoxStream, SelectAll},
};
use serde_json::{Value, json};
use tokio::{sync::mpsc::UnboundedSender, time::MissedTickBehavior};

use crate::{
    compose, docker, files,
    proto::{
        AgentConfig, ContainerInfo, FromAgent, HostState, Op, ResourceKind, StackAction, StackInfo,
    },
    resources,
    updates::{self, Updates},
};

pub struct Ctx {
    pub docker: Docker,
    pub docker_bin: String,
    pub cfg: RwLock<AgentConfig>,
    pub updates: Updates,
    pub state_dir: PathBuf,
    pub stacks_dir: String,
    pub samples: RwLock<HashMap<String, docker::Sample>>,
    pub host: RwLock<Option<crate::proto::HostStats>>,
    busy: Mutex<HashSet<String>>,
}

impl Ctx {
    pub fn new(state_dir: PathBuf, stacks_dir: String, docker: Docker) -> Self {
        let cfg = std::fs::read_to_string(state_dir.join("config.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        Self {
            docker,
            docker_bin: std::env::var("SENN_AGENT_DOCKER_BIN").unwrap_or_else(|_| "docker".into()),
            cfg: RwLock::new(cfg),
            updates: Updates::load(&state_dir),
            state_dir,
            stacks_dir,
            samples: RwLock::new(HashMap::new()),
            host: RwLock::new(None),
            busy: Mutex::new(HashSet::new()),
        }
    }

    pub fn set_config(&self, config: AgentConfig) {
        if let Ok(text) = serde_json::to_string(&config) {
            let _ = std::fs::write(self.state_dir.join("config.json"), text);
        }
        *self.cfg.write().expect("cfg lock") = config;
    }

    pub fn config(&self) -> AgentConfig {
        self.cfg.read().expect("cfg lock").clone()
    }

    fn lock(&self, key: &str) -> Option<BusyGuard<'_>> {
        let mut set = self.busy.lock().expect("busy lock");
        if set.insert(key.to_string()) {
            Some(BusyGuard {
                ctx: self,
                key: key.to_string(),
            })
        } else {
            None
        }
    }
}

struct BusyGuard<'a> {
    ctx: &'a Ctx,
    key: String,
}

impl Drop for BusyGuard<'_> {
    fn drop(&mut self) {
        self.ctx.busy.lock().expect("busy lock").remove(&self.key);
    }
}

pub async fn stacks(ctx: &Ctx) -> (Vec<StackInfo>, HashMap<String, String>) {
    let root = files::root(&ctx.stacks_dir).ok();
    let stacks = match &root {
        Some(r) => compose::discover(&ctx.docker_bin, r).await,
        None => Vec::new(),
    };
    let mut dirs = HashMap::new();
    for s in &stacks {
        dirs.insert(
            format!("{}/{}", ctx.stacks_dir.trim_end_matches('/'), s.name),
            s.name.clone(),
        );
        if let Some(r) = &root {
            dirs.insert(
                r.join(&s.name).to_string_lossy().into_owned(),
                s.name.clone(),
            );
        }
    }
    (stacks, dirs)
}

pub async fn state(ctx: &Ctx) -> Result<HostState, String> {
    let (stacks, dirs) = stacks(ctx).await;
    let samples = ctx.samples.read().expect("samples lock").clone();
    let mut containers = docker::containers(&ctx.docker, &dirs, &samples).await?;
    let cfg = ctx.config();
    let fallback = cfg.policy_default();
    for c in &mut containers {
        let overridden = c.stack.as_deref().and_then(|stack| {
            c.service
                .as_deref()
                .and_then(|s| cfg.policies.get(&format!("{stack}/{s}")))
                .or_else(|| cfg.policies.get(stack))
        });
        c.update_policy = match overridden {
            Some(p) => p.clone(),
            None if c.update_policy.is_empty() => fallback.to_string(),
            None => c.update_policy.clone(),
        };
    }
    ctx.updates.reconcile(&ctx.docker, &containers).await;
    let (updates, updates_checked_at) = ctx.updates.snapshot();
    Ok(HostState {
        stacks,
        containers,
        updates,
        updates_checked_at,
        stacks_dir: ctx.stacks_dir.clone(),
        stacks_dir_ok: files::root(&ctx.stacks_dir).is_ok(),
        host: ctx.host.read().expect("host lock").clone(),
    })
}

fn stack_paths(stacks_dir: &str, stack: &str) -> Result<(PathBuf, PathBuf), String> {
    if stack.is_empty() || stack.contains('/') || stack.starts_with('.') {
        return Err("invalid stack name".into());
    }
    let dir = files::resolve(stacks_dir, stack)?;
    let file = compose::find_file(&dir).ok_or_else(|| format!("no compose file in {stack}"))?;
    Ok((dir, file))
}

pub async fn run_stack(
    ctx: &Ctx,
    stack: &str,
    action: StackAction,
    service: Option<&str>,
    mut line: impl FnMut(String),
) -> Result<(), String> {
    let (dir, _) = stack_paths(&ctx.stacks_dir, stack)?;
    let _guard = ctx
        .lock(stack)
        .ok_or_else(|| format!("another operation on {stack} is still running"))?;
    let pull = match action {
        StackAction::Pull | StackAction::Update => {
            registry_services(ctx, &dir, service, &mut line).await?
        }
        _ => Vec::new(),
    };
    for args in compose::steps(action, service, &pull) {
        compose::run(&ctx.docker_bin, &dir, &args, &mut line).await?;
    }
    if action == StackAction::Delete {
        files::remove(&ctx.stacks_dir, stack)?;
        line(format!("removed {}", dir.display()));
    }
    if action == StackAction::Update
        && let Ok(st) = state(ctx).await
    {
        let images: Vec<String> = st
            .containers
            .iter()
            .filter(|c| c.stack.as_deref() == Some(stack))
            .filter(|c| service.is_none() || c.service.as_deref() == service)
            .map(|c| c.image.clone())
            .collect();
        ctx.updates
            .refresh(&ctx.docker, &st.containers, &images)
            .await;
    }
    Ok(())
}

async fn registry_services(
    ctx: &Ctx,
    dir: &Path,
    service: Option<&str>,
    line: &mut impl FnMut(String),
) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (name, image) in compose::images(&ctx.docker_bin, dir).await? {
        let Some(image) = image else { continue };
        if service.is_some_and(|s| s != name) {
            continue;
        }
        match ctx
            .docker
            .inspect_image(&image, None::<InspectImageOptions>)
            .await
        {
            Ok(inspect) if updates::is_local(&inspect) => {
                line(format!("{name}: {image} is a local image, not pulling"));
            }
            _ => out.push(name),
        }
    }
    Ok(out)
}

pub async fn check_updates(ctx: &Ctx, progress: impl FnMut(String)) -> Result<(), String> {
    let st = state(ctx).await?;
    let watched: Vec<_> = st
        .containers
        .iter()
        .filter(|c| c.update_policy != "off")
        .cloned()
        .collect();
    ctx.updates.check(&ctx.docker, &watched, progress).await;
    Ok(())
}

pub async fn update_all(ctx: &Ctx, mut line: impl FnMut(String)) -> Result<(), String> {
    let st = state(ctx).await?;
    let behind: HashSet<&str> = st
        .updates
        .iter()
        .filter(|u| u.status == "available")
        .map(|u| u.image.as_str())
        .collect();
    let mut targets: Vec<(String, String)> = st
        .containers
        .iter()
        .filter(|c| c.update_policy != "off" && behind.contains(c.image.as_str()))
        .filter_map(|c| Some((c.stack.clone()?, c.service.clone()?)))
        .collect();
    targets.sort();
    targets.dedup();
    if targets.is_empty() {
        line("nothing to update".into());
        return Ok(());
    }
    let total = targets.len();
    let mut failed = Vec::new();
    for (i, (stack, service)) in targets.into_iter().enumerate() {
        line(format!("» [{}/{total}] {stack}/{service}", i + 1));
        if let Err(e) = run_stack(ctx, &stack, StackAction::Update, Some(&service), &mut line).await
        {
            line(format!("failed: {e}"));
            failed.push(format!("{stack}/{service}"));
        }
    }
    if failed.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} of {total} failed: {}",
            failed.len(),
            failed.join(", ")
        ))
    }
}

pub async fn auto_update(ctx: &Ctx, out: &UnboundedSender<FromAgent>) {
    let Ok(st) = state(ctx).await else { return };
    let behind: HashSet<&str> = st
        .updates
        .iter()
        .filter(|u| u.status == "available")
        .map(|u| u.image.as_str())
        .collect();
    let mut targets: Vec<(String, String)> = st
        .containers
        .iter()
        .filter(|c| c.update_policy == "auto" && behind.contains(c.image.as_str()))
        .filter_map(|c| Some((c.stack.clone()?, c.service.clone()?)))
        .collect();
    targets.sort();
    targets.dedup();
    for (stack, service) in targets {
        tracing::info!("auto update {stack}/{service}");
        let mut log = Vec::new();
        let result = run_stack(ctx, &stack, StackAction::Update, Some(&service), |l| {
            log.push(l)
        })
        .await;
        let _ = out.send(FromAgent::Event {
            kind: "auto_update".into(),
            data: json!({ "stack": stack, "service": service, "ok": result.is_ok(), "error": result.err(), "tail": log.iter().rev().take(5).rev().collect::<Vec<_>>() }),
        });
    }
}

pub fn spawn_stream(
    ctx: Arc<Ctx>,
    id: u64,
    op: Op,
    out: UnboundedSender<FromAgent>,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let chunk = |data: String| {
            let _ = out.send(FromAgent::Chunk { id, data });
        };
        let result: Result<(), String> = match op {
            Op::Stack {
                stack,
                action,
                service,
            } => run_stack(&ctx, &stack, action, service.as_deref(), chunk).await,
            Op::CheckUpdates => check_updates(&ctx, chunk).await,
            Op::SelfUpdate { tag } => crate::selfupdate::run(&tag, chunk).await,
            Op::UpdateAll => update_all(&ctx, chunk).await,
            Op::Prune { kind } => {
                let what = match kind {
                    ResourceKind::Image => "images",
                    ResourceKind::Volume => "volumes",
                    ResourceKind::Network => "networks",
                };
                chunk(format!("pruning unused {what}…"));
                resources::prune(&ctx.docker, kind)
                    .await
                    .map(|(count, space)| {
                        if kind == ResourceKind::Network {
                            chunk(format!("» removed {count} {what}"));
                        } else {
                            chunk(format!(
                                "» freed {} · removed {count} {what}",
                                resources::size(space)
                            ));
                        }
                    })
            }
            Op::Logs {
                container,
                stack,
                containers,
                tail,
                follow,
            } => logs(&ctx, container, stack, containers, tail, follow, &out, id).await,
            _ => Err("not a streaming operation".into()),
        };
        let _ = out.send(FromAgent::End {
            id,
            ok: result.is_ok(),
            error: result.err(),
        });
    })
}

const REATTACH: Duration = Duration::from_secs(2);

type LogSource = BoxStream<'static, (String, String, Option<Result<String, String>>)>;

fn stamp(line: &str) -> Option<&str> {
    line.split(' ')
        .next()
        .filter(|t| t.parse::<jiff::Timestamp>().is_ok())
}

fn log_source(
    docker: &Docker,
    c: &ContainerInfo,
    label: String,
    tail: u32,
    follow: bool,
    since: Option<i32>,
) -> LogSource {
    let name = crate::proto::stable_name(&c.name).to_string();
    docker::logs(docker, &c.id, tail, follow, since)
        .map(Some)
        .chain(stream::once(async { None }))
        .map(move |item| (name.clone(), label.clone(), item))
        .boxed()
}

#[allow(clippy::too_many_arguments)]
async fn logs(
    ctx: &Ctx,
    container: Option<String>,
    stack: Option<String>,
    containers: Vec<String>,
    tail: u32,
    follow: bool,
    out: &UnboundedSender<FromAgent>,
    id: u64,
) -> Result<(), String> {
    let prefix = !containers.is_empty() || stack.is_some();
    let by_stack = stack.filter(|_| containers.is_empty() && container.is_none());
    let picked: Vec<String> = if containers.is_empty() {
        container.into_iter().collect()
    } else {
        containers
    };
    let (_, dirs) = stacks(ctx).await;
    let samples = HashMap::new();
    let list = docker::containers(&ctx.docker, &dirs, &samples).await?;
    let names: HashSet<String> = list
        .iter()
        .filter(|c| picked.iter().any(|p| *p == c.id || *p == c.name))
        .map(|c| crate::proto::stable_name(&c.name).to_string())
        .collect();
    let wanted = |c: &ContainerInfo| match &by_stack {
        Some(s) => c.stack.as_deref() == Some(s),
        None => names.contains(crate::proto::stable_name(&c.name)),
    };
    let label = |c: &ContainerInfo| match (&c.stack, &c.service) {
        _ if !prefix => String::new(),
        (_, Some(v)) if by_stack.is_some() => v.clone(),
        (Some(s), Some(v)) => format!("{s}/{v}"),
        _ => c.name.clone(),
    };

    let mut merged = SelectAll::new();
    let mut live = HashSet::new();
    for c in list.iter().filter(|c| wanted(c)) {
        live.insert(crate::proto::stable_name(&c.name).to_string());
        merged.push(log_source(&ctx.docker, c, label(c), tail, follow, None));
    }
    if live.is_empty() {
        return Err("nothing to read logs from".into());
    }

    let mut last: HashMap<String, String> = HashMap::new();
    let mut floor: HashMap<String, String> = HashMap::new();
    let mut ended: HashMap<String, i32> = HashMap::new();
    let mut tick = tokio::time::interval(REATTACH);
    tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            Some((name, label, item)) = merged.next() => match item {
                Some(Ok(text)) => {
                    for l in text.split('\n').filter(|l| !l.is_empty()) {
                        if let Some(at) = stamp(l) {
                            if floor.get(&name).is_some_and(|f| at <= f.as_str()) {
                                continue;
                            }
                            last.insert(name.clone(), at.to_string());
                        }
                        let data = if prefix {
                            format!("{label}\t{l}")
                        } else {
                            l.to_string()
                        };
                        if out.send(FromAgent::Chunk { id, data }).is_err() {
                            return Ok(());
                        }
                    }
                }
                Some(Err(e)) if !ended.contains_key(&name) => return Err(e),
                Some(Err(_)) => {}
                None => {
                    live.remove(&name);
                    ended.insert(name, jiff::Timestamp::now().as_second() as i32);
                }
            },
            _ = tick.tick(), if follow => {
                let Ok(list) = docker::containers(&ctx.docker, &dirs, &samples).await else {
                    continue;
                };
                for c in list.iter().filter(|c| wanted(c)) {
                    let name = crate::proto::stable_name(&c.name).to_string();
                    if !live.insert(name.clone()) {
                        continue;
                    }
                    if let Some(l) = last.get(&name) {
                        floor.insert(name.clone(), l.clone());
                    }
                    let since = ended.get(&name).map(|at| at - 2);
                    merged.push(log_source(&ctx.docker, c, label(c), tail, follow, since));
                }
            }
            else => return Ok(()),
        }
        if !follow && merged.is_empty() {
            return Ok(());
        }
    }
}

pub async fn handle(ctx: &Ctx, op: Op) -> Result<Value, String> {
    let dir = ctx.stacks_dir.clone();
    let blocking = |f: Box<dyn FnOnce() -> Result<Value, String> + Send>| async move {
        tokio::task::spawn_blocking(f)
            .await
            .map_err(|e| e.to_string())?
    };
    match op {
        Op::State => serde_json::to_value(state(ctx).await?).map_err(|e| e.to_string()),
        Op::Container { id, action } => {
            docker::container_action(&ctx.docker, &id, action).await?;
            Ok(Value::Null)
        }
        Op::ListDir { path } => {
            blocking(Box::new(move || {
                serde_json::to_value(files::list(&dir, &path)?).map_err(|e| e.to_string())
            }))
            .await
        }
        Op::ReadTree { path } => {
            blocking(Box::new(move || {
                serde_json::to_value(files::read_tree(&dir, &path)?).map_err(|e| e.to_string())
            }))
            .await
        }
        Op::ReadFile { path } => {
            blocking(Box::new(move || {
                Ok(json!({ "content": files::read(&dir, &path)? }))
            }))
            .await
        }
        Op::WriteFile {
            path,
            content,
            validate,
        } => {
            if validate {
                let target = files::resolve(&dir, &path)?;
                let name = target
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if compose::is_compose_file(&name) {
                    let parent = target.parent().ok_or("invalid path")?.to_path_buf();
                    compose::validate(&ctx.docker_bin, &parent, &content).await?;
                }
            }
            let shown = format!(
                "{}/{}",
                dir.trim_end_matches('/'),
                path.trim_start_matches('/')
            );
            blocking(Box::new(move || {
                files::write(&dir, &path, &content).map(|_| json!({ "path": shown }))
            }))
            .await
        }
        Op::MakeDir { path } => {
            blocking(Box::new(move || {
                files::make_dir(&dir, &path).map(|_| Value::Null)
            }))
            .await
        }
        Op::Remove { path } => {
            blocking(Box::new(move || {
                files::remove(&dir, &path).map(|_| Value::Null)
            }))
            .await
        }
        Op::Rename { from, to } => {
            blocking(Box::new(move || {
                files::rename(&dir, &from, &to).map(|_| Value::Null)
            }))
            .await
        }
        Op::CreateStack { name, compose } => {
            let valid = !name.is_empty()
                && name.len() <= 64
                && name
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_alphanumeric())
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
            if !valid {
                return Err("stack names use letters, digits, - and _".into());
            }
            let target = files::resolve(&dir, &name)?;
            if target.exists() {
                return Err("a folder with that name already exists".into());
            }
            compose::validate(&ctx.docker_bin, &target, &compose).await?;
            let shown = format!("{}/{}/docker-compose.yml", dir.trim_end_matches('/'), name);
            blocking(Box::new(move || {
                files::make_dir(&dir, &name)?;
                files::write(&dir, &format!("{name}/docker-compose.yml"), &compose)?;
                Ok(json!({ "path": shown }))
            }))
            .await
        }
        Op::Resources { kind } => {
            let to = |v: Result<Value, serde_json::Error>| v.map_err(|e| e.to_string());
            match kind {
                ResourceKind::Image => {
                    to(serde_json::to_value(resources::images(&ctx.docker).await?))
                }
                ResourceKind::Volume => {
                    to(serde_json::to_value(resources::volumes(&ctx.docker).await?))
                }
                ResourceKind::Network => to(serde_json::to_value(
                    resources::networks(&ctx.docker).await?,
                )),
            }
        }
        Op::RemoveResource { kind, id, force } => resources::remove(&ctx.docker, kind, &id, force)
            .await
            .map(|_| Value::Null),
        _ => Err("unsupported operation".into()),
    }
}
