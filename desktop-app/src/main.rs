//! Ledger CRM desktop app: one window for everything.
//!
//! It starts the launcher (`ledger-crm --no-open`, next to this program) with
//! no console window, shows its progress on a small built-in page, then loads
//! the CRM from http://localhost:3000 in the same window. A menu reaches the
//! Server setup page (email, Google sign-in, AI), the guide and the data
//! folder. Closing the window stops every service: the launcher stops when
//! its stdin closes.
//!
//! Links to other sites open in the normal browser; only the CRM itself and
//! Google's sign-in pages load inside the window.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{
    collections::VecDeque,
    env,
    io::{BufRead, BufReader, Read},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use tauri::{
    AppHandle, Manager, RunEvent, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
    menu::{Menu, MenuItem, PredefinedMenuItem, Submenu},
    webview::{NewWindowResponse, PageLoadEvent},
};

const APP_URL: &str = "http://localhost:3000";
const API_ORIGIN: &str = "http://localhost:8080";
/// How long the services get to stop (PostgreSQL shuts down cleanly).
const STOP_GRACE: Duration = Duration::from_secs(60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    Starting,
    Ready,
    Stopping,
    Failed,
    Stopped,
}

#[derive(Default)]
struct Launcher {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
}

struct Shared {
    phase: Mutex<Phase>,
    status: Mutex<String>,
    lines: Mutex<VecDeque<String>>,
    launcher: Mutex<Launcher>,
    /// The launcher has been started once (when the progress page first loads).
    started: AtomicBool,
    /// The launcher found Ledger already running (started some other way), so
    /// closing this window must not stop it.
    attached: Mutex<bool>,
}

type State = Arc<Shared>;

fn main() {
    let state: State = Arc::new(Shared {
        phase: Mutex::new(Phase::Starting),
        status: Mutex::new("Getting ready…".into()),
        lines: Mutex::new(VecDeque::new()),
        launcher: Mutex::new(Launcher::default()),
        started: AtomicBool::new(false),
        attached: Mutex::new(false),
    });

    let app = tauri::Builder::default()
        // A second start brings this window to the front instead of a second copy.
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_opener::init())
        .manage(state.clone())
        .setup(|app| {
            let state = app.state::<State>().inner().clone();
            app.set_menu(menu(app.handle())?)?;
            app.on_menu_event(|app, event| on_menu(app, event.id().as_ref()));

            let nav_app = app.handle().clone();
            let load_state = state.clone();
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Ledger CRM")
                .inner_size(1280.0, 860.0)
                .min_inner_size(880.0, 560.0)
                .center()
                .on_navigation(move |url| allow_navigation(&nav_app, url))
                .on_new_window(|url, _features| {
                    // target="_blank" links: the normal browser.
                    open_outside(&url);
                    NewWindowResponse::Deny
                })
                .on_page_load(move |window, payload| {
                    if payload.event() == PageLoadEvent::Finished && is_splash(payload.url()) {
                        render(&window, &load_state);
                        // Start the services once the progress page can show what happens.
                        if !load_state.started.swap(true, Ordering::SeqCst) {
                            let (app, state) = (window.app_handle().clone(), load_state.clone());
                            thread::spawn(move || start(app, state));
                        }
                    }
                })
                .build()?;
            drop(window);
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // Keep the window (showing "Stopping…") until the services have stopped.
                let app = window.app_handle();
                let state = app.state::<State>().inner().clone();
                let stopping = *state.phase.lock().unwrap() == Phase::Stopping;
                if stopping || begin_stop(app, &state) {
                    api.prevent_close();
                }
            }
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(app) => app,
        Err(e) => {
            // No window (on Windows: the WebView2 runtime is missing). Run Ledger the
            // console way instead: the launcher opens the app in the browser.
            eprintln!("Ledger CRM: the app window could not be created ({e}); starting in a console instead.");
            let _ = Command::new(locate().exe).spawn();
            return;
        }
    };

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            // Last resort (the system is shutting down): never leave the services running.
            let state = app.state::<State>().inner().clone();
            let mut l = state.launcher.lock().unwrap();
            l.stdin = None;
            if let Some(child) = l.child.as_mut() {
                let end = Instant::now() + Duration::from_secs(10);
                while Instant::now() < end && matches!(child.try_wait(), Ok(None)) {
                    thread::sleep(Duration::from_millis(100));
                }
                let _ = child.kill();
            }
        }
    });
}

// ---------------------------------------------------------------------------
// The launcher process

/// The launcher, and the folder with its tools and data when that is not the
/// launcher's own folder.
struct Located {
    exe: PathBuf,
    runtime: Option<PathBuf>,
}

/// Where the launcher is:
/// 1. LEDGER_LAUNCHER, if set;
/// 2. `ledger-crm` next to this program (the installer, the full package);
/// 3. in a source checkout (`cargo run`), the `.local` folder that
///    run-crm-local.bat filled, found in a parent folder of this program.
fn locate() -> Located {
    if let Some(p) = env::var_os("LEDGER_LAUNCHER").filter(|v| !v.is_empty()) {
        return Located { exe: PathBuf::from(p), runtime: None };
    }
    let name = if cfg!(windows) { "ledger-crm.exe" } else { "ledger-crm" };
    let dir = env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    let beside = dir.join(name);
    if beside.is_file() {
        return Located { exe: beside, runtime: None };
    }
    for up in dir.ancestors().skip(1) {
        let local = up.join(".local");
        let exe = local.join("app").join(name);
        if exe.is_file() {
            return Located { exe, runtime: Some(local) };
        }
    }
    Located { exe: beside, runtime: None }
}

/// Where data, settings and logs are (the launcher's rule, without its overrides).
fn data_dir() -> PathBuf {
    if let Some(p) = env::var_os("CRM_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    let located = locate();
    if let Some(runtime) = located.runtime {
        return runtime;
    }
    let exe_dir = located.exe.parent().map(Path::to_path_buf).unwrap_or_default();
    if exe_dir.join("settings.env").exists() || exe_dir.join("pgdata").exists() {
        return exe_dir;
    }
    if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("LedgerCRM")
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
            .unwrap_or_default()
            .join("ledger-crm")
    }
}

fn start(app: AppHandle, state: State) {
    state.lines.lock().unwrap().clear();
    *state.attached.lock().unwrap() = false;
    set(&app, &state, Phase::Starting, "Getting ready…");

    let located = locate();
    let path = located.exe.clone();
    let mut cmd = Command::new(&path);
    cmd.arg("--no-open").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    if let Some(runtime) = &located.runtime {
        // run-crm-local.bat's layout: tools, app and data all in .local.
        if env::var_os("CRM_RUNTIME").is_none() {
            cmd.env("CRM_RUNTIME", runtime);
        }
        if env::var_os("CRM_HOME").is_none() {
            cmd.env("CRM_HOME", runtime);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            let details = format!(
                "{} could not be started: {e}\n\nInstall Ledger CRM with LedgerCRM-Setup.exe, or, in the source folder,\nrun run-crm-local.bat once so that the .local folder has everything.",
                path.display()
            );
            fail(&app, &state, Phase::Failed, "The program that runs the services is missing.", details);
            return;
        }
    };
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    {
        let mut l = state.launcher.lock().unwrap();
        l.stdin = child.stdin.take();
        l.child = Some(child);
    }
    if let Some(out) = stdout {
        read_lines(app.clone(), state.clone(), out);
    }
    if let Some(err) = stderr {
        read_lines(app.clone(), state.clone(), err);
    }

    // Watch for the launcher ending.
    thread::spawn(move || {
        loop {
            thread::sleep(Duration::from_millis(250));
            let code = {
                let mut l = state.launcher.lock().unwrap();
                match l.child.as_mut().map(Child::try_wait) {
                    Some(Ok(None)) => continue,
                    Some(Ok(Some(status))) => status.code(),
                    Some(Err(_)) | None => None,
                }
            };
            // Let the readers take the last lines.
            thread::sleep(Duration::from_millis(300));
            {
                let mut l = state.launcher.lock().unwrap();
                l.child = None;
                l.stdin = None;
            }
            let phase = *state.phase.lock().unwrap();
            let attached = *state.attached.lock().unwrap();
            match phase {
                Phase::Stopping => app.exit(0),
                Phase::Ready if attached => {} // Someone else runs the services; keep showing them.
                Phase::Ready => fail(
                    &app,
                    &state,
                    Phase::Stopped,
                    "The services stopped (they were stopped from outside, or one of them failed).",
                    last_lines(&state),
                ),
                Phase::Starting => fail(
                    &app,
                    &state,
                    Phase::Failed,
                    &format!(
                        "Starting stopped{}. What it said:",
                        code.map(|c| format!(" with code {c}")).unwrap_or_default()
                    ),
                    last_lines(&state),
                ),
                Phase::Failed | Phase::Stopped => {}
            }
            return;
        }
    });
}

fn read_lines(app: AppHandle, state: State, stream: impl Read + Send + 'static) {
    thread::spawn(move || {
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else { break };
            let text = line.trim().trim_end_matches('.').trim().to_string();
            if text.is_empty() || text.chars().all(|c| c == '-') {
                continue;
            }
            {
                let mut lines = state.lines.lock().unwrap();
                lines.push_back(line.trim().to_string());
                while lines.len() > 40 {
                    lines.pop_front();
                }
            }
            let ready = text.contains("is running: http") || text.contains("already running: http");
            if text.contains("already running") {
                *state.attached.lock().unwrap() = true;
            }
            if *state.phase.lock().unwrap() != Phase::Starting {
                continue;
            }
            if ready {
                *state.phase.lock().unwrap() = Phase::Ready;
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.navigate(Url::parse(&format!("{APP_URL}/")).expect("app url"));
                }
            } else if text != "Ledger CRM" {
                set(&app, &state, Phase::Starting, &text);
            }
        }
    });
}

fn last_lines(state: &State) -> String {
    state.lines.lock().unwrap().iter().cloned().collect::<Vec<_>>().join("\n")
}

/// Close the launcher's stdin so it stops the services; the window closes once
/// it has. Returns false when there is nothing to wait for.
fn begin_stop(app: &AppHandle, state: &State) -> bool {
    let running = {
        let mut l = state.launcher.lock().unwrap();
        if l.child.is_none() || *state.attached.lock().unwrap() {
            false
        } else {
            l.stdin = None;
            true
        }
    };
    if !running {
        return false;
    }
    *state.phase.lock().unwrap() = Phase::Stopping;
    *state.status.lock().unwrap() = "Stopping the services and the database safely…".into();
    show_splash(app, state);
    // If the launcher does not stop in time, end it (its job object takes the rest).
    let app = app.clone();
    let state = state.clone();
    thread::spawn(move || {
        thread::sleep(STOP_GRACE);
        if let Some(child) = state.launcher.lock().unwrap().child.as_mut() {
            let _ = child.kill();
        }
        thread::sleep(Duration::from_secs(1));
        app.exit(0);
    });
    true
}

// ---------------------------------------------------------------------------
// The window

fn is_splash(url: &Url) -> bool {
    matches!(url.scheme(), "tauri") || url.host_str() == Some("tauri.localhost")
}

/// Navigation inside the window: the CRM, its API (for Google sign-in) and
/// Google's sign-in pages. The progress page's buttons are `ledger-action:`
/// links. Anything else opens in the normal browser.
fn allow_navigation(app: &AppHandle, url: &Url) -> bool {
    if url.scheme() == "ledger-action" {
        let app = app.clone();
        let action = url.host_str().unwrap_or_default().to_string();
        // Not from inside the navigation callback.
        thread::spawn(move || {
            let state = app.state::<State>().inner().clone();
            match action.as_str() {
                "retry" => start(app.clone(), state),
                "logs" => open_folder(&data_dir().join("logs")),
                _ => {}
            }
        });
        return false;
    }
    if is_splash(url) || url.scheme() == "about" || url.scheme() == "data" {
        return true;
    }
    let origin = url.origin().ascii_serialization();
    let local = origin == APP_URL || origin == API_ORIGIN;
    let google =
        url.scheme() == "https" && matches!(url.host_str(), Some("accounts.google.com") | Some("accounts.youtube.com"));
    if local || google {
        return true;
    }
    open_outside(url);
    false
}

fn open_outside(url: &Url) {
    if matches!(url.scheme(), "http" | "https" | "mailto" | "tel") {
        let _ = tauri_plugin_opener::open_url(url.as_str(), None::<&str>);
    }
}

fn open_folder(path: &Path) {
    let _ = std::fs::create_dir_all(path);
    let _ = tauri_plugin_opener::open_path(path, None::<&str>);
}

fn set(app: &AppHandle, state: &State, phase: Phase, status: &str) {
    *state.phase.lock().unwrap() = phase;
    *state.status.lock().unwrap() = status.to_string();
    if let Some(w) = app.get_webview_window("main") {
        render(&w, state);
    }
}

fn fail(app: &AppHandle, state: &State, phase: Phase, status: &str, details: String) {
    *state.phase.lock().unwrap() = phase;
    *state.status.lock().unwrap() = status.to_string();
    *state.lines.lock().unwrap() = details.lines().map(String::from).collect();
    show_splash(app, state);
}

/// Back to the progress page (it renders the state once loaded).
fn show_splash(app: &AppHandle, state: &State) {
    let Some(w) = app.get_webview_window("main") else { return };
    let on_splash = w.url().map(|u| is_splash(&u)).unwrap_or(false);
    if on_splash {
        render(&w, state);
    } else {
        let _ = w.navigate(splash_url());
    }
}

/// The built-in progress page (where Tauri serves the app's own files).
fn splash_url() -> Url {
    let base = if cfg!(any(windows, target_os = "android")) { "http://tauri.localhost" } else { "tauri://localhost" };
    Url::parse(&format!("{base}/index.html")).expect("splash url")
}

/// Show the current state on the progress page (does nothing elsewhere).
fn render(window: &WebviewWindow, state: &State) {
    let phase = *state.phase.lock().unwrap();
    let name = match phase {
        Phase::Starting | Phase::Ready => "starting",
        Phase::Stopping => "stopping",
        Phase::Failed => "failed",
        Phase::Stopped => "stopped",
    };
    let details = if matches!(phase, Phase::Failed | Phase::Stopped) { last_lines(state) } else { String::new() };
    let payload = serde_json::json!({ "phase": name, "status": *state.status.lock().unwrap(), "details": details });
    let _ = window.eval(format!("window.ledger && window.ledger({payload})"));
}

// ---------------------------------------------------------------------------
// Menu

fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let item = |id: &str, text: &str, accel: Option<&str>| MenuItem::with_id(app, id, text, true, accel);
    let ledger = Submenu::with_items(
        app,
        "Ledger CRM",
        true,
        &[
            &item("home", "Home", Some("CmdOrCtrl+Shift+H"))?,
            &item("setup", "Server setup (email, Google, AI)…", None)?,
            &item("integrations", "Integrations", None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("data", "Open the data folder", None)?,
            &item("logs", "Open the logs folder", None)?,
            &PredefinedMenuItem::separator(app)?,
            &item("quit", "Quit (stops Ledger CRM)", Some("CmdOrCtrl+Q"))?,
        ],
    )?;
    let view = Submenu::with_items(
        app,
        "View",
        true,
        &[
            &item("reload", "Reload", Some("CmdOrCtrl+R"))?,
            &item("back", "Back", Some("Alt+Left"))?,
            &item("forward", "Forward", Some("Alt+Right"))?,
        ],
    )?;
    let help = Submenu::with_items(
        app,
        "Help",
        true,
        &[&item("help", "Help & guide", Some("F1"))?, &item("status", "System status", None)?],
    )?;
    Menu::with_items(app, &[&ledger, &view, &help])
}

fn on_menu(app: &AppHandle, id: &str) {
    let state = app.state::<State>().inner().clone();
    let Some(w) = app.get_webview_window("main") else { return };
    let ready = *state.phase.lock().unwrap() == Phase::Ready;
    let go = |path: &str| {
        if ready {
            let _ = w.navigate(Url::parse(&format!("{APP_URL}{path}")).expect("app url"));
        }
    };
    match id {
        "home" => go("/"),
        "setup" => go("/setup"),
        "integrations" => go("/integrations"),
        "help" => go("/help"),
        "status" => go("/status"),
        "data" => open_folder(&data_dir()),
        "logs" => open_folder(&data_dir().join("logs")),
        "reload" if ready => {
            let _ = w.eval("location.reload()");
        }
        "back" if ready => {
            let _ = w.eval("history.back()");
        }
        "forward" if ready => {
            let _ = w.eval("history.forward()");
        }
        "quit" => {
            // Stop the services first; with none of ours running, just close.
            let waiting = begin_stop(app, &state);
            if !waiting {
                app.exit(0);
            }
        }
        _ => {}
    }
}
