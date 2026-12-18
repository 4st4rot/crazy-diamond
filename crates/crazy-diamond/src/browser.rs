//! Browser integration: the Crazy Diamond extension talks to `prism-native-host`, which talks
//! to the core's loopback IPC server. We register the host with the browsers and tell it where
//! this app is, so it can start us in the background.

use std::path::PathBuf;

use prism_core::manager::Core;
use prism_native_host::registration::{self, Browser, Locations, RegisterOptions};

use crate::app::app;
use crate::i18n;

/// `prism-native-host`, shipped next to our binary.
const HOST: &str = if cfg!(windows) { "prism-native-host.exe" } else { "prism-native-host" };

fn host_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|d| d.join(HOST)))
        .unwrap_or_else(|| PathBuf::from(HOST))
}

/// Write `<data dir>/crazy-diamond-app-path`, so the native host launches this copy of Crazy Diamond when a browser sends a link while we're not running.
pub fn remember_app_path(core: &Core) {
    let Ok(exe) = std::env::current_exe() else { return };
    let file = core.data_dir().join(prism_native_host::paths::APP_PATH_FILE_NAME);
    if let Err(e) = std::fs::write(&file, format!("{}\n", exe.display())) {
        tracing::warn!("write {}: {e}", file.display());
    }
}

/// Whether another Crazy Diamond already runs on this data folder, for instance one the browser
/// extension started in the tray. It is asked to show its window, unless we start in the background.
pub fn already_running(background: bool) -> bool {
    let msg = if background { r#"{"id":"start","type":"ping"}"# } else { r#"{"id":"start","type":"open"}"# };
    prism_native_host::control::client()
        .send(msg.as_bytes(), std::time::Duration::from_secs(5), false)
        .is_ok()
}

pub fn connect() {
    let host = host_path();
    let msg = if !host.exists() {
        let path = host.display().to_string();
        i18n::t_with("prism-native-host was not found next to Crazy Diamond ({path}).", &[("path", path)])
    } else {
        match registration::register(&RegisterOptions::new(&host)) {
            Ok(_) => i18n::t("Browsers connected."),
            Err(e) => {
                let e = e.to_string();
                i18n::t_with("Could not connect browsers: {e}", &[("e", e)])
            }
        }
    };
    app().main.set_message(msg.into());
    refresh_status();
}

/// The state of one browser, in the user's language. The browser's own name and the core's
/// details are data and stay as they are. A manifest that points at another install is a
/// registration we did not make, so it reads as such even when the two fields disagree.
pub fn browser_state_text(supported: bool, registered: bool, points_to_this_host: bool) -> String {
    if !supported {
        i18n::t("not supported (sandboxed)")
    } else if registered && points_to_this_host {
        i18n::t("connected")
    } else if registered || points_to_this_host {
        i18n::t("connected to another Prism install")
    } else {
        i18n::t("not connected")
    }
}

pub fn refresh_status() {
    let host = host_path();
    let list = registration::status(&Browser::ALL, &host, &Locations::default());
    let installed: Vec<_> = list.iter().filter(|b| b.installed).collect();
    let text = if installed.is_empty() {
        i18n::t("No supported browsers found.")
    } else {
        installed
            .iter()
            .map(|b| format!("{}: {}", b.name, browser_state_text(b.supported, b.registered, b.points_to_this_host)))
            .collect::<Vec<_>>()
            .join(" · ")
    };
    app().main.set_browser_status(text.into());
}

#[cfg(test)]
mod tests {
    use crate::browser;

    #[test]
    fn browser_known_statuses_translate_while_details_stay_plain() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        assert_eq!(browser::browser_state_text(true, true, true), "подключён");
        assert_eq!(browser::browser_state_text(true, false, true), "подключён к другой установке Prism");
        assert_eq!(browser::browser_state_text(true, false, false), "не подключён");
        assert_eq!(browser::browser_state_text(false, false, false), "не поддерживается (песочница)");
        assert_eq!(
            crate::i18n::t_with("Could not connect browsers: {e}", &[("e", "raw OS detail".into())]),
            "Не удалось подключить браузеры: raw OS detail"
        );
        crate::i18n::apply("en");
        assert_eq!(browser::browser_state_text(true, true, true), "connected");
    }
}
