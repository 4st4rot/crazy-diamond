//! The mini window: total speed and progress, always on top.

use std::cell::RefCell;

use prism_core::model::Status;
use slint::ComponentHandle;

use crate::MiniWindow;
use crate::app::app;
use crate::i18n;

thread_local! {
    static MINI: RefCell<Option<MiniWindow>> = const { RefCell::new(None) };
}

pub fn toggle() {
    let open = MINI.with(|m| m.borrow().is_some());
    if open {
        if let Some(w) = MINI.with(|m| m.borrow_mut().take()) {
            let _ = w.hide();
        }
        return;
    }
    let w = match MiniWindow::new() {
        Ok(w) => w,
        Err(e) => return tracing::error!("mini window: {e}"),
    };
    w.on_show_main(crate::app::show_main);
    w.window().on_close_requested(|| {
        crate::app::later(|| MINI.with(|m| *m.borrow_mut() = None));
        slint::CloseRequestResponse::HideWindow
    });
    let _ = w.show();
    MINI.with(|m| *m.borrow_mut() = Some(w));
}

/// The line under the progress bar: how much is downloading, with the Russian agreement.
pub fn status_text(active: usize) -> String {
    if active == 0 {
        i18n::t("Nothing downloading")
    } else {
        i18n::tn("{count} downloading", active as i64, &[])
    }
}

/// Once a second, from the status bar timer.
pub fn update(speed: &str, active: usize) {
    MINI.with(|m| {
        let m = m.borrow();
        let Some(w) = m.as_ref() else { return };
        w.set_speed(speed.into());
        // Overall progress of what is running.
        let (mut done, mut total) = (0u64, 0u64);
        for i in app().core.bootstrap().items.iter().filter(|i| !i.trashed && i.status != Status::Completed) {
            if let Some(s) = i.size {
                done += i.downloaded.min(s);
                total += s;
            }
        }
        w.set_progress(if total > 0 { done as f32 / total as f32 } else { 0.0 });
        w.set_status(status_text(active).into());
    });
}

/// The language changed: the status line of an open mini window is said again. The speed and the
/// progress are numbers and stay as they are.
pub fn retranslate() {
    let active = app().list.active_count();
    MINI.with(|m| {
        if let Some(w) = m.borrow().as_ref() {
            w.set_status(status_text(active).into());
        }
    });
}

#[cfg(test)]
mod tests {
    use crate::mini;

    #[test]
    fn mini_status_pluralizes_in_both_languages() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        assert_eq!(mini::status_text(0), "Ничего не скачивается");
        assert_eq!(mini::status_text(1), "1 скачивается");
        assert_eq!(mini::status_text(2), "2 скачиваются");
        assert_eq!(mini::status_text(5), "5 скачиваются");
        // The cases where Russian leaves a bare `n % 10` behind: 11 is `many`, 21 is `one`.
        assert_eq!(mini::status_text(11), "11 скачиваются");
        assert_eq!(mini::status_text(21), "21 скачивается");
        crate::i18n::apply("en");
        assert_eq!(mini::status_text(0), "Nothing downloading");
        assert_eq!(mini::status_text(1), "1 downloading");
        assert_eq!(mini::status_text(2), "2 downloading");
    }
}
