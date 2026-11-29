//! Whether the focused Hyprland workspace is empty, kept up to date from the compositor's event
//! socket on a small thread of its own. Floating windows don't count, lyrics can sit around them,
//! unless one is fullscreen.

use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use futures::channel::mpsc::UnboundedSender;
use serde_json::Value;

/// Where this Hyprland session keeps its sockets, when running under Hyprland.
pub fn sockets() -> Option<PathBuf> {
    let signature = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let dir = PathBuf::from(runtime).join("hypr").join(signature);
    dir.join(".socket2.sock").exists().then_some(dir)
}

fn ask(dir: &Path, command: &str) -> Option<Value> {
    let mut stream = UnixStream::connect(dir.join(".socket.sock")).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(1))).ok()?;
    stream.write_all(command.as_bytes()).ok()?;
    let mut answer = String::new();
    stream.read_to_string(&mut answer).ok()?;
    serde_json::from_str(&answer).ok()
}

/// True when the focused workspace has no tiled or fullscreen window and no special workspace
/// covers it.
pub fn empty(dir: &Path) -> Option<bool> {
    let monitors = ask(dir, "j/monitors")?;
    let focused = monitors
        .as_array()?
        .iter()
        .find(|monitor| monitor.get("focused").and_then(Value::as_bool) == Some(true))?;
    let special = focused
        .get("specialWorkspace")
        .and_then(|special| special.get("id"))
        .and_then(Value::as_i64)
        .unwrap_or(0);
    if special != 0 {
        return Some(false);
    }
    let workspace = focused
        .get("activeWorkspace")
        .and_then(|workspace| workspace.get("id"))
        .and_then(Value::as_i64)?;
    let clients = ask(dir, "j/clients")?;
    let tiled = clients
        .as_array()?
        .iter()
        .filter(|client| {
            let on = client
                .get("workspace")
                .and_then(|workspace| workspace.get("id"))
                .and_then(Value::as_i64)
                == Some(workspace);
            let floating = client
                .get("floating")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            // a floating window covering the screen, like many games, hides the desktop too
            let fullscreen = client
                .get("fullscreen")
                .and_then(Value::as_i64)
                .unwrap_or(0)
                != 0;
            let mapped = client
                .get("mapped")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let hidden = client
                .get("hidden")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            // Sonora's own window shows the lyrics already, and two views of them would share
            // one UI thread, so it covers the desktop even floating
            let ours = client.get("class").and_then(Value::as_str) == Some("sonora");
            on && (!floating || fullscreen || ours) && mapped && !hidden
        })
        .count();
    Some(tiled == 0)
}

const EVENTS: &[&str] = &[
    "workspace",
    "workspacev2",
    "focusedmon",
    "focusedmonv2",
    "openwindow",
    "closewindow",
    "movewindow",
    "movewindowv2",
    "changefloatingmode",
    "activespecial",
    "activespecialv2",
    "fullscreen",
    "destroyworkspace",
];

/// Sends whether the focused workspace is empty now, then again every time it changes.
pub fn watch(dir: PathBuf, sender: UnboundedSender<bool>) {
    let spawned = thread::Builder::new()
        .name("hyprland-workspaces".into())
        .spawn(move || {
            let mut last: Option<bool> = None;
            let mut tell = |now: Option<bool>| -> bool {
                match now {
                    Some(now) if last != Some(now) => {
                        last = Some(now);
                        sender.unbounded_send(now).is_ok()
                    }
                    _ => !sender.is_closed(),
                }
            };
            loop {
                if !tell(empty(&dir)) {
                    return;
                }
                let Ok(stream) = UnixStream::connect(dir.join(".socket2.sock")) else {
                    thread::sleep(Duration::from_secs(2));
                    continue;
                };
                for line in BufReader::new(stream).lines() {
                    let Ok(line) = line else {
                        break;
                    };
                    let event = line.split(">>").next().unwrap_or_default();
                    if !EVENTS.contains(&event) {
                        continue;
                    }
                    if !tell(empty(&dir)) {
                        return;
                    }
                    // a closing window can still be listed for a moment, so look once more
                    thread::sleep(Duration::from_millis(140));
                    if !tell(empty(&dir)) {
                        return;
                    }
                }
                thread::sleep(Duration::from_secs(1));
            }
        });
    if let Err(error) = spawned {
        log::warn!("desktop lyrics: cannot watch workspaces: {error}");
    }
}
