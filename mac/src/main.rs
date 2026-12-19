mod ble;
mod install;
mod power;
mod state;

use anyhow::{Context, Result, bail};
use serde_json::Value;
use state::{Sessions, State};
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tokio::io::AsyncReadExt;
use tokio::net::UnixListener;
use tokio::sync::{mpsc, watch};

const CHECK: Duration = Duration::from_secs(5);
const MAX_MESSAGE: u64 = 4096;
const HELP: &str = "ticklaw run                      keep the watch up to date
ticklaw hook                     read a Claude Code event from the input
ticklaw send <state> [project]   show a state: sleeping, thinking, working, waiting, done, failed
ticklaw signal                   show the Bluetooth signal on the watch for 3 minutes
ticklaw install | uninstall      add or remove the Claude Code hooks";

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["run"] => run(),
        ["hook"] => {
            // A hook must never disturb Claude Code, so errors are ignored.
            let _ = hook();
            Ok(())
        }
        ["send", name] => send_state(name, ""),
        ["send", name, project] => send_state(name, project),
        ["signal"] => send(&serde_json::json!({ "signal": true })).context("ticklaw is not running"),
        ["install"] => {
            let program = std::env::current_exe()?;
            let program = program.to_str().context("the program path is not valid text")?;
            install::edit(&settings()?, |s| install::add(s, program))
        }
        ["uninstall"] => install::edit(&settings()?, install::remove),
        _ => bail!("{HELP}"),
    }
}

fn home() -> Result<PathBuf> {
    Ok(PathBuf::from(std::env::var("HOME").context("HOME is not set")?))
}

fn settings() -> Result<PathBuf> {
    Ok(home()?.join(".claude/settings.json"))
}

fn socket() -> Result<PathBuf> {
    Ok(home()?.join("Library/Application Support/ticklaw/socket"))
}

fn hook() -> Result<()> {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input)?;
    let root = std::env::var("CLAUDE_PROJECT_DIR").ok().filter(|r| !r.is_empty());
    match state::from_hook(&state::read(&input)?, root.as_deref()) {
        Some(message) => send(&message),
        None => Ok(()),
    }
}

fn send_state(name: &str, project: &str) -> Result<()> {
    let state = State::from_name(name).context(HELP)?;
    send(&state::message("manual", state, project)).context("ticklaw is not running")
}

fn send(message: &Value) -> Result<()> {
    let mut stream = UnixStream::connect(socket()?)?;
    stream.set_write_timeout(Some(Duration::from_secs(1)))?;
    stream.write_all(message.to_string().as_bytes())?;
    Ok(())
}

#[tokio::main(flavor = "multi_thread", worker_threads = 1)]
async fn run() -> Result<()> {
    let path = socket()?;
    std::fs::create_dir_all(path.parent().context("no folder for the socket")?)?;
    if UnixStream::connect(&path).is_ok() {
        bail!("ticklaw is already running");
    }
    let _ = std::fs::remove_file(&path);
    let listener = UnixListener::bind(&path)?;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;

    let mut sessions = Sessions::default();
    let screens = watch::Sender::new(sessions.screen(0));
    let (naps, nights) = mpsc::channel(1);
    power::watch(naps);
    let (tests, trials) = mpsc::channel(1);
    let mut bluetooth = tokio::spawn(ble::run(screens.clone(), nights, trials));
    let mut timer = tokio::time::interval(CHECK);
    loop {
        tokio::select! {
            connection = listener.accept() => {
                let mut text = String::new();
                let read = connection?.0.take(MAX_MESSAGE);
                tokio::pin!(read);
                let done = tokio::time::timeout(Duration::from_secs(1), read.read_to_string(&mut text)).await;
                if matches!(done, Ok(Ok(_))) && let Ok(message) = serde_json::from_str::<Value>(&text) {
                    if message["signal"] == true {
                        let _ = tests.try_send(());
                    } else {
                        sessions.apply(&message, Instant::now());
                    }
                }
            }
            _ = timer.tick() => sessions.expire(Instant::now()),
            result = &mut bluetooth => return result?,
        }
        let idle = idle();
        let buzzes = sessions.buzzes(idle, Instant::now());
        let screen = sessions.screen(buzzes);
        screens.send_if_modified(|old| old.update(screen, idle));
    }
}

/// Time since the last key press or mouse move.
fn idle() -> Duration {
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGEventSourceSecondsSinceLastEventType(source: i32, event: u32) -> f64;
    }
    const COMBINED_SESSION: i32 = 0;
    const ANY_INPUT: u32 = u32::MAX;
    // SAFETY: the function takes two plain numbers and returns one.
    let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(COMBINED_SESSION, ANY_INPUT) };
    Duration::try_from_secs_f64(seconds).unwrap_or_default()
}
