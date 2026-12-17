//! The Media tools page: convert, make smaller, zip.

use std::cell::RefCell;
use std::path::PathBuf;

use prism_core::media::{JobState, MediaJob, MediaOp, MediaRequest, Quality, Target};
use slint::{ModelRc, SharedString, VecModel};

use crate::app::app;
use crate::i18n;
use crate::rows::bytes;
use crate::{JobRow, MainWindow};

const TARGETS: [(Target, &str); 11] = [
    (Target::Mp4, "MP4 video"),
    (Target::Webm, "WebM video"),
    (Target::Gif, "GIF"),
    (Target::Mp3, "MP3"),
    (Target::M4a, "M4A"),
    (Target::Wav, "WAV"),
    (Target::Flac, "FLAC"),
    (Target::Ogg, "OGG"),
    (Target::Jpg, "JPG"),
    (Target::Png, "PNG"),
    (Target::Webp, "WebP"),
];
const PRESETS: [(&str, u64); 3] = [("Discord", 20), ("E-mail", 25), ("WhatsApp", 16)];

thread_local! {
    static FILES: RefCell<Vec<PathBuf>> = RefCell::default();
}

/// A target's name as the "To" list shows it: only the two video names are words; the rest are
/// format names (GIF, MP3, …) that read the same in every language.
fn target_label(name: &str) -> String {
    match name {
        "MP4 video" => i18n::t("MP4 video"),
        "WebM video" => i18n::t("WebM video"),
        other => other.to_string(),
    }
}

/// A preset's name as a job row shows it. The stored label also goes into the result's file name,
/// so it stays as it is — except the presets whose names are ordinary words.
fn preset_label(label: &str) -> String {
    match label {
        "E-mail" => i18n::t("E-mail"),
        "smaller" => i18n::t("smaller"),
        other => other.to_string(),
    }
}

fn show_files() {
    let names: Vec<SharedString> = FILES.with(|f| f.borrow().iter().map(|p| p.display().to_string().into()).collect());
    app().main.set_t_files(ModelRc::new(VecModel::from(names)));
}

/// The "To" list, in the order of `TARGETS`.
fn show_targets() {
    let names: Vec<SharedString> = TARGETS.iter().map(|(_, name)| SharedString::from(target_label(name))).collect();
    app().main.set_t_targets(ModelRc::new(VecModel::from(names)));
}

/// Open the page with these files (from the list's right-click menu).
pub fn open_with(paths: Vec<PathBuf>) {
    FILES.with(|f| *f.borrow_mut() = paths);
    show_files();
    app().main.set_page(5);
}

fn job_row(j: &MediaJob) -> JobRow {
    let what = match &j.op {
        MediaOp::Convert { target, .. } => i18n::t_with("to {format}", &[("format", target.ext().to_uppercase())]),
        // The custom shrink preset's stored label is the word "smaller", not a named preset: show
        // the word itself, not "smaller (smaller)".
        MediaOp::Shrink { label, .. } if label == "smaller" => i18n::t("smaller"),
        MediaOp::Shrink { label, .. } => {
            i18n::t_with("smaller ({label})", &[("label", preset_label(label))])
        }
        MediaOp::Zip => "ZIP".to_string(),
    };
    let status = status_text(j);
    JobRow {
        id: j.id.as_str().into(),
        name: format!("{} · {what}", j.name).into(),
        status: status.into(),
        progress: if j.state == JobState::Done { 1.0 } else { j.progress.unwrap_or(0.0) as f32 },
        tone: match j.state {
            JobState::Failed => 2,
            JobState::Cancelled => 3,
            _ => 0,
        },
        running: !j.state.finished(),
        done: j.state == JobState::Done,
    }
}

/// The word of a state, without the figures or the reason the row adds to it.
pub fn status_label(state: &JobState) -> String {
    match state {
        JobState::Queued => i18n::t("Waiting"),
        JobState::Preparing => i18n::t("Getting ready…"),
        JobState::Running => i18n::t("Working"),
        JobState::Done => i18n::t("Done"),
        JobState::Failed => i18n::t("Failed"),
        JobState::Cancelled => i18n::t("Cancelled"),
    }
}

/// A job's line under its name: the word of its state, and the figures or ffmpeg's words with it.
fn status_text(j: &MediaJob) -> String {
    match j.state {
        JobState::Running => {
            let percent = (j.progress.unwrap_or(0.0) * 100.0).round();
            i18n::t_with("Working · {percent}%", &[("percent", format!("{percent}"))])
        }
        JobState::Done => match j.after {
            Some(after) => i18n::t_with(
                "Done · {before} → {after}",
                &[("before", bytes(j.before)), ("after", bytes(after))],
            ),
            None => status_label(&j.state),
        },
        JobState::Failed => match j.problem {
            Some(problem) => i18n::t_with("Failed: {e}", &[("e", problem_text(problem))]),
            None => match &j.detail {
                Some(detail) => format!("{}: {detail}", status_label(&j.state)),
                None => status_label(&j.state),
            },
        },
        JobState::Queued | JobState::Preparing | JobState::Cancelled => status_label(&j.state),
    }
}

fn problem_text(p: prism_core::media::MediaProblem) -> String {
    use prism_core::media::MediaProblem::*;
    match p {
        Unreadable => i18n::t("the file can't be read"),
        Heic => i18n::t("this HEIC photo needs a newer ffmpeg"),
        NoAudio => i18n::t("the video has no sound"),
        TooLong => i18n::t("too long for that size"),
        AlreadySmall => i18n::t("it is already under that size"),
        OverTarget => i18n::t("still over the size after a second try"),
        #[allow(unreachable_patterns)]
        _ => i18n::t("ffmpeg could not do it"),
    }
}

pub fn refresh_jobs() {
    let a = app();
    let mut jobs = a.core.media_jobs();
    jobs.sort_by(|x, y| y.created_at.cmp(&x.created_at));
    let rows: Vec<JobRow> = jobs.iter().map(job_row).collect();
    a.main.set_t_jobs(ModelRc::new(VecModel::from(rows)));
}

pub fn wire(main: &MainWindow) {
    show_targets();
    refresh_jobs();
    main.on_t_add_files(|| {
        app().rt.spawn(async move {
            let Some(files) = rfd::AsyncFileDialog::new().pick_files().await else { return };
            let paths: Vec<PathBuf> = files.iter().map(|f| f.path().to_path_buf()).collect();
            let _ = slint::invoke_from_event_loop(move || {
                FILES.with(|f| f.borrow_mut().extend(paths));
                show_files();
            });
        });
    });
    main.on_t_clear_files(|| {
        FILES.with(|f| f.borrow_mut().clear());
        show_files();
    });
    main.on_t_mode_changed(|| {});
    main.on_t_run(|| {
        let a = app();
        let m = &a.main;
        let paths = FILES.with(|f| f.borrow().clone());
        if paths.is_empty() {
            return;
        }
        let req = match m.get_t_mode() {
            0 => MediaRequest::Convert {
                paths,
                target: TARGETS[m.get_t_target().clamp(0, 10) as usize].0,
                quality: if m.get_t_high() { Quality::High } else { Quality::Standard },
            },
            1 => {
                let (label, mb) = match PRESETS.get(m.get_t_preset() as usize) {
                    Some((l, mb)) => (l.to_string(), *mb),
                    None => ("smaller".to_string(), m.get_t_custom_mb().max(1) as u64),
                };
                MediaRequest::Shrink { paths, target_bytes: mb * 1024 * 1024, label }
            }
            _ => MediaRequest::Zip { paths },
        };
        match a.core.media_start(req) {
            Ok(_) => {
                FILES.with(|f| f.borrow_mut().clear());
                show_files();
                refresh_jobs();
            }
            Err(e) => m.set_message(i18n::t_with("Could not start: {e}", &[("e", format!("{e:#}"))]).into()),
        }
    });
    main.on_t_cancel_job(|id| app().core.media_cancel(&id));
    main.on_t_reveal_job(|id| {
        let a = app();
        if let Some(out) = a.core.media_jobs().into_iter().find(|j| j.id == id.as_str()).and_then(|j| j.output)
            && let Some(dir) = out.parent()
        {
            crate::app::open_folder(dir);
        }
    });
    main.on_t_clear_jobs(|| {
        app().core.media_clear();
        refresh_jobs();
    });
}

/// The language changed: the "To" list and the job rows are said again. The presets of the "For"
/// list are the Slint file's own `@tr` strings and follow the language by themselves.
pub fn retranslate() {
    show_targets();
    refresh_jobs();
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_core::media::MediaProblem;

    fn job(state: JobState) -> MediaJob {
        MediaJob {
            id: "1".into(),
            op: MediaOp::Zip,
            inputs: Vec::new(),
            name: "clip.mp4.zip".into(),
            output: None,
            state,
            progress: None,
            retrying: false,
            problem: None,
            detail: None,
            before: 0,
            after: None,
            created_at: 0,
            started_at: None,
            finished_at: None,
        }
    }

    /// The job rows' words follow the language; the figures and the file names do not.
    #[test]
    fn media_job_status_follows_language() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        assert_eq!(status_label(&prism_core::media::JobState::Queued), "Ожидание");
        assert_eq!(status_label(&prism_core::media::JobState::Cancelled), "Отменено");
        assert_eq!(status_label(&prism_core::media::JobState::Failed), "Сбой");
        assert_eq!(target_label("MP4 video"), "Видео MP4");
        assert_eq!(target_label("GIF"), "GIF");
        assert_eq!(preset_label("E-mail"), "Почта");
        assert_eq!(preset_label("Discord"), "Discord");
        assert_eq!(preset_label("smaller"), "меньше");
        crate::i18n::apply("en");
        assert_eq!(status_label(&prism_core::media::JobState::Queued), "Waiting");
        assert_eq!(status_label(&prism_core::media::JobState::Cancelled), "Cancelled");
        assert_eq!(target_label("MP4 video"), "MP4 video");
        assert_eq!(preset_label("E-mail"), "E-mail");
        assert_eq!(preset_label("smaller"), "smaller");
    }

    /// A custom shrink job shows the word itself, not "smaller (smaller)"; a named preset keeps
    /// its "smaller (name)" shape. The stored label is never changed, since it names the output.
    #[test]
    fn shrink_job_rows_name_presets_and_custom() {
        let _guard = crate::i18n::test_lock();
        let custom = MediaJob {
            op: MediaOp::Shrink { target_bytes: 1_048_576, label: "smaller".into() },
            ..job(JobState::Done)
        };
        let preset = MediaJob {
            op: MediaOp::Shrink { target_bytes: 25_000_000, label: "E-mail".into() },
            ..job(JobState::Done)
        };
        crate::i18n::apply("ru");
        assert_eq!(job_row(&custom).name.as_str(), "clip.mp4.zip · меньше");
        assert_eq!(job_row(&preset).name.as_str(), "clip.mp4.zip · меньше (Почта)");
        crate::i18n::apply("en");
        assert_eq!(job_row(&custom).name.as_str(), "clip.mp4.zip · smaller");
        assert_eq!(job_row(&preset).name.as_str(), "clip.mp4.zip · smaller (E-mail)");
    }

    /// A job's line: the figure while it works, both sizes when it is done, the reason when it
    /// failed — every word translated, every number as it is.
    #[test]
    fn media_job_lines_follow_language() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        let mut running = job(JobState::Running);
        running.progress = Some(0.42);
        assert_eq!(status_text(&running), "Работа · 42%");
        let mut done = job(JobState::Done);
        done.before = 2_000_000;
        done.after = Some(1_048_576);
        assert_eq!(status_text(&done), "Готово · 1.9 MB → 1.0 MB");
        let mut failed = job(JobState::Failed);
        failed.problem = Some(MediaProblem::NoAudio);
        assert_eq!(status_text(&failed), "Сбой: в видео нет звука");
        // ffmpeg's own words are the engine's, not this UI's: the word in front of them is ours.
        let mut failed = job(JobState::Failed);
        failed.detail = Some("Invalid data found".into());
        assert_eq!(status_text(&failed), "Сбой: Invalid data found");
        crate::i18n::apply("en");
        assert_eq!(status_text(&running), "Working · 42%");
        assert_eq!(status_text(&done), "Done · 1.9 MB → 1.0 MB");
        assert_eq!(status_text(&failed), "Failed: Invalid data found");
    }
}
