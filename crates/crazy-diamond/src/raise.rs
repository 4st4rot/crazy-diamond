//! Linux: give focus to a main window that is already open. `show()` on a window that is already
//! up does nothing on Wayland: a client may not take focus by itself, so in a scrolling compositor
//! such as niri the window stays off screen. A tray click carries no activation token to pass on,
//! so this asks the compositor instead: niri through its IPC socket, and any other session by
//! hiding and showing the window again, which compositors treat as a new window and focus.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde_json::{Value, json};
use slint::ComponentHandle;

use crate::app::app;
use crate::i18n;

/// Called on the UI thread once the main window is known to be open already.
pub fn focus_main() {
    if std::env::var_os("NIRI_SOCKET").is_none() {
        return remap();
    }
    // The window's title is a word in the current language, so read it here, on the UI thread.
    let title = i18n::t("Crazy Diamond");
    std::thread::spawn(move || {
        if let Err(e) = niri_focus(&title) {
            tracing::debug!("niri focus: {e:#}");
            let _ = slint::invoke_from_event_loop(remap);
        }
    });
}

/// Unmap and map the window again. The compositor places it as a new window, in view and focused.
fn remap() {
    let main = &app().main;
    if !main.window().is_visible() {
        return;
    }
    let _ = main.hide();
    if let Err(e) = main.show() {
        tracing::warn!("show main window: {e}");
    }
}

fn niri_focus(title: &str) -> Result<()> {
    let reply = niri_request(&json!("Windows"))?;
    let id = pick_window(&reply["Windows"], std::process::id(), title).context("main window not in niri's list")?;
    niri_request(&json!({ "Action": { "FocusWindow": { "id": id } } }))?;
    Ok(())
}

/// One request on niri's socket: a JSON line out, a JSON line back, `{"Ok": …}` or `{"Err": …}`.
fn niri_request(request: &Value) -> Result<Value> {
    let path = std::env::var_os("NIRI_SOCKET").context("NIRI_SOCKET is not set")?;
    let mut stream = UnixStream::connect(path)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    let mut line = serde_json::to_string(request)?;
    line.push('\n');
    stream.write_all(line.as_bytes())?;
    let mut reply = String::new();
    BufReader::new(stream).read_line(&mut reply)?;
    let mut reply: Value = serde_json::from_str(&reply)?;
    match reply.get_mut("Ok") {
        Some(ok) => Ok(ok.take()),
        None => Err(anyhow!("niri refused: {}", reply.get("Err").unwrap_or(&reply))),
    }
}

/// Our main window among niri's windows: this process's, with the main window's title. The mini
/// progress window has the same title, so of several the largest wins.
fn pick_window(windows: &Value, pid: u32, title: &str) -> Option<u64> {
    let area = |w: &Value| {
        let size = &w["layout"]["window_size"];
        size[0].as_f64().unwrap_or(0.0) * size[1].as_f64().unwrap_or(0.0)
    };
    windows
        .as_array()?
        .iter()
        .filter(|w| w["pid"].as_u64() == Some(pid as u64) && w["title"].as_str() == Some(title))
        .max_by(|a, b| area(a).total_cmp(&area(b)))
        .and_then(|w| w["id"].as_u64())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_main_window_over_mini_and_other_apps() {
        let windows = json!([
            { "id": 1, "pid": 7, "title": "Crazy Diamond", "layout": { "window_size": [320, 90] } },
            { "id": 2, "pid": 7, "title": "Crazy Diamond", "layout": { "window_size": [1207, 850] } },
            { "id": 3, "pid": 7, "title": "Details · Crazy Diamond", "layout": { "window_size": [1600, 900] } },
            { "id": 4, "pid": 8, "title": "Crazy Diamond", "layout": { "window_size": [1920, 1080] } },
        ]);
        assert_eq!(pick_window(&windows, 7, "Crazy Diamond"), Some(2));
        assert_eq!(pick_window(&windows, 9, "Crazy Diamond"), None);
        assert_eq!(pick_window(&json!(null), 7, "Crazy Diamond"), None);
    }
}
