use topcoat::{
    Result,
    context::Cx,
    router::{error::RouterErrorExt, page},
    view::{View, view},
};

use crate::{
    app::{PageMeta, meta},
    components::{
        badges::{ports, state_pill, usage},
        host_head::host_head,
        metrics_panel::metrics_panel,
        panels::{env_panel, files_panel, log_panel},
        ui::{
            button::{api_button, job_button},
            icon::{Icon, icon},
            nav::nav,
            policy::policy_select,
        },
    },
    composables::use_host::{Usage, load, stack_issues, stack_summary},
    layouts::shell::shell,
    server::utils::{auth::read_cookie, params},
};

#[page("/hosts/{agent}/stacks/{stack}", with(meta("Stack · Senn")), with(PageMeta { public: false }))]
pub async fn stack(cx: &Cx) -> Result<impl View> {
    let host = load(cx).await?;
    let name = params::stack(cx).to_string();
    if host.online && host.state.is_some() && host.stack(&name).is_none() {
        None::<()>.ok_or_not_found()?;
    }
    let id = host.record.id.clone();
    let host_name = host.record.link_host();
    let info = host.stack(&name).cloned();
    let containers = host
        .stack_containers(&name)
        .into_iter()
        .cloned()
        .collect::<Vec<_>>();
    let (running, total) = stack_summary(
        &containers.iter().collect::<Vec<_>>(),
        info.as_ref()
            .map(|s| s.services.as_slice())
            .unwrap_or_default(),
    );
    let base = format!("/api/hosts/{id}/stacks/{name}");
    let tab = read_cookie(cx, "senn_tab")
        .filter(|t| ["services", "edit", "files", "metrics", "logs"].contains(&t.as_str()))
        .unwrap_or_else(|| "services".into());
    let updates = host.stack_updates(&name);
    let all = containers.iter().collect::<Vec<_>>();
    let used = Usage::sum(&all);
    let issues = stack_issues(&all);
    Ok(view! {
        shell(section: "host", host: id.as_str(), tab: "stacks",
            <div data-agent=(id.clone())>
                host_head(host: &host)
                <div data-live="toolbar">
                <div class="toolbar">
                    <div class="inline">
                        <h2 class="crumbs">
                            <a (nav(cx, format!("/hosts/{id}/stacks")))>"Stacks"</a>
                            icon(name: Icon::Chevron, size: 14)
                            <strong>(name.clone())</strong>
                        </h2>
                        if !containers.is_empty() {
                            <span class=(format!("pill {}", if running == total { "ok" } else if running == 0 { "bad" } else { "warn" }))><i></i>(running) "/" (total) " running"</span>
                        } else {
                            <span class="pill idle"><i></i>"not deployed" if total > 0 { " 0/" (total) }</span>
                        }
                        if issues > 0 {
                            <span class="pill bad"><i></i>(issues) " unhealthy"</span>
                        }
                        usage(u: used)
                    </div>
                    <div class="row-actions">
                        job_button(url: format!("{base}/up"), title: format!("{name} · up"), label: "Up", glyph: Icon::Play, text: true)
                        job_button(url: format!("{base}/update"), title: format!("{name} · update"), label: "Update", glyph: Icon::Update, text: true, tone: if updates > 0 { "warn" } else { "" })
                        job_button(url: format!("{base}/restart"), title: format!("{name} · restart"), label: "Restart", glyph: Icon::Restart)
                        job_button(url: format!("{base}/stop"), title: format!("{name} · stop"), label: "Stop", glyph: Icon::Stop)
                        job_button(url: format!("{base}/pull"), title: format!("{name} · pull"), label: "Pull images", glyph: Icon::Pull)
                        job_button(url: format!("{base}/down"), title: format!("{name} · down"), label: "Down", glyph: Icon::Power, tone: "danger", confirm: Some(format!("Stop and remove the containers of {name}? Volumes are kept.")))
                        job_button(url: format!("{base}/delete"), title: format!("{name} · delete"), label: "Delete", glyph: Icon::Trash, tone: "danger", confirm: Some(format!("Delete stack {name}? This runs compose down and removes the folder {} with everything in it. Named volumes are kept.", host.stack_dir(&name))), redirect: Some(format!("/hosts/{id}/stacks")))
                    </div>
                </div>
                if let Some(i) = info.clone() {
                    if let Some(e) = i.error {
                        <div class="banner bad"><pre>(e)</pre></div>
                    }
                }

                </div>

                <div class="tabbar" data-tabs="">
                    <button type="button" class=((tab == "services").then_some("active")) data-tab="services">"Services"</button>
                    <button type="button" class=((tab == "edit").then_some("active")) data-tab="edit">"Edit"</button>
                    <button type="button" class=((tab == "files").then_some("active")) data-tab="files">"Files"</button>
                    <button type="button" class=((tab == "metrics").then_some("active")) data-tab="metrics">"Metrics"</button>
                    <button type="button" class=((tab == "logs").then_some("active")) data-tab="logs">"Logs"</button>
                </div>

                <section data-pane="services" hidden=(tab != "services")>
                <div data-live="services">
                    if containers.is_empty() {
                        <section class="empty small"><p>"Nothing is deployed. Press Up to create the containers."</p></section>
                    } else {
                        <div class="table-wrap"><table class="table" data-minor="3 4">
                            <thead><tr><th>"Service"</th><th>"State"</th><th>"Usage"</th><th>"Ports"</th><th>"Updates"</th><th></th></tr></thead>
                            <tbody>
                                for c in containers {
                                    let update = host.has_update(&c);
                                    let svc = c.service.clone().unwrap_or_else(|| c.name.clone());
                                    <tr class="row">
                                        <td>
                                            <a class="strong go" (nav(cx, format!("/hosts/{id}/containers/{}", c.id)))>
                                                if update {
                                                    icon(name: Icon::Update, size: 14)
                                                }
                                                (svc.clone())
                                            </a>
                                            <div class="sub" title=(format!("{} · {} · update policy {}", c.name, c.image, c.update_policy)) data-mid="">(c.image.clone())</div>
                                        </td>
                                        <td>state_pill(state: &c.state, health: c.health.as_deref())</td>
                                        <td>usage(u: Usage::of(&c))</td>
                                        <td>ports(ports: &c.ports, host: host_name.clone())</td>
                                        <td>policy_select(agent: id.as_str(), scope: format!("{name}/{svc}"), current: host.record.config.policies.get(&format!("{name}/{svc}")).cloned().unwrap_or_default(), inherit: format!("Inherit ({})", c.update_policy))</td>
                                        <td><div class="row-actions">
                                            if c.state == "running" {
                                                api_button(url: format!("/api/hosts/{id}/containers/{}/stop", c.id), label: "Stop", glyph: Icon::Stop)
                                            } else {
                                                api_button(url: format!("/api/hosts/{id}/containers/{}/start", c.id), label: "Start", glyph: Icon::Play)
                                            }
                                            api_button(url: format!("/api/hosts/{id}/containers/{}/restart", c.id), label: "Restart", glyph: Icon::Restart)
                                            job_button(url: format!("{base}/update?service={svc}"), title: format!("{name}/{svc} · update"), label: "Pull and recreate", glyph: Icon::Update, tone: if update { "warn" } else { "" })
                                        </div></td>
                                    </tr>
                                }
                            </tbody>
                        </table></div>
                    }
                </div>
                </section>
                <section data-pane="edit" hidden=(tab != "edit")>
                    env_panel(agent: id.clone(), stack: name.clone(), dir: host.stack_dir(&name), compose: info.as_ref().map(|i| i.file.clone()).unwrap_or_default())
                </section>
                <section data-pane="files" hidden=(tab != "files")>
                    files_panel(agent: id.clone(), root: name.clone(), abs: host.stacks_dir())
                </section>
                <section data-pane="metrics" hidden=(tab != "metrics")>
                    metrics_panel(kind: "stack", host: id.as_str(), name: name.as_str())
                </section>
                <section data-pane="logs" hidden=(tab != "logs")>
                    log_panel(agent: id.as_str(), url: format!("/api/hosts/{id}/logs?stack={name}"), stack: Some(name.clone()))
                </section>
            </div>
        )
    })
}
