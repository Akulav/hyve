//! Settings (Java, web UI access, updates, console patterns) and About (version, updates, credits).

use dioxus::prelude::*;

use super::instance::Check;
use super::{Banner, ConfirmButton, Icon, Linkified, PageHeader, PanelHead, TaskCard, run_job, use_state, use_toast};
use crate::state::{Mode, VERSION, fmt_time};

#[derive(Clone, Copy, PartialEq)]
enum SettingsTab {
    Account,
    Java,
    Web,
    Updates,
    Advanced,
}

const SETTINGS_TABS: [(SettingsTab, &str, &str); 5] = [
    (SettingsTab::Account, "Account", "key"),
    (SettingsTab::Java, "Java", "box"),
    (SettingsTab::Web, "Web access", "link"),
    (SettingsTab::Updates, "Updates", "download"),
    (SettingsTab::Advanced, "Advanced", "sliders"),
];

/// Settings in tabs, so each part fits on one screen; one Save button for everything the form holds.
#[component]
pub fn SettingsPage(tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let saved = state.settings.read().clone();
    let mut form = use_signal(move || saved.clone());
    let mut tab = use_signal(|| SettingsTab::Account);
    let current = tab();
    let java = state.java.read().clone();
    let urls = state.urls.read().clone();
    let f = form();
    let (s1, s2, s4) = (state.clone(), state.clone(), state.clone());
    let desktop = state.mode == Mode::Desktop;
    let data = state.paths.root.clone();
    let form_tab = matches!(current, SettingsTab::Java | SettingsTab::Web | SettingsTab::Updates | SettingsTab::Advanced);

    rsx! {
        div { class: "page narrow",
            PageHeader { title: "Settings", subtitle: "Your Hytale account, Java, web access and updates." }
            nav { class: "tabs",
                for (t, label, icon) in SETTINGS_TABS {
                    button { key: "{label}", class: if current == t { "tab active" } else { "tab" }, title: "{label}", onclick: move |_| tab.set(t),
                        Icon { name: icon } span { class: "tab-label", "{label}" }
                    }
                }
            }
            match current {
                SettingsTab::Account => rsx! { AccountPanel { tick } },
                SettingsTab::Java => rsx! {
                    div { class: "panel glass",
                        h3 { "Java" }
                        p { class: "muted small", "Hytale servers need Java 25. Hyve uses, in order: the path below, its own Temurin copy, JAVA_HOME, then java on the PATH." }
                        if java.major > 0 {
                            div { class: "kv",
                                span { "Found" } b { class: "mono small", "{java.path}" }
                                span { "Version" } b { "{java.version}" }
                            }
                        }
                        if !java.error.is_empty() { Banner { kind: "warn", icon: "alert", "{java.error}" } }
                        label { class: "field", span { "Java path (blank = automatic)" }
                            input { class: "input mono", placeholder: "C:\\Program Files\\Eclipse Adoptium\\jdk-25\\bin\\java.exe", value: "{f.java_path}", oninput: move |e| form.write().java_path = e.value() }
                        }
                        div { class: "row",
                            button { class: "btn", onclick: move |_| {
                                let p = form().java_path.clone();
                                s1.settings.write().java_path = p;
                                let _ = s1.save_settings();
                                run_job(&s1, toast, |st| async move {
                                    let j = crate::java::detect(&st).await;
                                    if j.error.is_empty() { Ok(format!("Java {} found", j.major)) } else { Err(anyhow::anyhow!(j.error)) }
                                });
                            }, Icon { name: "refresh" } "Save & detect" }
                            button { class: "btn primary", onclick: move |_| { crate::actions::install_java(&s2); toast.ok("Installing Java 25 - see Tasks"); }, Icon { name: "download" } "Install Java 25 (Temurin)" }
                        }
                    }
                },
                SettingsTab::Web => rsx! {
                    div { class: "panel glass",
                        h3 { "Web UI" }
                        p { class: "muted small", "This interface, in any browser that signs in with the password below." }
                        ul { class: "list links compact",
                            for u in urls { li { key: "{u}", Icon { name: "link" } Linkified { text: u.clone() } } }
                        }
                        div { class: "inline-fields",
                            label { class: "field port", span { "Port (after a restart)" }
                                input { class: "input", r#type: "number", value: "{f.web_port}", oninput: move |e| if let Ok(p) = e.value().parse() { form.write().web_port = p } }
                            }
                            Check { label: "Desktop mode: allow other computers on the network (after a restart)", checked: f.lan_access, onchange: move |v| form.write().lan_access = v }
                        }
                    }
                    PasswordPanel { tick }
                },
                SettingsTab::Updates => rsx! {
                    div { class: "panel glass",
                        h3 { "Updates" }
                        Check { label: "Check GitHub for new Hyve versions (at start and every 6 hours)", checked: f.check_updates, onchange: move |v| form.write().check_updates = v }
                        p { class: "muted small", "Check now, see what is new and install from About. Servers are stopped cleanly before an update installs." }
                    }
                },
                SettingsTab::Advanced => rsx! {
                    div { class: "panel glass",
                        h3 { "Player detection" }
                        p { class: "muted small", "Players online are read from the server console. If your Hytale version words it differently, set your own regular expressions (group 1 = player name). Blank = built-in patterns." }
                        label { class: "field", span { "Join pattern" } input { class: "input mono", placeholder: "e.g. Adding player '([^']+)'", value: "{f.join_pattern}", oninput: move |e| form.write().join_pattern = e.value() } }
                        label { class: "field", span { "Leave pattern" } input { class: "input mono", placeholder: "e.g. Removing player '([^']+)'", value: "{f.leave_pattern}", oninput: move |e| form.write().leave_pattern = e.value() } }
                    }
                    div { class: "panel glass",
                        h3 { "Data folder" }
                        p { class: "mono small", "{data.display()}" }
                        p { class: "muted small", "Instances, server versions, backups, Java and logs. Start with --data-dir <path> to use another folder." }
                        if desktop { div { class: "row", button { class: "btn ghost", onclick: move |_| { let _ = open::that_detached(&data); }, Icon { name: "folder" } "Open" } } }
                    }
                },
            }
            if form_tab {
                div { class: "row end",
                    button { class: "btn primary", onclick: move |_| {
                        let f = form();
                        for p in [&f.join_pattern, &f.leave_pattern] {
                            if !p.trim().is_empty() && let Err(e) = regex::Regex::new(p) {
                                toast.err(format!("invalid pattern: {e}"));
                                return;
                            }
                        }
                        if f.web_port == 0 { toast.err("pick a web port between 1 and 65535"); return; }
                        {
                            let mut s = s4.settings.write();
                            s.java_path = f.java_path.clone();
                            s.web_port = f.web_port;
                            s.lan_access = f.lan_access;
                            s.check_updates = f.check_updates;
                            s.join_pattern = f.join_pattern.clone();
                            s.leave_pattern = f.leave_pattern.clone();
                        }
                        toast.result(s4.save_settings(), "Settings saved");
                        s4.notify();
                    }, "Save settings" }
                }
            }
        }
    }
}

/// The Hytale account every server signs in with: sign in once, then servers start without prompts.
#[component]
pub fn AccountPanel(tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let account = crate::account::load(&state);
    let task = state.tasks.read().iter().find(|t| t.title.starts_with("Sign in to Hytale (all servers)") && t.status == crate::state::TaskStatus::Running).cloned();
    let (s1, s2, s3) = (state.clone(), state.clone(), state.clone());
    let name = account.as_ref().map(|a| a.profile_name()).unwrap_or_default();
    let initial = name.chars().next().unwrap_or('?').to_string();
    let (signed, refreshed) = account.as_ref().map(|a| (fmt_time(a.signed_in_at), fmt_time(a.refreshed_at))).unwrap_or_default();
    rsx! {
        div { class: "panel glass account",
            PanelHead { title: "Hytale account", icon: Some("key"),
                desc: "Sign in once and every server starts already signed in - no code each time you start one. Uses Hytale's official server token flow; the login refreshes itself and only needs renewing after 30 days without Hyve running." }
            if let Some(t) = task {
                TaskCard { task: t, expanded: false }
            } else if let Some(a) = account {
                div { class: "account-state",
                    div { class: "account-avatar", "{initial}" }
                    div { class: "grow",
                        b { "{name}" }
                        div { class: "muted small", "Signed in {signed} · token refreshed {refreshed}" }
                    }
                    span { class: "pill running", "Servers sign in automatically" }
                }
                if a.profiles.len() > 1 {
                    label { class: "field", span { "Servers run as" }
                        select { class: "input", onchange: move |e| toast.result(crate::account::select_profile(&s1, &e.value()), "Profile saved"),
                            for p in a.profiles.clone() { option { key: "{p.uuid}", value: "{p.uuid}", selected: p.uuid == a.profile, "{p.username}" } }
                        }
                    }
                }
                div { class: "row end",
                    ConfirmButton { label: "Sign out", confirm: "Servers will ask to sign in again. Sign out?", class: "ghost", disabled: false,
                        onconfirm: move |_| toast.result(crate::account::sign_out(&s2), "Signed out")
                    }
                }
            } else {
                div { class: "account-state",
                    div { class: "account-avatar off", Icon { name: "key" } }
                    div { class: "grow",
                        b { "Not signed in" }
                        div { class: "muted small", "Each server asks for its own sign-in code until you sign in here." }
                    }
                    button { class: "btn primary", onclick: move |_| toast.result(crate::actions::sign_in_account(&s3), ""), Icon { name: "key" } "Sign in to Hytale" }
                }
            }
        }
    }
}

#[component]
pub fn AboutPage(tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let _ = tick;
    let u = state.updates.read().clone();
    let (s1, s2) = (state.clone(), state.clone());
    let checked = if u.checked_at > 0 { fmt_time(u.checked_at) } else { "Not yet".into() };
    let (status, status_class) = if u.checking {
        ("Checking…".to_string(), "")
    } else if let Some(r) = &u.available {
        (format!("{} available", r.version), "new")
    } else if !u.error.is_empty() {
        ("Check failed".to_string(), "bad")
    } else if u.checked_at > 0 {
        ("Up to date".to_string(), "ok")
    } else {
        ("Not checked yet".to_string(), "")
    };

    rsx! {
        div { class: "page narrow",
            div { class: "about glass",
                img { src: "/assets/logo.svg", width: "88", height: "88", alt: "" }
                h1 { "Hyve" }
                p { class: "muted", "Run and manage Hytale servers from one place - on your desktop or headless on a server." }
                p { class: "version", "Version {VERSION}" }
                p { class: "made-by big", "Made by " a { href: "https://github.com/Akulav", target: "_blank", rel: "noopener", "Akulav" } }
                div { class: "row center",
                    a { class: "btn ghost", href: "https://github.com/Akulav/hyve", target: "_blank", rel: "noopener", Icon { name: "link" } "GitHub" }
                    a { class: "btn ghost", href: "https://github.com/Akulav/hyve/releases", target: "_blank", rel: "noopener", "Releases" }
                }
            }
            div { class: "panel glass updates",
                PanelHead { title: "Updates", icon: Some("download"),
                    button { class: "btn sm", disabled: u.checking,
                        onclick: move |_| run_job(&s1, toast, |st| async move {
                            let u = crate::updater::check(&st).await;
                            if !u.error.is_empty() { Err(anyhow::anyhow!(u.error)) }
                            else if let Some(r) = u.available { Ok(format!("Version {} is available", r.version)) }
                            else { Ok("You have the latest version".into()) }
                        }),
                        Icon { name: "refresh" } if u.checking { "Checking…" } else { "Check for updates" }
                    }
                }
                div { class: "update-grid",
                    div { class: "update-cell", span { "This version" } b { class: "mono", "{VERSION}" } }
                    div { class: "update-cell", span { "Last check" } b { "{checked}" } }
                    div { class: "update-cell {status_class}", span { "Status" } b { "{status}" } }
                }
                if let Some(rel) = u.available.clone() {
                    Banner { kind: "info", icon: "zap",
                        div { class: "update-title",
                            b { "Hyve {rel.version} is available" }
                            a { href: "{rel.url}", target: "_blank", rel: "noopener", "What's new" }
                        }
                        if !rel.notes.is_empty() { pre { class: "notes", "{rel.notes}" } }
                        div { class: "banner-actions",
                            if u.self_built {
                                span { class: "muted small", "This copy was built from source: update it with git pull + cargo build." }
                            } else {
                                button { class: "btn sm primary", disabled: u.installing,
                                    onclick: move |_| {
                                        crate::state::spawn_task(&s2, "Update Hyve", None, crate::updater::install);
                                        toast.ok("Downloading the update - servers are stopped cleanly before it installs");
                                    },
                                    Icon { name: "download" } if u.installing { "Installing…" } else { "Download & install" }
                                }
                            }
                        }
                    }
                }
                if !u.error.is_empty() { Banner { kind: "warn", icon: "alert", "Last check failed: {u.error}" } }
                p { class: "muted small", "Hyve looks for a new version at start and every 6 hours (Settings → Updates). Servers are stopped cleanly before an update installs." }
            }
            div { class: "panel glass small muted",
                p { "Hyve is source-available (see LICENSE). Hytale is a trademark of Hypixel Studios; this tool is not affiliated with them. Server files are downloaded with Hypixel's own downloader under your Hytale account." }
            }
        }
    }
}

/// The web panel's password: set it (no setup code needed here, this page is already signed in), change it,
/// or sign every other browser out.
#[component]
fn PasswordPanel(tick: u64) -> Element {
    let state = use_state();
    let toast = use_toast();
    let session = crate::ui::use_session();
    let _ = tick;
    let has = crate::auth::has_password(&state);
    let code = if has { None } else { Some(state.settings.read().web_setup_code.clone()).filter(|c| !c.is_empty()) };
    let mut current = use_signal(String::new);
    let mut new = use_signal(String::new);
    let mut confirm = use_signal(String::new);
    let (s1, s2) = (state.clone(), state.clone());
    let keep = session.cookie.clone();
    let keep2 = session.cookie.clone();

    rsx! {
        div { class: "panel glass",
            h3 { "Password" }
            if has {
                p { class: "muted small", "Changing it signs out every browser except this one." }
            } else {
                Banner { kind: "warn", icon: "alert",
                    "No password yet: browsers on other computers can't sign in until one is set."
                    if let Some(c) = code { " Or enter the setup code " b { class: "mono", "{c}" } " on the sign-in page." }
                }
            }
            div { class: if has { "pw-fields three" } else { "pw-fields" },
                if has {
                    label { class: "field", span { "Current" }
                        input { class: "input", r#type: "password", autocomplete: "current-password", value: "{current}", oninput: move |e| current.set(e.value()) }
                    }
                }
                label { class: "field", span { "New ({crate::auth::MIN_PASSWORD}+ characters)" }
                    input { class: "input", r#type: "password", autocomplete: "new-password", value: "{new}", oninput: move |e| new.set(e.value()) }
                }
                label { class: "field", span { "Repeat" }
                    input { class: "input", r#type: "password", autocomplete: "new-password", value: "{confirm}", oninput: move |e| confirm.set(e.value()) }
                }
            }
            div { class: "row",
                button { class: "btn primary", onclick: move |_| {
                    let (cur, pw, again) = (current(), new(), confirm());
                    if let Err(e) = crate::auth::check_new_password(&pw, &again) { toast.err(e.to_string()); return; }
                    let keep = keep.clone();
                    run_job(&s1, toast, move |st| async move {
                        if crate::auth::has_password(&st) && !crate::auth::verify_async(&st, cur).await {
                            anyhow::bail!("the current password is wrong");
                        }
                        let hash = tokio::task::spawn_blocking(move || crate::auth::hash_password(&pw)).await??;
                        crate::auth::set_password(&st, hash, Some(&keep).filter(|k| !k.is_empty()).map(|k| k.as_str()))?;
                        st.notify();
                        Ok("Password saved".to_string())
                    });
                    current.set(String::new());
                    new.set(String::new());
                    confirm.set(String::new());
                }, Icon { name: "key" } if has { "Change password" } else { "Set password" } }
                if has {
                    button { class: "btn ghost", title: "Every other browser has to sign in again", onclick: move |_| {
                        let keep = Some(keep2.as_str()).filter(|k| !k.is_empty());
                        toast.result(crate::auth::sign_out_everywhere(&s2, keep), "Every other browser is signed out");
                    }, Icon { name: "logout" } "Sign out other browsers" }
                }
            }
        }
    }
}
