//! What differs between Windows and the rest: hidden child windows, a job
//! object that takes every child down with the launcher, the console's close
//! button, and opening the app window.

use std::{
    path::PathBuf,
    process::Command,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

/// Set when the person asks to stop (Ctrl+C, closing the window, `q`).
pub static STOP: AtomicBool = AtomicBool::new(false);
/// Set by the main loop once everything is stopped.
pub static STOPPED: AtomicBool = AtomicBool::new(false);

pub const EXE: &str = if cfg!(windows) { ".exe" } else { "" };

/// Background processes get no console window of their own.
pub fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

pub fn set_title(title: &str) {
    #[cfg(windows)]
    {
        let wide: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
        // SAFETY: a NUL-terminated UTF-16 string that outlives the call.
        unsafe { windows_sys::Win32::System::Console::SetConsoleTitleW(wide.as_ptr()) };
    }
    #[cfg(not(windows))]
    let _ = title;
}

/// Windows: put the launcher in a job object that kills every process it
/// started when the launcher ends, however it ends. Browsers are started
/// outside it (see `open_app`).
pub fn kill_children_on_exit() {
    #[cfg(windows)]
    // SAFETY: plain Win32 calls with valid arguments; the job handle is kept
    // open for the life of the process on purpose.
    unsafe {
        use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const info).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        AssignProcessToJobObject(job, GetCurrentProcess());
    }
}

/// Ctrl+C and the window's close button ask everything to stop. Closing the
/// window gives a program about five seconds, so the handler waits (up to
/// 4.5 s) for the database to shut down cleanly before Windows ends us.
pub fn on_stop_request() {
    #[cfg(windows)]
    {
        use windows_sys::Win32::{Foundation::BOOL, System::Console::*};
        unsafe extern "system" fn handler(event: u32) -> BOOL {
            STOP.store(true, std::sync::atomic::Ordering::SeqCst);
            if matches!(event, CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT) {
                let end = Instant::now() + Duration::from_millis(4500);
                while !STOPPED.load(std::sync::atomic::Ordering::SeqCst) && Instant::now() < end {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            1
        }
        // SAFETY: registers a handler with the right signature for the process lifetime.
        unsafe { SetConsoleCtrlHandler(Some(handler), 1) };
    }
    #[cfg(not(windows))]
    {
        let _ = (Duration::ZERO, Instant::now());
    }
}

/// Opens the app in its own window (Edge or Chrome app mode, like a desktop
/// program), or in the default browser.
pub fn open_app(url: &str) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
        let mut candidates = Vec::new();
        for var in ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(base) = std::env::var_os(var).map(PathBuf::from) {
                candidates.push(base.join(r"Microsoft\Edge\Application\msedge.exe"));
                candidates.push(base.join(r"Google\Chrome\Application\chrome.exe"));
            }
        }
        for exe in candidates.into_iter().filter(|p| p.is_file()) {
            let started =
                Command::new(exe).arg(format!("--app={url}")).creation_flags(CREATE_BREAKAWAY_FROM_JOB).spawn();
            if started.is_ok() {
                return;
            }
        }
        let _ = Command::new("cmd")
            .args(["/c", "start", "", url])
            .creation_flags(CREATE_BREAKAWAY_FROM_JOB | 0x0800_0000)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        if Command::new(opener).arg(url).spawn().is_err() {
            println!("  Open {url} in your browser.");
        }
        let _ = PathBuf::new();
    }
}

/// Ends another process by id (used by `--stop`).
pub fn kill_pid(pid: u32) -> bool {
    let mut cmd = if cfg!(windows) {
        let mut c = Command::new("taskkill");
        c.args(["/PID", &pid.to_string(), "/F"]);
        c
    } else {
        let mut c = Command::new("kill");
        c.arg(pid.to_string());
        c
    };
    hide_window(&mut cmd);
    cmd.output().is_ok_and(|o| o.status.success())
}
