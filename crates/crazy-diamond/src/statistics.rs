//! The Statistics page: totals, the last 30 days, sites and categories.

use slint::{ModelRc, VecModel};

use crate::app::app;
use crate::i18n;
use crate::rows::bytes;
use crate::{MainWindow, StatBar};

pub fn wire(main: &MainWindow) {
    main.on_show_statistics(load);
    main.on_clear_statistics(|| {
        if let Err(e) = app().core.clear_statistics() {
            let e = format!("{e:#}");
            let text = i18n::t_with("Could not clear the statistics: {e}", &[("e", e)]);
            app().main.set_message(text.into());
        }
        load();
    });
}

/// One row of a statistics list: the label as it comes from the core (a date, a host, a category
/// name), then the size and the number of files. The size keeps the Latin units of `rows::bytes`,
/// and the count needs no Russian agreement behind the "файлов:" colon.
fn bar_row(label: String, files: u64, b: u64, most: u64) -> StatBar {
    let value = i18n::t_with(
        "{size} · {files} files",
        &[("size", bytes(b)), ("files", files.to_string())],
    );
    StatBar {
        label: label.into(),
        value: value.into(),
        fraction: b as f32 / most as f32,
    }
}

/// The name of a statistics row: an empty host is the history's leftovers, shown as "Other".
fn host_label(key: &str) -> String {
    if key.is_empty() { i18n::t("Other") } else { key.to_string() }
}

fn bars(totals: impl Iterator<Item = (String, u64, u64)>) -> ModelRc<StatBar> {
    let list: Vec<(String, u64, u64)> = totals.collect();
    let most = list.iter().map(|t| t.2).max().unwrap_or(0).max(1);
    let rows: Vec<StatBar> = list.into_iter().map(|(label, files, b)| bar_row(label, files, b, most)).collect();
    ModelRc::new(VecModel::from(rows))
}

pub fn load() {
    let a = app();
    let m = &a.main;
    let stats = match a.core.statistics() {
        Ok(s) => s,
        Err(e) => {
            let e = format!("{e:#}");
            return m.set_message(i18n::t_with("Could not read the statistics: {e}", &[("e", e)]).into());
        }
    };
    m.set_st_total_bytes(bytes(stats.total.bytes).into());
    m.set_st_total_files(stats.total.files.to_string().into());
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    let t = stats.days.iter().find(|d| d.key == today);
    m.set_st_today(t.map(|d| bytes(d.bytes)).unwrap_or_else(|| "0 B".into()).into());

    // The last 30 days, empty ones too.
    let days = (0..30).rev().map(|ago| {
        let day = (chrono::Local::now() - chrono::Duration::days(ago)).format("%Y-%m-%d").to_string();
        let d = stats.days.iter().find(|d| d.key == day);
        (day, d.map(|d| d.files).unwrap_or(0), d.map(|d| d.bytes).unwrap_or(0))
    });
    m.set_st_days(bars(days));
    m.set_st_hosts(bars(stats.hosts.iter().map(|h| (host_label(&h.key), h.files, h.bytes))));
    let cats = a.list.categories();
    m.set_st_categories(bars(stats.categories.iter().map(|c| {
        (category_label(&cats, &c.key), c.files, c.bytes)
    })));
}

/// The label of a statistics category row: a built-in category is named as the sidebar names it
/// (translated while it keeps its canonical name), a renamed or user category as it is stored, and
/// an id this version does not know falls back to the stored key.
fn category_label(cats: &[prism_core::model::Category], key: &str) -> String {
    cats.iter()
        .find(|c| c.id == key)
        .map(crate::rows::category_display_name)
        .unwrap_or_else(|| key.to_string())
}

/// The Statistics page number: `ui/main.slint` sets `root.page = 3` for its nav item (the
/// `root.page == 3` selection test) and shows `StatisticsPage` under `if root.page == 3`.
const STATISTICS_PAGE: i32 = 3;

/// The language changed: the rows of an open Statistics page were built in the old language, so
/// they are built again. A page that is not shown reads them afresh when it is opened.
pub fn retranslate() {
    if app().main.get_page() == STATISTICS_PAGE {
        load();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_and_the_other_label_follow_the_language() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        assert_eq!(host_label(""), "Прочие");
        assert_eq!(host_label("example.com"), "example.com", "a host name is data");
        let row = bar_row("example.com".into(), 3, 1536, 1536);
        assert_eq!(row.label.as_str(), "example.com");
        assert_eq!(row.value.as_str(), "1.5 KB · файлов: 3");
        assert_eq!(row.fraction, 1.0);

        crate::i18n::apply("en");
        assert_eq!(host_label(""), "Other");
        assert_eq!(bar_row("example.com".into(), 3, 1536, 1536).value.as_str(), "1.5 KB · 3 files");
    }

    /// A statistics category row shows a built-in category as the sidebar does (translated while
    /// canonical), keeps a renamed or user category as stored, and falls back to the stored key
    /// for an id this version does not know.
    #[test]
    fn category_labels_follow_the_sidebar_rules() {
        use prism_core::model::Category;

        let _guard = crate::i18n::test_lock();
        let builtin = Category {
            id: "video".into(),
            name: "Video".into(),
            icon: "cat-video".into(),
            builtin: true,
            ..Category::default()
        };
        let renamed = Category { name: "Movies".into(), ..builtin.clone() };
        let custom = Category {
            id: "x".into(),
            name: "Video".into(),
            builtin: false,
            ..Category::default()
        };
        let cats = [builtin.clone(), renamed.clone(), custom.clone()];

        crate::i18n::apply("ru");
        assert_eq!(category_label(&cats, "video"), "Видео");
        assert_eq!(category_label(&[renamed], "video"), "Movies");
        assert_eq!(category_label(&[custom], "x"), "Video");
        assert_eq!(category_label(&cats, "unknown-id"), "unknown-id");

        crate::i18n::apply("en");
        assert_eq!(category_label(&cats, "video"), "Video");
        assert_eq!(category_label(&cats, "unknown-id"), "unknown-id");
    }
}
