//! The Settings page's buttons: export/import settings and the download list, update yt-dlp,
//! connect browsers.

use crate::app::app;
use crate::i18n;

fn say(msg: String) {
    let _ = slint::invoke_from_event_loop(move || app().main.set_message(msg.into()));
}

/// What an import reports: the number it added, with the Russian agreement of a count.
pub fn added_text(n: usize) -> String {
    i18n::tn("Added {count} downloads", n as i64, &[])
}

pub fn run(action: &str) {
    let a = app();
    let core = a.core.clone();
    match action {
        "connect-browsers" => crate::browser::connect(),
        "test-sound" => {
            let s = core.settings().sounds;
            let custom = s.custom_file("complete", &s.complete_sound).map(std::path::PathBuf::from);
            crate::sound::play("complete", &s.complete_sound, s.volume, custom);
        }
        "update-ytdlp" => {
            a.main.set_message(i18n::t("Updating yt-dlp…").into());
            a.rt.spawn(async move {
                say(match core.update_ytdlp().await {
                    Ok(v) => {
                        let version = match v.get("version").and_then(|v| v.as_str()) {
                            Some(version) => version.to_string(),
                            None => i18n::t("up to date"),
                        };
                        i18n::t_with("yt-dlp: {version}", &[("version", version)])
                    }
                    Err(e) => {
                        let e = format!("{e:#}");
                        i18n::t_with("Could not update yt-dlp: {e}", &[("e", e)])
                    }
                });
            });
        }
        "export-settings" | "export-list" => {
            let list = action == "export-list";
            let name = if list { "crazy-diamond-downloads.json" } else { "crazy-diamond-settings.json" };
            a.rt.spawn(async move {
                let Some(file) = rfd::AsyncFileDialog::new().set_file_name(name).save_file().await else { return };
                let text = if list { core.export_list() } else { core.export_settings() };
                say(match text.and_then(|t| Ok(std::fs::write(file.path(), t)?)) {
                    Ok(()) => {
                        let path = file.path().display().to_string();
                        i18n::t_with("Saved {path}", &[("path", path)])
                    }
                    Err(e) => {
                        let e = format!("{e:#}");
                        i18n::t_with("Could not export: {e}", &[("e", e)])
                    }
                });
            });
        }
        "import-settings" | "import-list" => {
            let list = action == "import-list";
            a.rt.spawn(async move {
                let Some(file) = rfd::AsyncFileDialog::new().pick_file().await else { return };
                let text = match std::fs::read_to_string(file.path()) {
                    Ok(t) => t,
                    Err(e) => {
                        let e = e.to_string();
                        return say(i18n::t_with("Could not read the file: {e}", &[("e", e)]));
                    }
                };
                say(if list {
                    match core.import_list(&text) {
                        Ok(n) => added_text(n),
                        Err(e) => {
                            let e = format!("{e:#}");
                            i18n::t_with("Could not import: {e}", &[("e", e)])
                        }
                    }
                } else {
                    match core.import_settings(&text) {
                        Ok(_) => i18n::t("Settings imported"),
                        Err(e) => {
                            let e = format!("{e:#}");
                            i18n::t_with("Could not import: {e}", &[("e", e)])
                        }
                    }
                });
            });
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use crate::backup;

    #[test]
    fn statistics_and_backup_visible_messages_translate() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        assert_eq!(
            crate::i18n::t_with("Could not clear the statistics: {e}", &[("e", "denied".into())]),
            "Не удалось очистить статистику: denied"
        );
        assert_eq!(backup::added_text(2), "Добавлено 2 скачивания");
        // 5 is `many` in Russian, not `few`: `few` is for numbers whose last digit is 2–4,
        // except 12–14 (modulo 100).
        assert_eq!(backup::added_text(5), "Добавлено 5 скачиваний");
        // The tens and the teens turn on the modulo-100 clauses: 11 is `many` (a `n % 10 == 1`
        // rule would say `one`), 12 is `many` (a `n % 10 in 2..=4` rule would say `few`), and 21
        // is `one` (a bare `n == 1` rule would say `many`).
        assert_eq!(backup::added_text(11), "Добавлено 11 скачиваний");
        assert_eq!(backup::added_text(12), "Добавлено 12 скачиваний");
        assert_eq!(backup::added_text(21), "Добавлено 21 скачивание");
        assert_eq!(crate::i18n::t("Settings imported"), "Настройки импортированы");
        crate::i18n::apply("en");
        assert_eq!(backup::added_text(2), "Added 2 downloads");
    }
}
