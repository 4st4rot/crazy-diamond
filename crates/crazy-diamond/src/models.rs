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
    /// The last search found nothing, so the window shows the "No models found" line.
    no_models: bool,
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

/// How many of the model's files are picked and what they weigh.
pub fn summary_text(files: usize, total: usize, size: u64) -> String {
    i18n::t_with(
        "{n} of {total} files · {size}",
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
    s.no_models = false;
    s.repo = Some(repo);
    render_repo(s);
}

/// Put the stored model on screen: its name, its figures and its files with the ticks as they are.
fn render_repo(s: &mut State) {
    let Some(repo) = &s.repo else { return };
    let rows: Vec<PickRow> = repo
        .files
        .iter()
        .zip(&s.checked)
        .map(|(f, c)| PickRow { checked: *c, name: f.path.as_str().into(), detail: bytes(f.size).into() })
        .collect();
    s.files.set_vec(rows);
    let w = &s.window;
    w.set_model_name(repo.id.as_str().into());
    w.set_folder(repo.folder.as_str().into());
    let mut info = format!("↓ {} · ♥ {}", count(repo.downloads), count(repo.likes));
    if let Some(t) = &repo.pipeline_tag {
        info += &format!(" · {t}");
    }
    if repo.gated {
        info += &i18n::t(" · gated (needs an access token in Settings › Hugging Face)");
    }
    w.set_model_info(info.into());
    summary(s);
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
    let core = app().core.clone();
    app().rt.spawn(async move {
        if looks_like_repo(&q) {
            let r = core.hf_repo(&q).await;
            let _ = slint::invoke_from_event_loop(move || {
                with(|s| {
                    s.window.set_busy(false);
                    match r {
                        Ok(repo) => show_repo(s, repo),
                        Err(e) => {
                            s.no_models = false;
                            s.window.set_info(format!("{e:#}").into());
                        }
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
                                s.no_models = true;
                                s.window.set_info(i18n::t("No models found").into());
                            } else {
                                s.no_models = false;
                            }
                            s.window.set_hits(ModelRc::new(VecModel::from(rows)));
                            s.window.set_model_name("".into());
                            s.hits = hits;
                        }
                        Err(e) => {
                            s.no_models = false;
                            s.window.set_info(format!("{e:#}").into());
                        }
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
                    with(|s| s.window.set_info(i18n::t_with("Could not add: {e}", &[("e", format!("{e:#}"))]).into()));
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
                no_models: false,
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

/// The language changed: the open window's summary, its figures' words and an empty search's line
/// are built again from what the window keeps. The hits' figures and the core's errors are not
/// words of this module, so they stay as they are.
pub fn retranslate() {
    with(|s| {
        if s.repo.is_some() {
            render_repo(s);
        } else if s.no_models {
            s.window.set_info(i18n::t("No models found").into());
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The model window's summary and the grabber's finished line follow the language.
    #[test]
    fn model_and_grab_summary_follow_language() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        assert!(summary_text(3, 10, 2048).starts_with("3 из 10 файлов · "));
        assert!(crate::grab::finished_text(2, 10, false).starts_with("Готово."));
        assert!(crate::grab::finished_text(2, 10, true).starts_with("Остановлено."));
        crate::i18n::apply("en");
        assert!(summary_text(3, 10, 2048).starts_with("3 of 10 files · "));
        assert!(crate::grab::finished_text(2, 10, false).starts_with("Done."));
    }
}
