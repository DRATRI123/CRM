//! Ledger CRM launcher: runs the database, API, AI service and web app in the
//! background from ONE window, opens the app, keeps the services running, and
//! stops everything when that window is closed.
//!
//!   ledger-crm              start (or, if it is already running, just open it)
//!   ledger-crm --stop       stop a running copy
//!   ledger-crm --email      set up sending email, send a test, then start
//!   ledger-crm --google     set up "Sign in with Google", then start
//!   ledger-crm --no-open    start without opening the app window
//!   ledger-crm --home DIR   where data, settings and logs live
//!   ledger-crm --runtime DIR  where tools\ and app\ are (default: next to this program)
//!
//! Environment overrides (used by run-crm-local.bat for builds from source):
//! CRM_API_EXE, CRM_WEB_DIR, CRM_PYTHON, CRM_NODE, CRM_PGBIN.

mod platform;
mod settings;

use std::{
    env,
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, BufRead, IsTerminal, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, ExitCode, Stdio},
    sync::{atomic::Ordering, mpsc},
    thread,
    time::{Duration, Instant},
};

use platform::{EXE, STOP, STOPPED};
use settings::Settings;

const PG_PORT: u16 = 5433;
const API_PORT: u16 = 8080;
const AI_PORT: u16 = 8090;
const WEB_PORT: u16 = 3000;
const APP_URL: &str = "http://localhost:3000";

type Res<T> = Result<T, String>;

fn main() -> ExitCode {
    platform::set_title("Ledger CRM");
    let args: Vec<String> = env::args().skip(1).collect();
    let result = if args.iter().any(|a| a == "--help" || a == "-h" || a == "/?") {
        println!(
            "{}",
            include_str!("main.rs")
                .lines()
                .take(13)
                .map(|l| l.trim_start_matches("//!"))
                .collect::<Vec<_>>()
                .join("\n")
        );
        Ok(())
    } else {
        Paths::resolve(&args).and_then(|p| {
            if args.iter().any(|a| a == "--stop") {
                stop(&p)
            } else if args.iter().any(|a| a == "--email") {
                email(&p, &args)
            } else if args.iter().any(|a| a == "--google") {
                google(&p, &args)
            } else {
                run(&p, &args)
            }
        })
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("\n  {e}\n");
            if io::stdin().is_terminal() {
                eprint!("  Press Enter to close this window.");
                let _ = io::stdin().read_line(&mut String::new());
            }
            ExitCode::FAILURE
        }
    }
}

// ---------------------------------------------------------------------------
// Where everything is

struct Paths {
    home: PathBuf,
    logs: PathBuf,
    pgdata: PathBuf,
    settings: PathBuf,
    pgbin: PathBuf,
    api: PathBuf,
    web: PathBuf,
    node: PathBuf,
    python: PathBuf,
}

fn arg_value(args: &[String], name: &str) -> Option<PathBuf> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).map(PathBuf::from)
}

fn env_path(name: &str) -> Option<PathBuf> {
    env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

impl Paths {
    fn resolve(args: &[String]) -> Res<Self> {
        let exe_dir = env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
        let runtime = arg_value(args, "--runtime").or_else(|| env_path("CRM_RUNTIME")).unwrap_or(exe_dir);
        let home = arg_value(args, "--home").or_else(|| env_path("CRM_HOME")).unwrap_or_else(|| {
            // run-crm-local.bat keeps data next to the runtime (.local); the installer does not.
            if runtime.join("settings.env").exists() || runtime.join("pgdata").exists() {
                runtime.clone()
            } else {
                default_home()
            }
        });
        let tools = runtime.join("tools");
        let packaged_python = tools.join("python").join(format!("python{EXE}"));
        let venv_python =
            if cfg!(windows) { home.join(r"pyenv\Scripts\python.exe") } else { home.join("pyenv/bin/python") };
        let node = tools.join("node").join(format!("node{EXE}"));
        Ok(Paths {
            logs: home.join("logs"),
            pgdata: home.join("pgdata"),
            settings: home.join("settings.env"),
            pgbin: env_path("CRM_PGBIN").unwrap_or_else(|| tools.join("pgsql").join("bin")),
            api: env_path("CRM_API_EXE").unwrap_or_else(|| runtime.join("app").join(format!("crm-api{EXE}"))),
            web: env_path("CRM_WEB_DIR").unwrap_or_else(|| runtime.join("app").join("standalone")),
            node: env_path("CRM_NODE").unwrap_or_else(|| if node.is_file() { node } else { PathBuf::from("node") }),
            python: env_path("CRM_PYTHON").unwrap_or_else(|| {
                if tools.join("python").join("crm-ai.txt").is_file() { packaged_python } else { venv_python }
            }),
            home,
        })
    }

    fn pg(&self, tool: &str) -> PathBuf {
        self.pgbin.join(format!("{tool}{EXE}"))
    }

    fn check(&self) -> Res<()> {
        let mut missing = Vec::new();
        for (what, path) in [
            ("PostgreSQL", self.pg("pg_ctl")),
            ("the API", self.api.clone()),
            ("the web app", self.web.join("server.js")),
            ("the AI service's Python", self.python.clone()),
        ] {
            if !path.is_file() {
                missing.push(format!("    {what}: {}", path.display()));
            }
        }
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "Some parts of Ledger CRM are missing:\n{}\n  Reinstall it, or run run-crm-local.bat again.",
                missing.join("\n")
            ))
        }
    }
}

fn default_home() -> PathBuf {
    if cfg!(windows) {
        env_path("LOCALAPPDATA").unwrap_or_else(|| PathBuf::from(".")).join("LedgerCRM")
    } else {
        env_path("XDG_DATA_HOME")
            .or_else(|| env_path("HOME").map(|h| h.join(".local/share")))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("ledger-crm")
    }
}

// ---------------------------------------------------------------------------
// Start

fn run(p: &Paths, args: &[String]) -> Res<()> {
    let open = !args.iter().any(|a| a == "--no-open") && env::var_os("CRM_NO_BROWSER").is_none();
    println!();
    println!("  Ledger CRM");
    println!("  ----------");
    if http_ok(WEB_PORT, "/login") && http_ok(API_PORT, "/health/ready") {
        println!("  Ledger CRM is already running: {APP_URL}");
        if open {
            platform::open_app(APP_URL);
        }
        return Ok(());
    }
    for port in [API_PORT, AI_PORT, WEB_PORT] {
        if port_in_use(port) {
            return Err(format!(
                "Port {port} is already used by another program, so Ledger CRM cannot start.\n  Close that program (or another copy of Ledger CRM), then try again."
            ));
        }
    }
    p.check()?;
    fs::create_dir_all(&p.logs).map_err(|e| format!("Cannot create {}: {e}", p.logs.display()))?;
    platform::kill_children_on_exit();
    platform::on_stop_request();
    if !io::stdin().is_terminal() {
        // Started by another program (the desktop app, a test, a service manager):
        // it closes our stdin to stop us, also while we are still starting.
        thread::spawn(|| {
            let _ = io::copy(&mut io::stdin().lock(), &mut io::sink());
            STOP.store(true, Ordering::SeqCst);
        });
    }
    let _ = fs::create_dir_all(&p.home);

    let settings = ensure_settings(p)?;
    let env = service_env(p, &settings);

    step("Starting the database");
    start_database(p, &settings)?;
    step("Updating the database");
    let mut migrate = Command::new(&p.api);
    migrate.arg("migrate").envs(env.iter().cloned());
    run_logged(migrate, &p.logs.join("migrate.log"), "Updating the database")?;

    step("Starting the services");
    let mut services = vec![
        Service::new("API", p.api.clone(), vec!["serve".into()], p.home.clone(), "api.log", Vec::new()),
        Service::new(
            "AI",
            p.python.clone(),
            [
                "-m",
                "uvicorn",
                "--factory",
                "app.main:create_app",
                "--host",
                "127.0.0.1",
                "--port",
                &AI_PORT.to_string(),
            ]
            .map(String::from)
            .to_vec(),
            // Not the data folder: its app\ folder must not shadow the AI service's `app` package.
            p.logs.clone(),
            "ai.log",
            vec![
                ("INTELLIGENCE_ENV".into(), "development".into()),
                ("INTELLIGENCE_CORE_API_URL".into(), format!("http://127.0.0.1:{API_PORT}")),
            ],
        ),
        Service::new(
            "Web",
            p.node.clone(),
            vec!["server.js".into()],
            p.web.clone(),
            "web.log",
            vec![
                ("NODE_ENV".into(), "production".into()),
                ("PORT".into(), WEB_PORT.to_string()),
                ("HOSTNAME".into(), "127.0.0.1".into()),
            ],
        ),
    ];
    for s in &mut services {
        s.start(&env, &p.logs)?;
    }
    save_pids(p, &services);

    // Dots on one line for a person; whole lines for a program reading our output.
    let dots = io::stdout().is_terminal();
    if dots {
        print!("  Waiting for the app to answer");
        let _ = io::stdout().flush();
    } else {
        step("Waiting for the app to answer");
    }
    let end = Instant::now() + Duration::from_secs(300);
    loop {
        if http_ok(WEB_PORT, "/login") && http_ok(API_PORT, "/health/ready") {
            break;
        }
        if let Some(i) = services.iter_mut().position(|s| s.exited()) {
            let s = &services[i];
            let why =
                format!("{} stopped while starting. The end of {}:\n{}", s.name, s.log, tail(&p.logs.join(s.log), 15));
            shutdown(p, &mut services);
            return Err(why);
        }
        if STOP.load(Ordering::SeqCst) || Instant::now() > end {
            shutdown(p, &mut services);
            return Err(if STOP.load(Ordering::SeqCst) {
                "Stopped.".into()
            } else {
                format!("The app did not answer within 5 minutes. Look in {} (api.log, web.log).", p.logs.display())
            });
        }
        if dots {
            print!(".");
            let _ = io::stdout().flush();
        }
        thread::sleep(Duration::from_secs(1));
    }
    if dots {
        println!();
    }
    println!();
    println!("  Ledger CRM is running: {APP_URL}");
    println!("  Data, settings and logs: {}", p.home.display());
    if settings::get(&settings, "SMTP_URL").is_none() {
        println!("  Email is not set up yet, so emails only go to the log. To set it up, use");
        println!("  \"Set up email for Ledger CRM\" in the Start menu (or run-crm-local.bat email).");
    }
    println!();
    println!("  Keep this window open while you use Ledger CRM (you can minimize it).");
    println!("  Press Enter to open the app again; type q and Enter, or close this window, to stop.");
    println!();
    if open {
        platform::open_app(APP_URL);
    }
    supervise(p, &env, &mut services);
    Ok(())
}

fn step(what: &str) {
    println!("  {what}...");
}

/// Restarts a service that stops on its own, and stops everything on request.
fn supervise(p: &Paths, env: &[(OsString, OsString)], services: &mut [Service]) {
    let (tx, rx) = mpsc::channel();
    if io::stdin().is_terminal() {
        thread::spawn(move || {
            for line in io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
    } else {
        // Not interactive: `run` watches stdin and sets STOP when it closes.
        drop(tx);
    }
    while !STOP.load(Ordering::SeqCst) {
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(line) => match line.trim().to_lowercase().as_str() {
                "q" | "quit" | "stop" | "exit" => break,
                "" => platform::open_app(APP_URL),
                _ => println!("  Press Enter to open the app, or type q and Enter to stop."),
            },
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => thread::sleep(Duration::from_secs(1)),
        }
        let mut restarted = false;
        for s in services.iter_mut() {
            if s.exited() {
                s.recent.retain(|t| t.elapsed() < Duration::from_secs(600));
                if s.recent.len() >= 5 {
                    if !s.gave_up {
                        println!(
                            "  {} keeps stopping; not restarting it. See {}.",
                            s.name,
                            p.logs.join(s.log).display()
                        );
                        s.gave_up = true;
                    }
                    continue;
                }
                println!("  {} stopped; starting it again (details in {}).", s.name, s.log);
                if let Err(e) = s.start(env, &p.logs) {
                    println!("  {e}");
                }
                restarted = true;
            }
        }
        if restarted {
            save_pids(p, services);
        }
    }
    shutdown(p, services);
}

fn shutdown(p: &Paths, services: &mut [Service]) {
    println!("\n  Stopping Ledger CRM...");
    for s in services.iter_mut() {
        s.kill();
    }
    let mut stop = Command::new(p.pg("pg_ctl"));
    stop.arg("stop").arg("-D").arg(&p.pgdata).args(["-m", "fast", "-w", "-t", "4"]);
    let _ = quiet(stop).status();
    let _ = fs::remove_file(p.home.join("launcher.pid"));
    STOPPED.store(true, Ordering::SeqCst);
    println!("  Stopped. Your data is kept.");
}

/// The launcher's process id first, then the services' (for `--stop`).
fn save_pids(p: &Paths, services: &[Service]) {
    let pids: Vec<String> = std::iter::once(std::process::id())
        .chain(services.iter().filter_map(|s| s.child.as_ref().map(Child::id)))
        .map(|id| id.to_string())
        .collect();
    let _ = fs::write(p.home.join("launcher.pid"), pids.join("\n"));
}

/// `--stop`: ends a copy started earlier (from another window or a shortcut).
fn stop(p: &Paths) -> Res<()> {
    // The database first, while the launcher still holds it (on Windows,
    // ending the launcher ends everything it started at once).
    let mut stop = Command::new(p.pg("pg_ctl"));
    stop.arg("stop").arg("-D").arg(&p.pgdata).args(["-m", "fast", "-w", "-t", "20"]);
    let _ = quiet(stop).status();
    // Then the launcher, so it does not restart the services, then the services.
    let pids = fs::read_to_string(p.home.join("launcher.pid")).unwrap_or_default();
    for pid in pids.lines().filter_map(|l| l.trim().parse::<u32>().ok()) {
        platform::kill_pid(pid);
    }
    let _ = fs::remove_file(p.home.join("launcher.pid"));
    println!("  Ledger CRM is stopped. Your data is kept.");
    Ok(())
}

/// `--email`: asks for the sending account (PowerShell, password hidden),
/// saves SMTP_URL and MAIL_FROM in the settings, sends a test email with the
/// API's `mail-test`, then (re)starts Ledger CRM in this window to use them.
fn email(p: &Paths, args: &[String]) -> Res<()> {
    if !p.settings.is_file() {
        return Err("Start Ledger CRM once first, then set up email.".into());
    }
    println!();
    println!("  Email setup. Password resets, team invitations, reminders and approvals");
    println!("  are sent from this address. Any email account works.");
    println!();
    let out = p.home.join("email-address.txt");
    let _ = fs::remove_file(&out);
    let shell = if cfg!(windows) { "powershell" } else { "pwsh" };
    let asked = Command::new(shell)
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", include_str!("email.ps1")])
        .env("EM_FILE", &p.settings)
        .env("EM_OUT", &out)
        .status()
        .map_err(|e| format!("Cannot run {shell}: {e}"))?;
    if !asked.success() {
        return Err("Email was not set up.".into());
    }
    let to = fs::read_to_string(&out).unwrap_or_default().trim().to_owned();
    let _ = fs::remove_file(&out);
    let settings = settings::load(&p.settings).map_err(|e| e.to_string())?;
    println!("  Sending a test email to {to}...");
    let log = p.logs.join("mail-test.log");
    fs::create_dir_all(&p.logs).map_err(|e| e.to_string())?;
    let mut test = Command::new(&p.api);
    test.arg("mail-test").arg(&to).envs(service_env(p, &settings));
    if let Err(e) = run_logged(test, &log, "Sending the test email") {
        return Err(format!(
            "{e}\n\n  The settings are saved anyway.\n   - Gmail, Yahoo, Zoho: use an App Password, not your normal password.\n   - Check the server name and port with your email provider.\n  Set up email again to change them."
        ));
    }
    println!("  Test email sent. Look in the inbox, and the spam folder, of {to}.");
    println!();
    println!("  Starting Ledger CRM with the new email settings...");
    stop(p)?;
    run(p, args)
}

/// `--google`: asks for the OAuth client from Google Cloud, saves it in the
/// settings, then (re)starts Ledger CRM in this window to use it.
fn google(p: &Paths, args: &[String]) -> Res<()> {
    if !p.settings.is_file() {
        return Err("Start Ledger CRM once first, then set up Google sign-in.".into());
    }
    let redirect = format!("http://localhost:{API_PORT}/api/v1/auth/google/callback");
    println!();
    println!("  \"Sign in with Google\" setup. You do this once.");
    println!();
    println!("  1. Open https://console.cloud.google.com/apis/credentials and sign in.");
    println!("     Pick a project, or make one (any name, for example \"Ledger CRM\").");
    println!("  2. \"OAuth consent screen\": choose External, fill in the app name and your");
    println!("     email, and add yourself (and your team) as test users.");
    println!("  3. \"Create credentials\" > \"OAuth client ID\" > Application type \"Web application\".");
    println!("     Under \"Authorized redirect URIs\" add exactly:");
    println!();
    println!("        {redirect}");
    println!();
    println!("  4. Copy the Client ID and Client secret it shows, and paste them here.");
    println!("     Leave the Client ID empty and press Enter to turn Google sign-in off.");
    println!();
    let id = ask("  Client ID: ")?;
    let mut text = fs::read_to_string(&p.settings).map_err(|e| e.to_string())?;
    if id.is_empty() {
        for key in ["GOOGLE_CLIENT_ID", "GOOGLE_CLIENT_SECRET", "GOOGLE_REDIRECT_URL"] {
            text = settings::set(&text, key, "");
        }
        settings::write_private(&p.settings, &text).map_err(|e| e.to_string())?;
        println!("  Google sign-in is off.");
    } else {
        if !id.ends_with(".apps.googleusercontent.com") || id.contains(char::is_whitespace) {
            return Err(
                "That is not a Google Client ID (it ends in .apps.googleusercontent.com). Nothing was changed.".into(),
            );
        }
        let secret = ask("  Client secret: ")?;
        if secret.is_empty() || secret.contains(char::is_whitespace) {
            return Err("The Client secret is empty or has spaces in it. Nothing was changed.".into());
        }
        text = settings::set(&text, "GOOGLE_CLIENT_ID", &id);
        text = settings::set(&text, "GOOGLE_CLIENT_SECRET", &secret);
        text = settings::set(&text, "GOOGLE_REDIRECT_URL", &redirect);
        settings::write_private(&p.settings, &text).map_err(|e| e.to_string())?;
        println!();
        println!("  Saved. The sign-in page now shows \"Continue with Google\".");
        println!("  Someone whose Google email has no account gets one, unless sign-up is off.");
    }
    println!();
    println!("  Starting Ledger CRM with the new settings...");
    stop(p)?;
    run(p, args)
}

fn ask(prompt: &str) -> Res<String> {
    print!("{prompt}");
    let _ = io::stdout().flush();
    let mut line = String::new();
    io::stdin().read_line(&mut line).map_err(|e| e.to_string())?;
    Ok(line.trim().to_owned())
}

// ---------------------------------------------------------------------------
// Settings and environment

fn ensure_settings(p: &Paths) -> Res<Settings> {
    if !p.settings.is_file() {
        if p.pgdata.join("PG_VERSION").exists() {
            return Err(format!(
                "The database exists, but {} is missing. New secrets would not match it.\n  Put the old file back, or delete {} to start from nothing.",
                p.settings.display(),
                p.pgdata.display()
            ));
        }
        let mut key = String::new();
        if io::stdin().is_terminal() {
            println!();
            println!("  First start. Optional: an Anthropic API key turns on the AI assistant.");
            println!("  Without one the assistant is off and everything else works; you can add");
            println!("  it later in {} as ANTHROPIC_API_KEY=...", p.settings.display());
            print!("  Paste the key, or just press Enter to skip: ");
            let _ = io::stdout().flush();
            let _ = io::stdin().read_line(&mut key);
            println!();
        }
        let text = settings::generate(&key).map_err(|e| format!("Cannot create secrets: {e}"))?;
        settings::write_private(&p.settings, &text)
            .map_err(|e| format!("Cannot write {}: {e}", p.settings.display()))?;
    }
    let s = settings::load(&p.settings).map_err(|e| format!("Cannot read {}: {e}", p.settings.display()))?;
    for key in ["PG_SUPER_PASSWORD", "CRM_OWNER_PASSWORD", "CRM_APP_PASSWORD", "JWT_SECRET", "DATA_ENCRYPTION_KEY"] {
        if settings::get(&s, key).is_none() {
            return Err(format!("{key} is missing from {}.", p.settings.display()));
        }
    }
    Ok(s)
}

/// What the API, AI service and web app get: the settings (all but the
/// database superuser password) plus fixed local addresses.
fn service_env(p: &Paths, s: &Settings) -> Vec<(OsString, OsString)> {
    let get = |k: &str| settings::get(s, k).unwrap_or_default().to_owned();
    let mut env: Vec<(String, String)> =
        s.iter().filter(|(k, _)| k != "PG_SUPER_PASSWORD").map(|(k, v)| (k.clone(), v.clone())).collect();
    env.extend(
        [
            ("APP_ENV", "development".to_owned()),
            ("BIND_ADDR", format!("127.0.0.1:{API_PORT}")),
            ("DATABASE_URL", format!("postgres://crm_app:{}@localhost:{PG_PORT}/crm", get("CRM_APP_PASSWORD"))),
            (
                "MIGRATION_DATABASE_URL",
                format!("postgres://crm_owner:{}@localhost:{PG_PORT}/crm", get("CRM_OWNER_PASSWORD")),
            ),
            ("CORS_ALLOWED_ORIGINS", APP_URL.to_owned()),
            ("PUBLIC_WEB_URL", APP_URL.to_owned()),
            ("STORAGE_BACKEND", "fs".to_owned()),
            ("STORAGE_DIR", p.home.join("files").display().to_string()),
            ("INTELLIGENCE_URL", format!("http://127.0.0.1:{AI_PORT}")),
            ("LOG_FORMAT", "pretty".to_owned()),
        ]
        .map(|(k, v)| (k.to_owned(), v)),
    );
    env.into_iter().map(|(k, v)| (k.into(), v.into())).collect()
}

// ---------------------------------------------------------------------------
// Database: a private PostgreSQL cluster in <home>/pgdata on port 5433

fn start_database(p: &Paths, s: &Settings) -> Res<()> {
    let mut new_db = false;
    if !p.pgdata.join("PG_VERSION").exists() {
        println!("  Creating the database (first start)...");
        let pwfile = p.home.join("pg-init.tmp");
        settings::write_private(&pwfile, settings::get(s, "PG_SUPER_PASSWORD").unwrap_or_default())
            .map_err(|e| format!("Cannot write {}: {e}", pwfile.display()))?;
        let mut init = Command::new(p.pg("initdb"));
        init.arg("-D").arg(&p.pgdata).args(["-U", "postgres", "-A", "scram-sha-256", "-E", "UTF8", "--locale=C"]);
        init.arg(format!("--pwfile={}", pwfile.display()));
        let result = run_logged(init, &p.logs.join("initdb.log"), "Creating the database");
        let _ = fs::remove_file(&pwfile);
        result?;
        new_db = true;
    }
    let mut status = Command::new(p.pg("pg_ctl"));
    status.arg("status").arg("-D").arg(&p.pgdata);
    if !quiet(status).status().is_ok_and(|s| s.success()) {
        let mut start = Command::new(p.pg("pg_ctl"));
        start.arg("start").arg("-D").arg(&p.pgdata).args(["-w", "-t", "60", "-l"]).arg(p.logs.join("postgres.log"));
        start.args(["-o", &format!("-p {PG_PORT} -c listen_addresses=localhost")]);
        let ok = quiet(start).status().is_ok_and(|s| s.success());
        if !ok {
            return Err(format!(
                "The database did not start. The end of postgres.log:\n{}",
                tail(&p.logs.join("postgres.log"), 15)
            ));
        }
    }
    let end = Instant::now() + Duration::from_secs(60);
    while !port_in_use(PG_PORT) {
        if Instant::now() > end {
            return Err("The database did not start listening on port 5433.".into());
        }
        thread::sleep(Duration::from_millis(300));
    }
    if new_db {
        println!("  Creating the database roles...");
        let get = |k: &str| settings::get(s, k).unwrap_or_default().to_owned();
        let mut psql = Command::new(p.pg("psql"));
        psql.args([
            "-h",
            "localhost",
            "-p",
            &PG_PORT.to_string(),
            "-U",
            "postgres",
            "-d",
            "postgres",
            "-v",
            "ON_ERROR_STOP=1",
            "-q",
        ]);
        psql.env("PGPASSWORD", get("PG_SUPER_PASSWORD"));
        for sql in [
            format!("CREATE ROLE crm_owner LOGIN CREATEROLE PASSWORD '{}'", get("CRM_OWNER_PASSWORD")),
            format!("CREATE ROLE crm_app LOGIN NOBYPASSRLS PASSWORD '{}'", get("CRM_APP_PASSWORD")),
            "GRANT crm_app TO crm_owner WITH ADMIN OPTION".into(),
            "CREATE DATABASE crm OWNER crm_owner".into(),
        ] {
            psql.args(["-c", &sql]);
        }
        run_logged(psql, &p.logs.join("roles.log"), "Creating the database roles")?;
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Processes

struct Service {
    name: &'static str,
    program: PathBuf,
    args: Vec<String>,
    dir: PathBuf,
    log: &'static str,
    extra_env: Vec<(String, String)>,
    child: Option<Child>,
    recent: Vec<Instant>,
    gave_up: bool,
}

impl Service {
    fn new(
        name: &'static str,
        program: PathBuf,
        args: Vec<String>,
        dir: PathBuf,
        log: &'static str,
        extra_env: Vec<(String, String)>,
    ) -> Self {
        Service { name, program, args, dir, log, extra_env, child: None, recent: Vec::new(), gave_up: false }
    }

    fn start(&mut self, env: &[(OsString, OsString)], logs: &Path) -> Res<()> {
        let out = log_file(&logs.join(self.log))?;
        let err = out.try_clone().map_err(|e| e.to_string())?;
        let mut cmd = Command::new(&self.program);
        cmd.args(&self.args)
            .current_dir(&self.dir)
            .envs(env.iter().cloned())
            .envs(self.extra_env.iter().cloned())
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        platform::hide_window(&mut cmd);
        self.child =
            Some(cmd.spawn().map_err(|e| format!("Cannot start {} ({}): {e}", self.name, self.program.display()))?);
        self.recent.push(Instant::now());
        Ok(())
    }

    fn exited(&mut self) -> bool {
        match &mut self.child {
            Some(c) => !matches!(c.try_wait(), Ok(None)),
            None => false,
        }
    }

    fn kill(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
}

fn log_file(path: &Path) -> Res<File> {
    OpenOptions::new().create(true).append(true).open(path).map_err(|e| format!("Cannot open {}: {e}", path.display()))
}

fn quiet(mut cmd: Command) -> Command {
    cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    platform::hide_window(&mut cmd);
    cmd
}

/// Runs a one-off step with its output in `log`; on failure shows the end of it.
fn run_logged(mut cmd: Command, log: &Path, what: &str) -> Res<()> {
    let out = log_file(log)?;
    let err = out.try_clone().map_err(|e| e.to_string())?;
    cmd.stdin(Stdio::null()).stdout(out).stderr(err);
    platform::hide_window(&mut cmd);
    let ok = cmd.status().is_ok_and(|s| s.success());
    if ok { Ok(()) } else { Err(format!("{what} failed. The end of {}:\n{}", log.display(), tail(log, 15))) }
}

fn tail(path: &Path, n: usize) -> String {
    let text = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].iter().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
}

// ---------------------------------------------------------------------------
// Network checks

fn port_in_use(port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300)).is_ok()
}

fn http_ok(port: u16, path: &str) -> bool {
    let Ok(mut s) = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_secs(2))
    else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(5)));
    if write!(s, "GET {path} HTTP/1.0\r\nHost: localhost\r\nConnection: close\r\n\r\n").is_err() {
        return false;
    }
    let mut head = [0u8; 16];
    let mut got = 0;
    while got < head.len() {
        match s.read(&mut head[got..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    head[..got].starts_with(b"HTTP/1.1 200") || head[..got].starts_with(b"HTTP/1.0 200")
}
