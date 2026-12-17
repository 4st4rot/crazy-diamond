//! The Hugging Face window: search models or open one by link, pick its files, download.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use prism_core::huggingface::{AddModel, Hit, Repo};
use slint::{ComponentHandle, Model, ModelRc, VecModel};

use crate::app::{app, pick_folder};
use crate::i18n;
use crate::rows::bytes;
use crate::{ModelWindow, PickRow};

struct State {
    window: ModelWindow,
    hits: Vec<Hit>,
    repo: Option<Repo>,
    checked: Vec<bool>,
    files: Rc<VecModel<PickRow>>,
    /// The line under the search field, kept as the fact it is said from, so that a language change
    /// says that fact again instead of replacing it with another.
    notice: Option<Notice>,
}

/// The line under the search field, as the fact it is said from.
#[derive(Clone)]
enum Notice {
    /// The last search found nothing.
    NoModels,
    /// The core could not answer: its words, already rendered, are shown as they came.
    Core(String),
    /// A model could not be added: the core's words follow this module's own sentence.
    AddFailed(String),
}

fn notice_text(notice: &Notice) -> String {
    match notice {
        Notice::NoModels => i18n::t("No models found"),
        Notice::Core(e) => e.clone(),
        Notice::AddFailed(e) => i18n::t_with("Could not add: {e}", &[("e", e.clone())]),
    }
}

/// Say the line the window keeps, or an empty one when it keeps none.
fn say_notice(s: &State) {
    let text = s.notice.as_ref().map(notice_text).unwrap_or_default();
    s.window.set_info(text.into());
}

/// Replace the window's line and keep the fact it is said from.
fn set_notice(s: &mut State, notice: Option<Notice>) {
    s.notice = notice;
    say_notice(s);
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    STATE.with(|s| s.borrow_mut().as_mut().map(f))
}

fn count(n: Option<u64>) -> String {
    match n {
        Some(n) if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1e6),
        Some(n) if n >= 1000 => format!("{:.1}k", n as f64 / 1e3),
        Some(n) => n.to_string(),
        None => "–".into(),
    }
}

/// How many of the model's files are picked and what they weigh. The agreement follows the total,
/// like the batch window's pick summary (`tn` counts the total).
pub fn summary_text(files: usize, total: usize, size: u64) -> String {
    i18n::tn(
        "{n} of {total} files · {size}",
        total as i64,
        &[("n", files.to_string()), ("total", total.to_string()), ("size", bytes(size))],
    )
}

/// A search result: the model's id and its figures. The figures are numbers and one technical tag.
fn hit_row(h: &Hit) -> PickRow {
    PickRow {
        checked: false,
        name: h.id.as_str().into(),
        detail: format!(
            "{}↓ {} · ♥ {}{}",
            h.pipeline_tag.as_ref().map(|t| format!("{t} · ")).unwrap_or_default(),
            count(h.downloads),
            count(h.likes),
            if h.gguf { " · GGUF" } else { "" }
        )
        .into(),
    }
}

fn summary(s: &State) {
    let Some(repo) = &s.repo else { return };
    let n = s.checked.iter().filter(|c| **c).count();
    let size: u64 = repo.files.iter().zip(&s.checked).filter(|(_, c)| **c).map(|(f, _)| f.size).sum();
    s.window.set_summary(summary_text(n, repo.files.len(), size).into());
}

fn show_repo(s: &mut State, repo: Repo) {
    let picked = &repo.suggestion.files;
    s.checked = repo.files.iter().map(|f| picked.is_empty() || picked.contains(&f.path)).collect();
    s.notice = None;
    // The panel's identity, written once, when the model is opened: the name it is shown under and
    // the destination as the core suggests it. The user owns the folder from here on.
    s.window.set_model_name(repo.id.as_str().into());
    s.window.set_folder(repo.folder.as_str().into());
    s.repo = Some(repo);
    render_repo(s);
}

/// The texts a re-render writes: the model's figures, its files with the ticks as they are, and how
/// many of them are picked. All three come from the stored model alone, so saying them again after a
/// language change cannot move the panel's identity or the folder the user typed.
struct RepoTexts {
    info: String,
    rows: Vec<PickRow>,
    summary: String,
}

fn repo_texts(repo: &Repo, checked: &[bool]) -> RepoTexts {
    let rows: Vec<PickRow> = repo
        .files
        .iter()
        .zip(checked)
        .map(|(f, c)| PickRow { checked: *c, name: f.path.as_str().into(), detail: bytes(f.size).into() })
        .collect();
    let mut info = format!("↓ {} · ♥ {}", count(repo.downloads), count(repo.likes));
    if let Some(t) = &repo.pipeline_tag {
        info += &format!(" · {t}");
    }
    if repo.gated {
        info += &i18n::t(" · gated (needs an access token in Settings › Hugging Face)");
    }
    let n = checked.iter().filter(|c| **c).count();
    let size: u64 = repo.files.iter().zip(checked).filter(|(_, c)| **c).map(|(f, _)| f.size).sum();
    RepoTexts { info, rows, summary: summary_text(n, repo.files.len(), size) }
}

/// Put the stored model's texts on screen and nothing else: this runs again on a language change, so
/// it must not write the panel's identity or the editable folder.
fn render_repo(s: &mut State) {
    let Some(repo) = &s.repo else { return };
    let texts = repo_texts(repo, &s.checked);
    s.files.set_vec(texts.rows);
    s.window.set_model_info(texts.info.into());
    s.window.set_summary(texts.summary.into());
}

fn looks_like_repo(q: &str) -> bool {
    q.contains("://") || q.contains("huggingface.co") || (q.split('/').count() == 2 && !q.contains(' '))
}

fn search() {
    let Some((q, w)) = with(|s| (s.window.get_query().trim().to_string(), s.window.as_weak())) else { return };
    if q.is_empty() {
        return;
    }
    if let Some(w) = w.upgrade() {
        w.set_busy(true);
        w.set_info("".into());
    }
    let _ = with(|s| s.notice = None);
    let core = app().core.clone();
    app().rt.spawn(async move {
        if looks_like_repo(&q) {
            let r = core.hf_repo(&q).await;
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    s.window.set_busy(false);
                    match r {
                        Ok(repo) => show_repo(s, repo),
                        Err(e) => set_notice(s, Some(Notice::Core(format!("{e:#}")))),
                    }
                });
            });
        } else {
            let r = core.hf_search(&q).await;
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    s.window.set_busy(false);
                    match r {
                        Ok(hits) => {
                            let rows: Vec<PickRow> = hits.iter().map(hit_row).collect();
                            if rows.is_empty() {
                                set_notice(s, Some(Notice::NoModels));
                            } else {
                                s.notice = None;
                            }
                            s.window.set_hits(ModelRc::new(VecModel::from(rows)));
                            s.window.set_model_name("".into());
                            s.hits = hits;
                        }
                        Err(e) => set_notice(s, Some(Notice::Core(format!("{e:#}")))),
                    }
                });
            });
        }
    });
}

/// Open the window, optionally with a model's name or link.
pub fn open(source: &str) {
    let exists = STATE.with(|s| s.borrow().is_some());
    if !exists {
        let w = match ModelWindow::new() {
            Ok(w) => w,
            Err(e) => return tracing::error!("model window: {e}"),
        };
        let files = Rc::new(VecModel::default());
        w.set_files(ModelRc::from(files.clone()));
        w.on_search(search);
        w.on_open_hit(|i| {
            let Some(id) = with(|s| s.hits.get(i as usize).map(|h| h.id.clone())).flatten() else { return };
            with(|s| s.window.set_query(id.into()));
            search();
        });
        w.on_back(|| {
            with(|s| {
                s.repo = None;
                s.window.set_model_name("".into());
            });
        });
        w.on_toggle(|i, on| {
            with(|s| {
                if let Some(c) = s.checked.get_mut(i as usize) {
                    *c = on;
                }
                if let Some(mut r) = s.files.row_data(i as usize) {
                    r.checked = on;
                    s.files.set_row_data(i as usize, r);
                }
                summary(s);
            });
        });
        w.on_browse(|| {
            let Some((start, weak)) = with(|s| (s.window.get_folder().to_string(), s.window.as_weak())) else { return };
            pick_folder(start, move |dir| {
                if let Some(w) = weak.upgrade() {
                    w.set_folder(dir.into());
                }
            });
        });
        w.on_download(|| {
            let Some(d) = with(|s| {
                let repo = s.repo.as_ref()?;
                let files: Vec<_> = repo.files.iter().zip(&s.checked).filter(|(_, c)| **c).map(|(f, _)| f.clone()).collect();
                (!files.is_empty()).then(|| AddModel {
                    kind: repo.kind,
                    id: repo.id.clone(),
                    sha: repo.sha.clone(),
                    files,
                    folder: PathBuf::from(s.window.get_folder().trim()),
                    mode: None,
                })
            })
            .flatten() else {
                return;
            };
            match app().core.hf_add(d) {
                Ok(n) => {
                    let text = i18n::tn("Added {count} model files to the Hugging Face queue", n as i64, &[]);
                    app().main.set_message(text.into());
                    close();
                }
                Err(e) => {
                    let e = format!("{e:#}");
                    with(|s| set_notice(s, Some(Notice::AddFailed(e))));
                }
            }
        });
        w.on_cancel(close);
        w.window().on_close_requested(|| {
            crate::app::later(close);
            slint::CloseRequestResponse::HideWindow
        });
        STATE.with(|s| {
            *s.borrow_mut() = Some(State {
                window: w,
                hits: Vec::new(),
                repo: None,
                checked: Vec::new(),
                files,
                notice: None,
            })
        });
    }
    with(|s| {
        let _ = s.window.show();
        if !source.is_empty() {
            s.window.set_query(source.into());
        }
    });
    if !source.is_empty() {
        search();
    }
}

fn close() {
    if let Some(s) = STATE.with(|s| s.borrow_mut().take()) {
        let _ = s.window.hide();
    }
}

/// The language changed: the model on screen's figures and files, the pick summary and the stored
/// line are said again from what the window keeps. The panel is rewritten only while it actually
/// shows a model — the hits list keys its fields too — and the model's name and the folder the user
/// chose are the open's business, not this one's. The hits' figures are not words of this module.
pub fn retranslate() {
    with(|s| {
        if !s.window.get_model_name().is_empty() {
            render_repo(s);
        }
        say_notice(s);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_core::huggingface::{RepoFile, RepoKind, Suggestion};

    /// A model as the core hands it to the window.
    fn repo_fixture(folder: &str) -> Repo {
        Repo {
            kind: RepoKind::Model,
            id: "owner/name".into(),
            sha: "0123456789abcdef".into(),
            revision: "main".into(),
            gated: true,
            private: false,
            downloads: Some(2_500),
            likes: Some(7),
            pipeline_tag: Some("text-generation".into()),
            library: None,
            gguf: false,
            files: vec![
                RepoFile { path: "model.safetensors".into(), size: 2048, sha256: None },
                RepoFile { path: "config.json".into(), size: 512, sha256: None },
            ],
            path: None,
            page_url: "https://huggingface.co/owner/name".into(),
            folder: folder.to_string(),
            suggestion: Suggestion::default(),
        }
    }

    fn row_texts(rows: &[PickRow]) -> Vec<(bool, String, String)> {
        rows.iter().map(|r| (r.checked, r.name.to_string(), r.detail.to_string())).collect()
    }

    /// The model window's summary and the grabber's finished line follow the language.
    #[test]
    fn model_and_grab_summary_follow_language() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        assert_eq!(summary_text(3, 10, 2048), "3 из 10 файлов · 2.0 KB");
        assert_eq!(summary_text(1, 1, 2048), "1 из 1 файла · 2.0 KB");
        assert_eq!(summary_text(2, 2, 2048), "2 из 2 файлов · 2.0 KB");
        assert_eq!(summary_text(5, 5, 2048), "5 из 5 файлов · 2.0 KB");
        assert_eq!(summary_text(3, 21, 2048), "3 из 21 файла · 2.0 KB");
        assert!(crate::grab::finished_text(2, 10, false).starts_with("Готово."));
        assert!(crate::grab::finished_text(2, 10, true).starts_with("Остановлено."));
        crate::i18n::apply("en");
        assert_eq!(summary_text(3, 10, 2048), "3 of 10 files · 2.0 KB");
        assert_eq!(summary_text(1, 1, 2048), "1 of 1 files · 2.0 KB");
        assert_eq!(summary_text(3, 21, 2048), "3 of 21 files · 2.0 KB");
        assert!(crate::grab::finished_text(2, 10, false).starts_with("Done."));
    }

    /// The gated line names the real Settings section and Hugging Face, not a section that does
    /// not exist in this window.
    #[test]
    fn gated_line_names_the_real_settings_section() {
        let _guard = crate::i18n::test_lock();
        let repo = repo_fixture("/home/jam/models/owner--name");
        crate::i18n::apply("ru");
        let info = repo_texts(&repo, &[true, true]).info;
        assert!(
            info.contains(" · с ограниченным доступом (нужен токен доступа в «Настройках» › Hugging Face)"),
            "{info}"
        );
        assert!(info.contains("Hugging Face"), "{info}");
        assert!(!info.contains("Модели ИИ"), "{info}");
        crate::i18n::apply("en");
        let info = repo_texts(&repo, &[true, true]).info;
        assert!(info.contains(" · gated (needs an access token in Settings › Hugging Face)"), "{info}");
    }

    /// A language change re-renders the panel's texts and nothing the user chose: the model's name
    /// and the folder typed into the box are written when a model is opened, and the texts a
    /// re-render builds come from the stored model alone, so a different folder never leaks into
    /// them and cannot be written back over the user's.
    #[test]
    fn rerender_keeps_the_folder_the_user_typed() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("en");
        let repo = repo_fixture("/home/jam/models/owner--name");
        let checked = vec![true, true];
        // What opening the model wrote, and what the user typed over it.
        let name_before = repo.id.clone();
        let folder_before = repo.folder.clone();
        let typed = "/home/jam/elsewhere";
        let before = repo_texts(&repo, &checked);
        // The language changes; the folder in the box is the user's, not the model's.
        crate::i18n::apply("ru");
        let first = repo_texts(&repo, &checked);
        assert_eq!(repo_texts(&repo, &checked).info, first.info, "a re-render is repeatable");
        let mut moved = repo.clone();
        moved.folder = typed.to_string();
        let second = repo_texts(&moved, &checked);
        // Nothing a re-render writes depends on the folder, so the panel's own folder stays.
        assert_eq!(first.info, second.info);
        assert_eq!(first.summary, second.summary);
        assert_eq!(row_texts(&first.rows), row_texts(&second.rows));
        assert_eq!(repo.id, name_before);
        assert_eq!(repo.folder, folder_before);
        assert!(!second.info.contains(typed) && !second.summary.contains(typed));
        // The words did change with the language.
        assert!(first.info.contains("с ограниченным доступом"), "{}", first.info);
        assert!(before.info.contains("gated"), "{}", before.info);
        crate::i18n::apply("en");
    }

    /// The line under the search field says the fact it is kept as, so a re-render cannot put one
    /// message where another was: an empty search, the core's own error, and a model that could not
    /// be added each say their own thing.
    #[test]
    fn notices_say_their_own_fact() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        assert_eq!(notice_text(&Notice::NoModels), "Модели не найдены");
        assert_eq!(notice_text(&Notice::AddFailed("HTTP 403".into())), "Не удалось добавить: HTTP 403");
        // The core's words are already rendered and are not said again in another language.
        assert_eq!(notice_text(&Notice::Core("no such host".into())), "no such host");
        crate::i18n::apply("en");
        assert_eq!(notice_text(&Notice::NoModels), "No models found");
        assert_eq!(notice_text(&Notice::AddFailed("HTTP 403".into())), "Could not add: HTTP 403");
    }
}
