//! One instance: overview with telemetry, console, worlds, players & operators, mods (drag & drop),
//! backups and settings.

use dioxus::prelude::*;

use super::{Banner, ConfirmButton, Empty, Icon, Linkified, LoginCard, Meter, Page, PanelHead, Spark, Stat, run_job, use_state, use_toast};
use crate::state::{Game, Loader, LogKind, Mode, Status, human_bytes, human_duration, now_ms};
use crate::{actions, backup, instance, process};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Tab {
    Overview,
    Console,
    Worlds,
    Players,
    Mods,
    Properties,
    Backups,
    Settings,
}

fn tabs(game: Game) -> Vec<(Tab, &'static str, &'static str)> {
    let mut t = vec![
        (Tab::Overview, "Overview", "grid"),
        (Tab::Console, "Console", "terminal"),
        (Tab::Worlds, "Worlds", "globe"),
        (Tab::Players, "Players", "users"),
        (Tab::Mods, "Mods", "box"),
    ];
    if game == Game::Minecraft {
        t.push((Tab::Properties, "Properties", "sliders"));
    }
    t.push((Tab::Backups, "Backups", "archive"));
    t.push((Tab::Settings, "Settings", "settings"));
    t
}

#[component]
pub fn InstancePage(id: String, nav: Signal<Page>, tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let mut tab = use_signal(|| Tab::Overview);
    let Some(inst) = state.instance(&id) else {
        return rsx! { div { class: "page", Empty { icon: "server", title: "Instance not found", text: "It may have been deleted." } } };
    };
    let status = state.status(&id);
    let task = state.running_task_for(&id);
    let current = tab();
    let (s1, s2, s3, s4, s5, s6) = (state.clone(), state.clone(), state.clone(), state.clone(), state.clone(), state.clone());
    let (i1, i2, i3, i4, i5, i6) = (id.clone(), id.clone(), id.clone(), id.clone(), id.clone(), id.clone());
    let status_css = status.css();
    let status_label = status.label();
    let busy = task.is_some();
    let software = instance::software_label(&inst);
    let update_hint = match (inst.game, inst.loader) {
        (Game::Hytale, _) => "Back up, download the latest version of this patchline, swap it in and restart",
        (Game::Minecraft, Loader::Vanilla) => "Back up, install the newest Minecraft release (the world is upgraded) and restart",
        (Game::Minecraft, _) => "Back up, install the newest loader build for this Minecraft version and restart",
    };

    rsx! {
        // the console fills the window below the header (no page scroll when it already fits)
        div { class: if current == Tab::Console { "page fill" } else { "page" },
            header { class: "inst-header glass",
                div { class: "inst-id",
                    div { class: "inst-avatar {status_css}", Icon { name: "server" } }
                    div {
                        div { class: "title-row",
                            h1 { "{inst.name}" }
                            span { class: "pill {status_css}", span { class: "dot {status_css}" } "{status_label}" }
                        }
                        div { class: "chips",
                            span { class: "chip", "{software}" }
                            if inst.game == Game::Hytale { span { class: "chip", "{inst.patchline}" } }
                            span { class: "chip", "{inst.game.protocol()} {inst.port}" }
                            span { class: "chip", "{inst.max_memory_mb / 1024} GB RAM" }
                        }
                    }
                }
                div { class: "action-bar",
                    if status.is_active() {
                        button { class: "btn", disabled: status == Status::Stopping || busy,
                            onclick: move |_| { let id = i1.clone(); run_job(&s1, toast, move |st| async move { process::stop(&st, &id).await.map(|_| String::new()) }) },
                            Icon { name: "stop" } "Stop"
                        }
                        button { class: "btn", disabled: status == Status::Stopping || busy,
                            onclick: move |_| { let id = i2.clone(); run_job(&s2, toast, move |st| async move { process::restart(&st, &id).await.map(|_| String::new()) }) },
                            Icon { name: "restart" } "Restart"
                        }
                    } else {
                        button { class: "btn primary", disabled: busy,
                            onclick: move |_| { let id = i4.clone(); run_job(&s4, toast, move |st| async move { process::start(&st, &id).await.map(|_| String::new()) }) },
                            Icon { name: "play" } "Start"
                        }
                    }
                    button { class: "btn", disabled: busy, title: "{update_hint}",
                        onclick: move |_| toast.result(actions::update_instance(&s5, &i5), "Update started - progress below"),
                        Icon { name: "zap" } "Update"
                    }
                    button { class: "btn", disabled: busy, title: "Back up world + mods now",
                        onclick: move |_| toast.result(actions::backup_now(&s6, &i6, String::new()), "Backup started"),
                        Icon { name: "archive" } "Back up"
                    }
                    if status.is_active() {
                        ConfirmButton { label: "Kill", confirm: "Kill without saving?", class: "ghost danger-text", disabled: false,
                            onconfirm: move |_| process::kill(&s3, &i3)
                        }
                    }
                }
            }
            Activity { id: id.clone(), tick }
            nav { class: "tabs",
                for (t, label, icon) in tabs(inst.game) {
                    button { key: "{label}", class: if current == t { "tab active" } else { "tab" }, title: "{label}", onclick: move |_| tab.set(t),
                        Icon { name: icon } span { class: "tab-label", "{label}" }
                    }
                }
            }
            match current {
                Tab::Overview => rsx! { Overview { id: id.clone(), tick, tab } },
                Tab::Console => rsx! { Console { id: id.clone(), tick } },
                Tab::Worlds if inst.game == Game::Minecraft => rsx! { super::minecraft::McWorlds { id: id.clone(), tick } },
                Tab::Worlds => rsx! { Worlds { id: id.clone(), tick } },
                Tab::Players => rsx! { Players { id: id.clone(), tick } },
                Tab::Mods => rsx! { Mods { id: id.clone(), tick } },
                Tab::Properties => rsx! { super::minecraft::McProperties { key: "{id}", id: id.clone(), tick } },
                Tab::Backups => rsx! { Backups { id: id.clone(), tick } },
                Tab::Settings => rsx! { InstanceSettings { id: id.clone(), nav, tick } },
            }
        }
    }
}

/// How long a finished task's "done" line stays under the header.
pub const RESULT_SHOWN_MS: i64 = 8_000;

/// What the server is busy with, as one slim bar under the header: a running task (update, backup,
/// restore, install… - with its real progress and, on demand, its log), or a start / stop.
#[component]
fn Activity(id: String, tick: u64) -> Element {
    let state = use_state();
    let _ = tick;
    // hooks first, always in the same order (the branches below return early)
    let mut open = use_signal(|| false);
    let mut dismissed = use_signal(String::new);
    if let Some(t) = state.running_task_for(&id) {
        let tail: Vec<String> = if open() { t.log.iter().rev().take(80).rev().cloned().collect() } else { Vec::new() };
        let has_log = !t.log.is_empty();
        return rsx! {
            div { class: "activity glass",
                ActivityHead { title: t.title.clone(), message: t.message.clone(), value: t.progress,
                    if has_log {
                        button { class: "btn ghost xs", onclick: move |_| open.toggle(), if open() { "Hide details" } else { "Details" } }
                    }
                }
                if let Some(l) = t.login.clone() {
                    LoginCard { title: "Sign in to Hytale", url: l.url, code: l.code,
                        note: "Open the page, check that the code matches and approve with the Hytale account that owns the game. The login is saved, so this is a one-time step." }
                } else {
                    super::Progress { value: t.progress }
                }
                if !tail.is_empty() {
                    pre { class: "task-log",
                        for (i, l) in tail.into_iter().enumerate() { div { key: "{i}", Linkified { text: l } } }
                    }
                }
            }
        };
    }
    let Some(inst) = state.instance(&id) else { return rsx! {} };
    let (status, started, needs_auth) = state.with_runtime(&id, |r| (r.status, r.started_at, r.needs_auth));
    // the last task's result: "done" for a few seconds, a failure until it is dismissed
    let last = state.tasks.read().iter().find(|t| t.instance.as_deref() == Some(id.as_str())).cloned();
    if !matches!(status, Status::Starting | Status::Stopping)
        && let Some(t) = last
        && let Some(ended) = t.ended_at
        && dismissed() != t.id
    {
        let age = now_ms() - ended;
        let failed = t.status == crate::state::TaskStatus::Failed;
        if (failed && age < 30 * 60_000) || (!failed && age < RESULT_SHOWN_MS) {
            let tail: Vec<String> = if open() { t.log.iter().rev().take(80).rev().cloned().collect() } else { Vec::new() };
            let has_log = !t.log.is_empty();
            let tid = t.id.clone();
            return rsx! {
                div { class: if failed { "activity glass failed" } else { "activity glass done" },
                    div { class: "activity-head",
                        span { class: if failed { "result-icon bad" } else { "result-icon good" }, if failed { "!" } else { "✓" } }
                        b { class: "activity-title", "{t.title}" }
                        span { class: "activity-msg", title: "{t.message}", Linkified { text: t.message.clone() } }
                        if has_log {
                            button { class: "btn ghost xs", onclick: move |_| open.toggle(), if open() { "Hide details" } else { "Details" } }
                        }
                        button { class: "btn ghost xs", title: "Dismiss", onclick: move |_| dismissed.set(tid.clone()), "✕" }
                    }
                    if !tail.is_empty() {
                        pre { class: "task-log",
                            for (i, l) in tail.into_iter().enumerate() { div { key: "{i}", Linkified { text: l } } }
                        }
                    }
                }
            };
        }
    }
    match status {
        Status::Starting => {
            let elapsed = started.map(|t| (now_ms() - t).max(0) as f32).unwrap_or(0.0);
            let known = inst.last_start_ms > 0;
            // no history yet: a typical first start
            let est = if known { inst.last_start_ms as f32 } else if inst.game == Game::Hytale { 45_000.0 } else { 30_000.0 };
            let value = if elapsed < est { 0.92 * elapsed / est } else { 0.92 + 0.07 * (1.0 - (-(elapsed - est) / est).exp()) };
            let left = ((est - elapsed) / 1000.0).ceil();
            let message = if needs_auth {
                "Waiting for the Hytale sign-in…".to_string()
            } else if !known {
                "First start - this can take a minute.".to_string()
            } else if left >= 1.0 {
                format!("About {left:.0} s left (the last start took {:.0} s)", est / 1000.0)
            } else {
                "Taking a little longer than last time…".to_string()
            };
            rsx! {
                div { class: "activity glass",
                    ActivityHead { title: format!("Starting {}", inst.name), message, value: Some(value) }
                    div { class: "progress smooth", div { class: "bar", style: "width: {(value * 100.0).round()}%" } }
                }
            }
        }
        Status::Stopping => rsx! {
            div { class: "activity glass",
                ActivityHead { title: format!("Stopping {}", inst.name), message: "Saving the world and shutting down…", value: None }
                super::Progress { value: None }
            }
        },
        _ => rsx! {},
    }
}

#[component]
fn ActivityHead(title: String, message: String, value: Option<f32>, children: Element) -> Element {
    rsx! {
        div { class: "activity-head",
            span { class: "spinner" }
            b { class: "activity-title", "{title}" }
            span { class: "activity-msg", title: "{message}", Linkified { text: message.clone() } }
            if let Some(v) = value { span { class: "activity-pct", "{(v.clamp(0.0, 1.0) * 100.0).floor()}%" } }
            {children}
        }
    }
}

#[component]
fn Overview(id: String, tick: u64, tab: Signal<Tab>) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let Some(inst) = state.instance(&id) else { return rsx! {} };
    let (status, cpu, ram, players, uptime, hist, needs_auth, auth_url, auth_code, last_exit) = {
        let rt = state.runtimes.read();
        match rt.get(&id) {
            Some(r) => (
                r.status,
                r.cpu,
                r.ram_mb,
                r.players.iter().cloned().collect::<Vec<_>>(),
                r.started_at.map(|s| human_duration(now_ms() - s)),
                r.history.clone(),
                r.needs_auth,
                r.auth_url.clone(),
                r.auth_code.clone(),
                r.last_exit,
            ),
            None => (Status::Stopped, 0.0, 0, Vec::new(), None, Default::default(), false, None, None, None),
        }
    };
    let cpu_hist: Vec<f32> = hist.iter().map(|s| s.cpu).collect();
    let ram_hist: Vec<f32> = hist.iter().map(|s| s.ram_mb as f32).collect();
    let pl_hist: Vec<f32> = hist.iter().map(|s| s.players as f32).collect();
    let lan_addr = format!("{}:{}", local_ip(), inst.port);
    let public_addr = state.public_ip.read().clone().map(|ip| if ip.contains(':') { format!("[{ip}]:{}", inst.port) } else { format!("{ip}:{}", inst.port) });
    let has_account = crate::account::load(&state).is_some();
    let s_acc = state.clone();
    let (s1, s2, i1, i2) = (state.clone(), state.clone(), id.clone(), id.clone());
    let hytale = inst.game == Game::Hytale;
    let worlds = if hytale { instance::world_count(&state, &id) } else { crate::minecraft::world_count(&state, &id) };
    let mods = instance::list_mods(&state, &id).iter().filter(|m| m.enabled).count();
    let online_mode = if hytale { !inst.offline_auth } else { crate::minecraft::load_properties(&state, &id).get("online-mode") != Some("false") };
    let connect_hint = match inst.game {
        Game::Hytale => format!("Friends outside your network need UDP {} forwarded to this computer (Hytale uses QUIC, not TCP).", inst.port),
        Game::Minecraft => format!("Friends outside your network need TCP {} forwarded to this computer. In Minecraft: Multiplayer → Add Server → this address.", inst.port),
    };
    let mut tab = tab;

    rsx! {
        if hytale && needs_auth && status.is_active() {
            if let Some(url) = auth_url.clone() {
                LoginCard { title: "Sign this server in to Hytale", url, code: auth_code.clone().unwrap_or_default(),
                    note: "Hytale servers must be signed in before players can join. Open the page, check the code and approve with your Hytale account." }
                if !has_account {
                    Banner { kind: "info", icon: "key",
                        b { "Tired of codes? " }
                        "Sign in once in Settings and every server - this one included, from its next start - signs in by itself."
                        div { class: "banner-actions",
                            button { class: "btn sm primary", onclick: move |_| toast.result(crate::actions::sign_in_account(&s_acc), "Sign-in started - approve the code (Settings shows it too)"), "Sign in once for all servers" }
                        }
                    }
                }
            } else {
                Banner { kind: "warn", icon: "key",
                    b { "This server needs to sign in to Hytale before players can join. " }
                    span { class: "muted", "Starting a device sign-in… if no code appears in a few seconds, press the button." }
                    div { class: "banner-actions",
                        button { class: "btn sm primary", onclick: move |_| toast.result(process::start_login(&s1, &i1), "Sign-in started - the code appears here"), "Sign in (device code)" }
                    }
                }
            }
        } else if hytale && status.is_active() && !inst.offline_auth {
            div { class: "row end",
                button { class: "btn sm ghost", title: "Start a new Hytale device sign-in for this server (e.g. to use another account)",
                    onclick: move |_| toast.result(process::start_login(&s2, &i2), "Sign-in started - the code appears here"),
                    Icon { name: "key" } "Sign in again"
                }
            }
        }
        if status == Status::Crashed {
            Banner { kind: "error", icon: "alert",
                b { "The server crashed" }
                span { class: "muted", if let Some(c) = last_exit { " (exit code {c})" } ". The console shows the last lines it printed." }
                div { class: "banner-actions",
                    button { class: "btn sm", onclick: move |_| tab.set(Tab::Console), Icon { name: "terminal" } "Open console" }
                }
            }
        }
        div { class: "stats",
            Stat { icon: "cpu", label: "CPU", value: format!("{cpu:.1}%"), sub: "of the whole machine", Spark { values: cpu_hist, max: 100.0, class: "violet" } }
            Stat { icon: "ram", label: "RAM", value: if ram > 0 { format!("{:.2} GB", ram as f32 / 1024.0) } else { "—".to_string() }, sub: format!("of {} GB Max RAM", inst.max_memory_mb / 1024),
                Spark { values: ram_hist, max: inst.max_memory_mb as f32 * 1.15, class: "cyan" }
            }
            Stat { icon: "users", label: "Players", value: format!("{}", players.len()), sub: if players.is_empty() { "nobody online".to_string() } else { players.join(", ") },
                Spark { values: pl_hist, max: 0.0, class: "green" }
            }
            Stat { icon: "clock", label: "Uptime", value: uptime.unwrap_or_else(|| "—".into()), sub: status.label().to_string(),
                div { class: "foot-meter", Meter { value: if status == Status::Running { 1.0 } else if status.is_active() { 0.5 } else { 0.0 }, class: "green" } }
            }
        }
        div { class: "grid2 equal",
            div { class: "panel glass",
                PanelHead { title: "Connect", icon: Some("globe") }
                div { class: "addresses",
                    div { class: "address",
                        span { class: "address-label", Icon { name: "server" } "Local network" }
                        code { class: "address-value", "{lan_addr}" }
                        button { class: "btn sm", "data-copy": "{lan_addr}", "Copy" }
                    }
                    div { class: "address",
                        span { class: "address-label", Icon { name: "globe" } "Internet" }
                        code { class: "address-value", if let Some(p) = public_addr.clone() { "{p}" } else { "looking up…" } }
                        button { class: "btn sm", disabled: public_addr.is_none(), "data-copy": "{public_addr.clone().unwrap_or_default()}", "Copy" }
                    }
                }
                p { class: "muted small center connect-hint", "{connect_hint}" }
            }
            div { class: "panel glass",
                PanelHead { title: "At a glance", icon: Some("grid") }
                div { class: "glance",
                    button { class: "glance-tile", onclick: move |_| tab.set(Tab::Worlds),
                        Icon { name: "globe" } b { "{worlds}" } span { "Worlds" }
                    }
                    button { class: "glance-tile", onclick: move |_| tab.set(Tab::Mods),
                        Icon { name: "box" } b { "{mods}" } span { "Active mods" }
                    }
                    button { class: "glance-tile", onclick: move |_| tab.set(Tab::Players),
                        Icon { name: "shield" } b { "{inst.operators.len()}" } span { "Operators" }
                    }
                    button { class: "glance-tile", onclick: move |_| tab.set(if hytale { Tab::Settings } else { Tab::Properties }),
                        Icon { name: "key" } b { if online_mode { "Online" } else { "Offline" } } span { if hytale { "Auth mode" } else { "Online mode" } }
                    }
                }
            }
        }
    }
}

fn log_class(kind: LogKind) -> &'static str {
    match kind {
        LogKind::Out => "ln",
        LogKind::Err => "ln err",
        LogKind::System => "ln sys",
        LogKind::Input => "ln cmd",
    }
}

fn local_ip() -> String {
    crate::net::lan_ip().map(|ip| ip.to_string()).unwrap_or_else(|| "127.0.0.1".into())
}

#[component]
fn Console(id: String, tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let mut input = use_signal(String::new);
    let mut filter = use_signal(String::new);
    let (status, lines) = {
        let rt = state.runtimes.read();
        match rt.get(&id) {
            Some(r) => (r.status, r.log.iter().rev().take(600).cloned().collect::<Vec<_>>()),
            None => (Status::Stopped, Vec::new()),
        }
    };
    let f = filter().to_lowercase();
    let lines: Vec<_> = if f.is_empty() { lines } else { lines.into_iter().filter(|l| l.text.to_lowercase().contains(&f)).collect() };
    let running = status.is_active();
    let (s1, s2, i1, i2) = (state.clone(), state.clone(), id.clone(), id.clone());
    let mut send = move |text: String| {
        if text.trim().is_empty() {
            return;
        }
        match process::send_command(&s1, &i1, &text) {
            Ok(()) => input.set(String::new()),
            Err(e) => toast.err(format!("{e:#}")),
        }
    };
    let mut send2 = send.clone();
    let game = state.instance(&id).map(|i| i.game).unwrap_or_default();
    let quick: [&str; 4] = match game {
        Game::Hytale => ["/who", "/save", "/say Hello from the orchestrator!", "/help"],
        Game::Minecraft => ["list", "save-all", "say Hello from Hyve!", "help"],
    };
    let hint = match game {
        Game::Hytale => "Type a server command, e.g. /op add Steve or /say hi - Enter sends",
        Game::Minecraft => "Type a server command, e.g. op Steve or say hi - Enter sends",
    };

    rsx! {
        div { class: "panel glass console",
            div { class: "console-bar",
                input { class: "input grow", placeholder: "Filter output…", value: "{filter}", oninput: move |e| filter.set(e.value()) }
                for q in quick {
                    button { key: "{q}", class: "btn sm ghost", disabled: !running,
                        onclick: {
                            let (s, i) = (s2.clone(), i2.clone());
                            move |_| toast.result(process::send_command(&s, &i, q), "")
                        },
                        "{q.split(' ').next().unwrap_or(q)}"
                    }
                }
            }
            // column-reverse keeps the view pinned to the newest line
            pre { class: "log",
                for l in lines {
                    div { key: "{l.seq}", class: log_class(l.kind), Linkified { text: l.text.clone() } }
                }
            }
            div { class: "console-input",
                span { class: "prompt", ">" }
                input { class: "input grow mono", disabled: !running,
                    placeholder: if running { hint } else { "Start the server to use its console" },
                    value: "{input}",
                    oninput: move |e| input.set(e.value()),
                    onkeydown: move |e: KeyboardEvent| if e.key() == Key::Enter { send(input()) },
                }
                button { class: "btn primary", disabled: !running, onclick: move |_| send2(input()), "Send" }
            }
        }
    }
}

#[component]
fn Worlds(id: String, tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let mut name = use_signal(String::new);
    let mut seed = use_signal(String::new);
    let worlds = instance::list_worlds(&state, &id);
    let stopped = !state.status(&id).is_active();
    let (s1, i1) = (state.clone(), id.clone());

    rsx! {
        div { class: "grid2 wide-left",
            div { class: "panel glass",
                h3 { "Worlds" }
                p { class: "muted small", "Every folder in universe/worlds is a world the server loads. Each runs on its own thread." }
                if worlds.is_empty() {
                    p { class: "muted", "No worlds yet - the server creates its default world on the first start, or create one with a seed." }
                }
                table { class: "table",
                    thead { tr { th { "Name" } th { "Seed" } th { "PvP" } th { "Size" } th {} } }
                    tbody {
                        for w in worlds {
                            {
                                let (s2, s3, i2, i3, n2, n3) = (state.clone(), state.clone(), id.clone(), id.clone(), w.name.clone(), w.name.clone());
                                let seed_text = w.seed.map(|s| s.to_string()).unwrap_or_else(|| "—".into());
                                let pvp = w.pvp.unwrap_or(false);
                                rsx! {
                                    tr { key: "{w.name}",
                                        td { b { "{w.name}" } if w.pending { span { class: "pill busy sm", "generated on next start" } } }
                                        td { class: "mono", "{seed_text}" }
                                        td {
                                            label { class: "switch", title: if stopped { "" } else { "Stop the server to change" },
                                                input { r#type: "checkbox", checked: pvp, disabled: !stopped || w.pvp.is_none(),
                                                    onchange: move |e| toast.result(instance::set_world_pvp(&s2, &i2, &n2, e.checked()), "")
                                                }
                                                span { class: "slider" }
                                            }
                                        }
                                        td { "{human_bytes(w.size)}" }
                                        td { class: "right",
                                            ConfirmButton { label: "Delete", confirm: "Delete this world for good?", class: "sm ghost danger-text", disabled: !stopped,
                                                onconfirm: move |_| toast.result(instance::delete_world(&s3, &i3, &n3), "World deleted")
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "panel glass",
                h3 { "Generate a world" }
                label { class: "field", span { "Name" }
                    input { class: "input", placeholder: "e.g. survival, creative_2", value: "{name}", oninput: move |e| name.set(e.value()) }
                }
                label { class: "field", span { "Seed" }
                    div { class: "row",
                        input { class: "input grow mono", placeholder: "blank = random; numbers or words", value: "{seed}", oninput: move |e| seed.set(e.value()) }
                        button { class: "btn ghost", onclick: move |_| seed.set(instance::random_seed().to_string()), "🎲" }
                    }
                }
                button { class: "btn primary block",
                    onclick: move |_| match instance::create_world(&s1, &i1, &name(), instance::parse_seed(&seed())) {
                        Ok(s) => { toast.ok(format!("World {} created with seed {s} - it is generated on the next start", name())); name.set(String::new()); seed.set(String::new()); }
                        Err(e) => toast.err(format!("{e:#}")),
                    },
                    Icon { name: "plus" } "Create world"
                }
                p { class: "muted small", "Words are turned into a number the same way every time, so \"hello\" is always the same world." }
            }
        }
    }
}

#[component]
fn Players(id: String, tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let mut name = use_signal(String::new);
    let Some(inst) = state.instance(&id) else { return rsx! {} };
    let online: Vec<String> = state.runtimes.read().get(&id).map(|r| r.players.iter().cloned().collect()).unwrap_or_default();
    let running = state.status(&id).is_active();
    let (s1, i1) = (state.clone(), id.clone());

    rsx! {
        div { class: "grid2",
            div { class: "panel glass",
                h3 { "Online now ({online.len()})" }
                if !running { p { class: "muted", "The server is not running." } }
                else if online.is_empty() { p { class: "muted", "Nobody is online. Players are read from the console as they join and leave." } }
                ul { class: "list",
                    for p in online {
                        {
                            let is_op = inst.operators.iter().any(|o| o.eq_ignore_ascii_case(&p));
                            let (s2, i2, p2) = (state.clone(), id.clone(), p.clone());
                            let (s3, i3, p3) = (state.clone(), id.clone(), p.clone());
                            rsx! {
                                li { key: "{p}",
                                    span { class: "avatar", "{p.chars().next().unwrap_or('?')}" }
                                    b { class: "grow", "{p}" }
                                    if is_op { span { class: "pill running sm", "OP" } }
                                    if !is_op {
                                        button { class: "btn sm", onclick: move |_| toast.result(process::set_operator(&s2, &i2, &p2, true), "Operator added"), Icon { name: "shield" } "Make OP" }
                                    }
                                    ConfirmButton { label: "Kick", confirm: "Kick?", class: "sm ghost", disabled: false,
                                        onconfirm: move |_| toast.result(process::send_command(&s3, &i3, &format!("kick {p3}")), "")
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "panel glass",
                h3 { "Operators" }
                p { class: "muted small",
                    if inst.game == Game::Hytale {
                        "Operators can use admin commands in game. Changes go through the server console (/op add, /op remove), so the server must be running. Use a UUID for players who are offline."
                    } else {
                        "Operators can use admin commands in game. Changes go through the server console (op, deop), so the server must be running. The server keeps them in ops.json."
                    }
                }
                div { class: "row",
                    input { class: "input grow", placeholder: "Player name or UUID", value: "{name}", oninput: move |e| name.set(e.value()), disabled: !running }
                    button { class: "btn primary", disabled: !running,
                        onclick: move |_| match process::set_operator(&s1, &i1, &name(), true) {
                            Ok(()) => { toast.ok(format!("{} is now an operator", name())); name.set(String::new()); }
                            Err(e) => toast.err(format!("{e:#}")),
                        },
                        Icon { name: "shield" } "Make OP"
                    }
                }
                ul { class: "list",
                    if inst.operators.is_empty() { li { class: "muted", "No operators set from here yet." } }
                    for op in inst.operators.clone() {
                        {
                            let (s2, i2, o2) = (state.clone(), id.clone(), op.clone());
                            rsx! {
                                li { key: "{op}",
                                    span { class: "avatar op", Icon { name: "shield" } }
                                    b { class: "grow", "{op}" }
                                    button { class: "btn sm ghost", disabled: !running, onclick: move |_| toast.result(process::set_operator(&s2, &i2, &o2, false), "Operator removed"), "Remove" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Mods(id: String, tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let mods = instance::list_mods(&state, &id);
    let running = state.status(&id).is_active();
    let desktop = state.mode == Mode::Desktop;
    let mods_dir = state.paths.server_dir(&id).join("mods");
    let Some(inst) = state.instance(&id) else { return rsx! {} };
    let mc = inst.game == Game::Minecraft;
    let empty_text = if mc {
        format!("No mods yet. Get {} mods for Minecraft {} (Modrinth, CurseForge) and drop them above.", inst.loader.label(), inst.version)
    } else {
        "No mods yet. Find Hytale mods on CurseForge and drop them above.".to_string()
    };
    if mc && !inst.loader.has_mods() {
        return rsx! {
            Empty { icon: "box", title: "Vanilla servers don't load mods",
                text: "Switch this server to Fabric, Quilt, Forge or NeoForge in Settings → Server software (worlds are kept, a backup is made first). Data packs go into the world's datapacks folder."
            }
        };
    }

    rsx! {
        if mc { Banner { kind: "info", icon: "info", "Mods must be made for {inst.loader.label()} and Minecraft {inst.version}. Most also need to be installed on every player's game." } }
        div { class: "dropzone glass", "data-dropzone": "mods", "data-instance": "{id}",
            Icon { name: "upload" }
            div {
                b { "Drop .jar / .zip mods here" }
                p { class: "muted small", "or " label { class: "link", "choose files" input { r#type: "file", multiple: true, accept: ".jar,.zip", "data-upload": "mods", "data-instance": "{id}", hidden: true } } " · they go into this instance's mods folder" }
            }
            div { class: "drop-status", id: "drop-status-{id}" }
        }
        if running { Banner { kind: "info", icon: "info", "Mod changes apply when the server restarts." } }
        div { class: "panel glass",
            div { class: "panel-head",
                h3 { "Installed mods ({mods.len()})" }
                if desktop {
                    button { class: "btn sm ghost", onclick: move |_| { let _ = open::that_detached(&mods_dir); }, Icon { name: "folder" } "Open folder" }
                }
            }
            if mods.is_empty() { p { class: "muted", "{empty_text}" } }
            table { class: "table",
                tbody {
                    for m in mods {
                        {
                            let (s1, s2, i1, i2, f1, f2) = (state.clone(), state.clone(), id.clone(), id.clone(), m.file.clone(), m.file.clone());
                            rsx! {
                                tr { key: "{m.file}", class: if m.enabled { "" } else { "dim" },
                                    td { Icon { name: "box" } " " b { "{m.name}" } }
                                    td { class: "muted", "{human_bytes(m.size)}" }
                                    td {
                                        label { class: "switch",
                                            input { r#type: "checkbox", checked: m.enabled, onchange: move |_| toast.result(instance::toggle_mod(&s1, &i1, &f1), "") }
                                            span { class: "slider" }
                                        }
                                    }
                                    td { class: "right",
                                        ConfirmButton { label: "Remove", confirm: "Delete this mod?", class: "sm ghost danger-text", disabled: false,
                                            onconfirm: move |_| toast.result(instance::delete_mod(&s2, &i2, &f2), "Mod removed")
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn Backups(id: String, tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let mut label = use_signal(String::new);
    let list = backup::list(&state, &id);
    let has_backups = !list.is_empty();
    let running = state.status(&id).is_active();
    let busy = state.running_task_for(&id).is_some();
    let desktop = state.mode == Mode::Desktop;
    let dir = state.paths.backup_dir(&id);
    let (s1, i1) = (state.clone(), id.clone());
    let backup_text = match state.instance(&id).map(|i| i.game).unwrap_or_default() {
        Game::Hytale => "Packs universe/ (all worlds and player data), mods/ and the server's config, permissions, whitelist and bans into one zip. Updates and restores make one automatically first.",
        Game::Minecraft => "Packs every world folder, mods/, config/, server.properties and the player lists (ops, whitelist, bans) into one zip. Updates and restores make one automatically first.",
    };

    let import_text = match state.instance(&id).map(|i| i.game).unwrap_or_default() {
        Game::Hytale => "a Hyve backup or a zipped server folder (its universe/ and mods/ are kept). It's added to the list below; Restore puts it in place.",
        Game::Minecraft => "a Hyve backup, a zipped server folder or a single world folder. It's added to the list below; Restore puts it in place.",
    };

    rsx! {
        div { class: "panel glass",
            h3 { "Back up world + mods" }
            p { class: "muted small", "{backup_text}" }
            div { class: "row",
                input { class: "input grow", placeholder: "Label (optional), e.g. before the castle", value: "{label}", oninput: move |e| label.set(e.value()) }
                button { class: "btn primary", disabled: busy,
                    onclick: move |_| { toast.result(actions::backup_now(&s1, &i1, label()), "Backup started"); label.set(String::new()); },
                    Icon { name: "archive" } "Back up now"
                }
                if desktop { button { class: "btn ghost", onclick: move |_| { let _ = std::fs::create_dir_all(&dir); let _ = open::that_detached(&dir); }, Icon { name: "folder" } "Folder" } }
            }
            if running { p { class: "muted small", "The server is running: it is asked to save first. For a guaranteed-consistent copy, stop it before backing up." } }
        }
        div { class: "dropzone glass", "data-dropzone": "backup", "data-instance": "{id}",
            Icon { name: "upload" }
            div {
                b { "Import a backup: drop a .zip here" }
                p { class: "muted small", "or " label { class: "link", "choose a file" input { r#type: "file", accept: ".zip", "data-upload": "backup", "data-instance": "{id}", hidden: true } }
                    " · {import_text}" }
            }
            div { class: "drop-status", id: "backup-status-{id}" }
        }
        div { class: "panel glass",
            h3 { "Backups ({list.len()})" }
            if list.is_empty() { p { class: "muted", "No backups yet." } }
            table { class: "table backups",
                tbody {
                    for b in list {
                        BackupRow { key: "{b.file}", id: id.clone(), file: b.file.clone(), label: b.label.clone(), created: b.created, size: b.size, can_restore: !running && !busy }
                    }
                }
            }
            if running && has_backups { p { class: "muted small", "Stop the server to restore a backup." } }
        }
    }
}

/// One backup: Restore (only while it can run) and a small delete; a confirmation replaces both.
#[component]
fn BackupRow(id: String, file: String, label: String, created: i64, size: u64, can_restore: bool) -> Element {
    let state = use_state();
    let toast = use_toast();
    // None, or Some(true) = asking to restore, Some(false) = asking to delete
    let mut asking = use_signal(|| None::<bool>);
    let when = crate::state::fmt_time(created);
    let (s1, s2, i1, i2, f1, f2) = (state.clone(), state.clone(), id.clone(), id, file.clone(), file.clone());
    rsx! {
        tr {
            td { title: "{file}", b { "{when}" } if !label.is_empty() { span { class: "pill sm", "{label}" } } }
            td { class: "muted nowrap", "{human_bytes(size)}" }
            td { class: "right nowrap",
                match asking() {
                    Some(restore) => rsx! {
                        span { class: "confirm",
                            span { class: "confirm-q", if restore { "Replace the current world + mods?" } else { "Delete this backup?" } }
                            button { class: "btn danger sm",
                                onclick: move |_| {
                                    asking.set(None);
                                    if restore {
                                        toast.result(actions::restore(&s1, &i1, f1.clone()), "Restore started");
                                    } else {
                                        toast.result(backup::delete(&s2, &i2, &f2), "Backup deleted");
                                    }
                                },
                                "Yes"
                            }
                            button { class: "btn ghost sm", onclick: move |_| asking.set(None), "No" }
                        }
                    },
                    None => rsx! {
                        if can_restore { button { class: "btn sm", onclick: move |_| asking.set(Some(true)), Icon { name: "restart" } "Restore" } }
                        button { class: "btn sm ghost icon-only", title: "Delete this backup", onclick: move |_| asking.set(Some(false)), Icon { name: "trash" } }
                    },
                }
            }
        }
    }
}

#[component]
fn InstanceSettings(id: String, nav: Signal<Page>, tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    // every hook before any early return (Dioxus needs them in the same order on every render)
    let loaded = state.instance(&id);
    // the form edits a copy; Save writes it back
    let mut form = use_signal(|| loaded.clone().unwrap_or_default());
    let mut del_backups = use_signal(|| false);
    let mut new_version = use_signal(|| loaded.as_ref().map(|i| i.version.clone()).unwrap_or_default());
    // the Javas on this computer, looked up once per visit (on the main runtime: it runs `java -version`)
    let mut javas = use_signal(|| None::<Vec<crate::java::FoundJava>>);
    let s_java = state.clone();
    use_hook(move || {
        let st = s_java.clone();
        let h = st.rt.spawn({
            let st = st.clone();
            async move { crate::java::list_all(&st).await }
        });
        spawn(async move { javas.set(Some(h.await.unwrap_or_default())) });
    });
    let mut custom_java = use_signal(|| false);
    let Some(inst) = loaded else { return rsx! {} };
    let versions = crate::versions::list(&state);
    let running = state.status(&id).is_active();
    let f = form();
    let (s1, s2, s3, i1, i2, i3) = (state.clone(), state.clone(), state.clone(), id.clone(), id.clone(), id.clone());
    let desktop = state.mode == Mode::Desktop;
    let dir = state.paths.server_dir(&id);
    let mems = [1024u32, 2048, 3072, 4096, 6144, 8192, 12288, 16384, 24576, 32768];
    let hytale = inst.game == Game::Hytale;
    let shared = instance::port_shared_with(&state, &id, inst.game, f.port).join(", ");
    let tuning_note = {
        let cores = crate::sizing::cores();
        let java = if hytale { 25 } else { inst.java_major.max(8) };
        let own_gc = crate::process::split_args(&f.jvm_args).iter().any(|a| a.starts_with("-XX:+Use") && a.ends_with("GC"));
        if own_gc {
            "Your JVM arguments choose the collector; Hyve only fixes the heap and adds safe extras.".to_string()
        } else {
            format!("{cores} cores: {}. Keeps the server within Max RAM.", crate::sizing::collector(inst.game, cores, f.max_memory_mb, java).describe())
        }
    };
    let need_java = if hytale { crate::java::REQUIRED_MAJOR } else { inst.java_major.max(8) };
    let found = javas().unwrap_or_default();
    let java_path = f.java_path.trim().to_string();
    let known = java_path.is_empty() || found.iter().any(|j| j.path == java_path);
    // a path typed by hand (or one not found any more) shows the path box
    let show_custom = custom_java() || (!known && javas().is_some()) || (!java_path.is_empty() && javas().is_none());
    let java_auto = if hytale {
        "Automatic - the Java 25 from Hyve's Settings".to_string()
    } else if inst.java_major > 0 {
        format!("Automatic - Java {}, installed by Hyve if missing", inst.java_major)
    } else {
        "Automatic".to_string()
    };
    let java_note = found.iter().find(|j| j.path == java_path).map(|j| j.path.clone());

    let budget = if f.auto_tune && f.max_memory_mb > 0 {
        let (heap, _) = crate::sizing::heap_in_budget(f.max_memory_mb);
        format!("The whole server stays within Max RAM: {:.1} GB for the game, the rest for Java itself.", heap as f64 / 1024.0)
    } else {
        "Max RAM is the Java heap; Java itself needs roughly 15-20 % more on top.".to_string()
    };
    let dirty = editable(&f) != editable(&inst);

    rsx! {
        div { class: "settings-grid",
                div { class: "panel glass form",
                    h3 { "Server" }
                    div { class: "row name-port",
                        label { class: "field", span { "Name" } input { class: "input", value: "{f.name}", oninput: move |e| form.write().name = e.value() } }
                        label { class: "field", span { "{inst.game.protocol()} port" }
                            input { class: "input", r#type: "number", min: "1", max: "65535", value: "{f.port}", oninput: move |e| if let Ok(p) = e.value().parse() { form.write().port = p } }
                        }
                    }
                    if !shared.is_empty() {
                        small { class: "field-note", "Port also set for {shared} - fine, but only one of them can run at a time." }
                    }
                    div { class: "row",
                        label { class: "field", span { "Min RAM" }
                            select { class: "input", onchange: move |e| if let Ok(v) = e.value().parse() { form.write().min_memory_mb = v },
                                for m in mems { option { key: "{m}", value: "{m}", selected: m == f.min_memory_mb, "{m / 1024} GB" } }
                            }
                        }
                        label { class: "field", span { "Max RAM" }
                            select { class: "input", onchange: move |e| if let Ok(v) = e.value().parse() { form.write().max_memory_mb = v },
                                for m in mems { option { key: "{m}", value: "{m}", selected: m == f.max_memory_mb, "{m / 1024} GB" } }
                            }
                        }
                    }
                    small { class: "field-note", "{budget}" }
                    if hytale {
                        div { class: "row bottom",
                            label { class: "field", span { "Update channel" }
                                select { class: "input", onchange: move |e| form.write().patchline = e.value(),
                                    for p in crate::versions::PATCHLINES { option { key: "{p}", value: "{p}", selected: f.patchline == p, "{p}" } }
                                }
                            }
                            Check { label: "Restart after a crash", checked: f.auto_restart, onchange: move |v| form.write().auto_restart = v }
                        }
                    } else {
                        Check { label: "Restart automatically after a crash", checked: f.auto_restart, onchange: move |v| form.write().auto_restart = v }
                    }
                }
                div { class: "panel glass form",
                    h3 { "Launch options" }
                    div { class: "checks2",
                        if hytale {
                            Check { label: "Offline auth (LAN tests)", checked: f.offline_auth, onchange: move |v| form.write().offline_auth = v }
                            Check { label: "AOT cache (faster starts)", checked: f.use_aot, onchange: move |v| form.write().use_aot = v }
                            Check { label: "No Sentry crash reports", checked: f.disable_sentry, onchange: move |v| form.write().disable_sentry = v }
                        }
                        Check { label: "Tune Java to this computer", checked: f.auto_tune, onchange: move |v| form.write().auto_tune = v }
                    }
                    if f.auto_tune {
                        small { class: "field-note", "{tuning_note}" }
                    }
                    div { class: "row",
                        label { class: "field", span { "Extra JVM arguments" } input { class: "input mono", placeholder: "-XX:+UseG1GC", value: "{f.jvm_args}", oninput: move |e| form.write().jvm_args = e.value() } }
                        label { class: "field", span { "Extra server arguments" }
                            input { class: "input mono", placeholder: if hytale { "--backup" } else { "--forceUpgrade" }, value: "{f.server_args}", oninput: move |e| form.write().server_args = e.value() }
                        }
                    }
                    label { class: "field java-pick", span { "Java" }
                        select { class: "input",
                            onchange: move |e| {
                                let v = e.value();
                                if v == "custom" { custom_java.set(true); } else { custom_java.set(false); form.write().java_path = v; }
                            },
                            option { value: "", selected: java_path.is_empty() && !show_custom, "{java_auto}" }
                            if javas().is_none() { option { disabled: true, "Looking for Java on this computer…" } }
                            for j in found.iter() {
                                option { key: "{j.path}", value: "{j.path}", selected: j.path == java_path && !show_custom,
                                    if j.source.is_empty() { "Java {j.major}" } else { "Java {j.major} · {j.source}" }
                                    if j.major < need_java { " (too old)" }
                                }
                            }
                            option { value: "custom", selected: show_custom, "Another Java (path)…" }
                        }
                        if show_custom {
                            input { class: "input mono", placeholder: if cfg!(windows) { "C:\\…\\bin\\java.exe" } else { "/usr/lib/jvm/…/bin/java" }, value: "{f.java_path}", oninput: move |e| form.write().java_path = e.value() }
                        } else if let Some(p) = java_note {
                            small { class: "field-note mono ellipsis", title: "{p}", "{p}" }
                        }
                    }
                }
                div { class: "settings-cell",
                    if !hytale { super::minecraft::McSoftware { id: id.clone(), tick } }
                    if hytale { div { class: "panel glass form",
                        h3 { "Server version" }
                        div { class: "row nowrap",
                            select { class: "input grow", onchange: move |e| new_version.set(e.value()),
                                for v in versions {
                                    option { key: "{v.version}", value: "{v.version}", selected: v.version == new_version(), "{v.version} ({v.patchline})" }
                                }
                            }
                            button { class: "btn", disabled: new_version() == inst.version,
                                onclick: move |_| toast.result(actions::change_version(&s2, &i2, &new_version()), "Switching version - progress above"),
                                "Switch"
                            }
                        }
                        small { class: "field-note", "Any cached version, newer or older. A backup is made first; a running server is restarted." }
                    } }
                }
                div { class: "settings-cell",
                    div { class: if dirty { "panel glass save-bar sticky dirty" } else { "panel glass save-bar sticky" },
                        p { class: "muted small grow",
                            if dirty { "Unsaved changes." } else if running { "Changes apply at the next start." } else { "All changes saved." }
                        }
                        if desktop { button { class: "btn ghost", onclick: move |_| { let _ = open::that_detached(&dir); }, Icon { name: "folder" } "Open server folder" } }
                        if dirty { button { class: "btn ghost", onclick: move |_| { form.set(inst.clone()); custom_java.set(false); }, "Discard" } }
                        button { class: "btn primary", disabled: !dirty,
                            onclick: move |_| {
                                let mut f = form();
                                let r = (|| {
                                    f.name = instance::validate_name(&f.name)?;
                                    if f.port == 0 { anyhow::bail!("pick a port between 1 and 65535"); }
                                    if f.min_memory_mb > f.max_memory_mb { f.min_memory_mb = f.max_memory_mb; }
                                    s1.update_instance(&i1, |i| {
                                        i.name = f.name.clone(); i.port = f.port; i.min_memory_mb = f.min_memory_mb; i.max_memory_mb = f.max_memory_mb;
                                        i.patchline = f.patchline.clone(); i.offline_auth = f.offline_auth; i.use_aot = f.use_aot;
                                        i.disable_sentry = f.disable_sentry; i.auto_restart = f.auto_restart; i.auto_tune = f.auto_tune; i.jvm_args = f.jvm_args.clone(); i.server_args = f.server_args.clone();
                                        i.java_path = f.java_path.trim().to_string();
                                    })
                                })();
                                if r.is_ok() && let Some(saved) = s1.instance(&i1) { form.set(saved); }
                                toast.result(r, if running { "Saved - restart the server to apply" } else { "Saved" });
                            },
                            "Save changes"
                        }
                    }
                    div { class: "panel glass danger-zone danger-card",
                        div { class: "row between",
                            h3 { class: "grow", "Delete server" }
                            Check { label: "Also its backups", checked: del_backups(), onchange: move |v| del_backups.set(v) }
                            ConfirmButton { label: "Delete", confirm: "Delete everything of this server?", class: "danger sm", disabled: running,
                                onconfirm: move |_| match instance::delete(&s3, &i3, del_backups()) {
                                    Ok(()) => { toast.ok("Instance deleted"); nav.set(Page::Dashboard); }
                                    Err(e) => toast.err(format!("{e:#}")),
                                }
                            }
                        }
                        p { class: "muted small", if running { "Stop the server first. " } "Deletes worlds, mods and configs; backups stay unless ticked." }
                    }
                }
        }
    }
}

/// The fields the Settings form edits (other fields change under it: version, software, start command).
fn editable(i: &crate::state::InstanceConfig) -> impl PartialEq + use<> {
    (
        (i.name.trim().to_string(), i.port, i.min_memory_mb, i.max_memory_mb, i.patchline.clone(), i.offline_auth),
        (i.use_aot, i.disable_sentry, i.auto_restart, i.auto_tune, i.jvm_args.clone(), i.server_args.clone(), i.java_path.trim().to_string()),
    )
}

#[component]
pub fn Check(label: String, checked: bool, onchange: EventHandler<bool>) -> Element {
    rsx! {
        label { class: "check",
            input { r#type: "checkbox", checked, onchange: move |e| onchange.call(e.checked()) }
            span { "{label}" }
        }
    }
}
