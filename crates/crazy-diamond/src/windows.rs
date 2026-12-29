//! Secondary windows: "Download file", details, and "Download video"; plus the main window's
//! download-list callbacks that open them.

use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use prism_core::events::{CaptureInfo, VideoCapture};
use prism_core::manager::{CaptureDecision, NewItem, StartMode, VideoDecision, VideoEntry};
use prism_core::model::{ItemKind, SegmentInfo, Status};
use prism_core::settings::{ConnectionSpeedColors, Settings};
use prism_core::settings::ConflictAction;
use serde_json::{Value, json};
use slint::{CloseRequestResponse, ComponentHandle, ModelRc, VecModel};

use crate::app::{CaptureState, VideoState, ZipInfo, app, later, open_folder, pick_folder};
use crate::i18n;
use crate::rows;
use crate::{CaptureWindow, DetailsWindow, MainWindow, Segment, VideoChoice, VideoWindow};

// ---------------------------------------------------------------- main window list

pub fn wire_main(main: &MainWindow) {
    main.on_add_url(|text| {
        let a = app();
        let links: Vec<&str> = text.split_whitespace().collect();
        if links.len() > 1 {
            return crate::lists::batch_from_text(&text);
        }
        let Some(url) = links.first() else { return };
        if url.starts_with("magnet:") || url.to_ascii_lowercase().ends_with(".torrent") {
            return crate::lists::open_torrent(url);
        }
        // Opens the "Download file" window through CaptureRequested (or adds it directly when
        // the user turned that window off).
        a.core.capture(NewItem { url: url.to_string(), ..NewItem::default() }, Default::default());
    });
    main.on_add_video(|text| {
        let a = app();
        for url in text.split_whitespace() {
            a.core.open_video(url.to_string(), None, Vec::new(), None);
        }
    });
    main.on_start(|id| app().core.start_items(&[id.to_string()]));
    main.on_pause(|id| app().core.pause_items(&[id.to_string()]));
    main.on_pause_all(|| app().core.pause_all());
    main.on_resume_all(|| app().core.resume_all());
    main.window().on_close_requested(|| {
        if !app().core.settings().general.close_to_tray {
            let _ = slint::quit_event_loop();
        }
        CloseRequestResponse::HideWindow
    });
}

// ---------------------------------------------------------------- "Download file"

pub fn open_capture(info: CaptureInfo) {
    let a = app();
    if a.captures.borrow().contains_key(&info.id) {
        return update_capture(info);
    }
    let w = match CaptureWindow::new() {
        Ok(w) => w,
        Err(e) => return tracing::error!("capture window: {e}"),
    };
    let id = info.id.clone();
    w.set_url(info.url.as_str().into());
    w.set_file_name(info.file_name.as_str().into());
    w.set_folder(info.save_dir.display().to_string().into());
    fill_capture(&w, &info);

    let i = id.clone();
    w.on_start(move || confirm_capture(&i, StartMode::Now));
    let i = id.clone();
    w.on_later(move || confirm_capture(&i, StartMode::Later));
    let i = id.clone();
    w.on_cancel(move || close_capture(&i, true));
    let weak = w.as_weak();
    w.on_browse(move || {
        let Some(w) = weak.upgrade() else { return };
        let weak = weak.clone();
        pick_folder(w.get_folder().to_string(), move |dir| {
            if let Some(w) = weak.upgrade() {
                w.set_folder(dir.into());
            }
        });
    });
    let i = id.clone();
    let weak = w.as_weak();
    w.set_is_zip(info.file_name.to_ascii_lowercase().ends_with(".zip"));
    let zi = id.clone();
    let zweak = w.as_weak();
    w.on_look_inside(move || {
        let Some(w) = zweak.upgrade() else { return };
        w.set_zip_open(true);
        w.set_zip_loading(true);
        let (core, i, weak) = (app().core.clone(), zi.clone(), zweak.clone());
        let said = zi.clone();
        app().rt.spawn(async move {
            let r = core.zip_contents(&i).await;
            let _ = weak.upgrade_in_event_loop(move |w| {
                w.set_zip_loading(false);
                match r {
                    Ok(files) => {
                        let rows: Vec<crate::ZipRow> = files
                            .iter()
                            .map(|f| crate::ZipRow {
                                index: f.index as i32,
                                path: f.path.as_str().into(),
                                size: rows::bytes(f.size).into(),
                                can_get: f.extractable && !f.encrypted,
                            })
                            .collect();
                        w.set_zip_files(ModelRc::new(VecModel::from(rows)));
                    }
                    Err(e) => set_zip_info(&said, ZipInfo::Raw(e.to_string())),
                }
            });
        });
    });
    let zi = id.clone();
    let zweak = w.as_weak();
    w.on_get_file(move |index| {
        let Some(w) = zweak.upgrade() else { return };
        let dir = std::path::PathBuf::from(w.get_folder().trim());
        set_zip_info(&zi, ZipInfo::Loading);
        let (core, i, weak) = (app().core.clone(), zi.clone(), zweak.clone());
        let said = zi.clone();
        app().rt.spawn(async move {
            let r = core.extract_zip_file(&i, index as u32, &dir).await;
            let _ = weak.upgrade_in_event_loop(move |_w| match r {
                Ok(p) => set_zip_info(&said, ZipInfo::Saved(p)),
                Err(e) => set_zip_info(&said, ZipInfo::Failed(e.to_string())),
            });
        });
    });
    w.on_retry_auth(move || {
        let Some(w) = weak.upgrade() else { return };
        let user = w.get_username().to_string();
        let pass = w.get_password().to_string();
        app().core.reprobe_capture(&i, Some(user), Some(pass));
    });
    let i = id.clone();
    w.window().on_close_requested(move || {
        close_capture(&i, true);
        CloseRequestResponse::HideWindow
    });
    if let Err(e) = w.show() {
        tracing::error!("show capture window: {e}");
    }
    a.captures.borrow_mut().insert(
        id,
        CaptureState {
            window: w,
            shown_name: info.file_name.clone(),
            shown_dir: info.save_dir.display().to_string(),
            info,
            zip_info: ZipInfo::None,
        },
    );
}

pub fn update_capture(info: CaptureInfo) {
    let a = app();
    let mut captures = a.captures.borrow_mut();
    let Some(st) = captures.get_mut(&info.id) else { return };
    let w = &st.window;
    // The server's answer renames the file / moves it to its category's folder, unless the
    // user already typed something else.
    if w.get_file_name() == st.shown_name.as_str() {
        w.set_file_name(info.file_name.as_str().into());
        st.shown_name = info.file_name.clone();
    }
    let dir = info.save_dir.display().to_string();
    if w.get_folder() == st.shown_dir.as_str() {
        w.set_folder(dir.as_str().into());
        st.shown_dir = dir;
    }
    // Kept so a language change can re-fill the window without another probe.
    st.info = info;
    fill_capture(w, &st.info);
}

fn fill_capture(w: &CaptureWindow, info: &CaptureInfo) {
    w.set_size_text(capture_size_text(info).into());
    w.set_info(info.probe_error.clone().unwrap_or_default().into());
    w.set_probing(info.probing);
    w.set_needs_auth(info.needs_auth);
    w.set_exists(info.exists);
}

/// The "Download file" window's archive line, in the language in force. A path and the core's
/// error wording are not translated.
fn zip_info_text(info: &ZipInfo) -> String {
    match info {
        ZipInfo::None => String::new(),
        ZipInfo::Loading => i18n::t("Getting the file…"),
        ZipInfo::Saved(path) => i18n::t_with("Saved {path}", &[("path", path.display().to_string())]),
        ZipInfo::Failed(e) => i18n::t_with("Could not get the file: {e}", &[("e", e.clone())]),
        ZipInfo::Raw(text) => text.clone(),
    }
}

/// Store the archive line and show it. A window that is already gone is ignored.
fn set_zip_info(id: &str, info: ZipInfo) {
    let a = app();
    let mut captures = a.captures.borrow_mut();
    let Some(st) = captures.get_mut(id) else { return };
    st.zip_info = info;
    st.window.set_zip_info(zip_info_text(&st.zip_info).into());
}

/// The size line of the "Download file" window: the size, whether the server can resume the file,
/// and whether it is already in the list. A byte count comes from `rows::bytes` and is not
/// translated.
fn capture_size_text(info: &CaptureInfo) -> String {
    let mut size = match info.size {
        Some(s) => rows::bytes(s),
        None => i18n::t("Size unknown"),
    };
    if info.resumable == Some(false) {
        size.push_str(&i18n::t(" · can't be resumed"));
    }
    if info.already.is_some() {
        size.push_str(&i18n::t(" · already in your list"));
    }
    size
}

fn confirm_capture(id: &str, mode: StartMode) {
    let a = app();
    let decision = {
        let captures = a.captures.borrow();
        let Some(st) = captures.get(id) else { return };
        let w = &st.window;
        let name = w.get_file_name().trim().to_string();
        let dir = w.get_folder().trim().to_string();
        let user = w.get_username().to_string();
        let pass = w.get_password().to_string();
        CaptureDecision {
            id: id.to_string(),
            file_name: (!name.is_empty()).then_some(name),
            save_dir: (!dir.is_empty()).then(|| PathBuf::from(dir)),
            mode,
            username: (!user.is_empty()).then_some(user),
            password: (!pass.is_empty()).then_some(pass),
            conflict: w.get_exists().then_some(ConflictAction::Rename),
            ..CaptureDecision::default()
        }
    };
    match a.core.confirm_capture(decision) {
        Ok(_) => close_capture(id, false),
        Err(e) => {
            if let Some(st) = a.captures.borrow().get(id) {
                st.window.set_info(format!("{e:#}").into());
            }
        }
    }
}

fn close_capture(id: &str, cancel: bool) {
    let a = app();
    if cancel {
        a.core.cancel_capture(id);
    }
    if let Some(st) = a.captures.borrow_mut().remove(id) {
        let _ = st.window.hide();
        later(move || drop(st));
    }
}

// ---------------------------------------------------------------- details

pub fn open_details(id: String) {
    let a = app();
    if let Some((w, _)) = a.details.borrow().get(&id) {
        let _ = w.show();
        return;
    }
    let w = match DetailsWindow::new() {
        Ok(w) => w,
        Err(e) => return tracing::error!("details window: {e}"),
    };
    let i = id.clone();
    w.on_start(move || app().core.start_items(&[i.clone()]));
    let i = id.clone();
    w.on_pause(move || app().core.pause_items(&[i.clone()]));
    let i = id.clone();
    w.on_open_folder(move || {
        if let Some(item) = app().core.item(&i) {
            open_folder(&item.save_dir);
        }
    });
    let i = id.clone();
    w.on_close(move || close_details(&i));
    let i = id.clone();
    w.window().on_close_requested(move || {
        close_details(&i);
        CloseRequestResponse::HideWindow
    });

    refresh_details(&w, &id);
    let timer = slint::Timer::default();
    let weak = w.as_weak();
    let i = id.clone();
    timer.start(slint::TimerMode::Repeated, Duration::from_millis(500), move || {
        if let Some(w) = weak.upgrade() {
            refresh_details(&w, &i);
        }
    });
    if let Err(e) = w.show() {
        tracing::error!("show details window: {e}");
    }
    a.details.borrow_mut().insert(id, (w, timer));
}

fn close_details(id: &str) {
    if let Some(entry) = app().details.borrow_mut().remove(id) {
        let _ = entry.0.hide();
        later(move || drop(entry));
    }
}

// The state of a segment as the details window receives it (`Segment.state` in the Slint model).
const SEGMENT_IDLE: i32 = 0;
const SEGMENT_ACTIVE: i32 = 1;
const SEGMENT_RETRYING: i32 = 2;
const SEGMENT_FAILED: i32 = 3;
const SEGMENT_DONE: i32 = 4;

fn segment_state(state: &str) -> i32 {
    match state {
        "active" => SEGMENT_ACTIVE,
        "retrying" => SEGMENT_RETRYING,
        "failed" => SEGMENT_FAILED,
        "done" => SEGMENT_DONE,
        _ => SEGMENT_IDLE,
    }
}

/// The byte range of one connection as the details window shows it. `SegmentInfo::end` is
/// exclusive, so the last byte is `end - 1`; a range open to the end of an unknown file has no
/// last byte and stops at an ellipsis.
fn segment_range(start: u64, end: u64) -> String {
    if end == u64::MAX {
        format!("{} – …", rows::bytes(start))
    } else {
        format!(
            "{} – {}",
            rows::bytes(start),
            rows::bytes(end.saturating_sub(1))
        )
    }
}

/// Relative pace of one connection among the connections of the same download: 0 means it is not
/// transferring, 1..=4 are quartiles of the rank among the positive speeds. Equal speeds always land
/// on the same level, and the result does not depend on the order of the rows.
/// How much of the job's transfer this connection carries: 0 means idle, 1..4 are the shares below
/// 5%, 15% and 30%. A single working connection stays in the middle band so that an ordinary
/// download is not painted as the most active one.
fn speed_level(speed: u64, speeds: &[u64]) -> i32 {
    if speed == 0 {
        return 0;
    }
    let total: u128 = speeds.iter().map(|v| *v as u128).sum();
    if total == 0 || speeds.iter().filter(|v| **v > 0).count() < 2 {
        return 2;
    }
    let share = speed as f64 / total as f64;
    if share < 0.05 {
        1
    } else if share < 0.15 {
        2
    } else if share < 0.30 {
        3
    } else {
        4
    }
}

/// The segment list as the details window draws it: byte ranges become fractions of the file, and
/// each row keeps the speed and the state of the connection working on it.
fn segment_rows(segments: &[SegmentInfo], size: Option<u64>) -> Vec<Segment> {
    // A file without a known size falls back to the last range's end, and an empty one to 1 byte,
    // so the fractions below never divide by zero.
    let total = size
        .or_else(|| segments.iter().map(|s| s.end).max())
        .filter(|t| *t > 0)
        .unwrap_or(1) as f32;
    let rates: Vec<u64> = segments.iter().map(|s| s.speed).filter(|v| *v > 0).collect();
    segments
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let span = s.end.saturating_sub(s.start).max(1) as f32;
            Segment {
                index: i as i32 + 1,
                range: segment_range(s.start, s.end).into(),
                start: s.start as f32 / total,
                span: span / total,
                done: (s.pos.saturating_sub(s.start) as f32 / span).clamp(0.0, 1.0),
                active: s.speed > 0,
                speed: if s.speed > 0 { format!("{}/s", rows::bytes(s.speed)) } else { String::new() }.into(),
                state: segment_state(&s.state),
                speed_level: speed_level(s.speed, &rates),
            }
        })
        .collect()
}

/// Whether the connection bar may be drawn. The engine splits a plain HTTP/FTP download into byte
/// ranges, one per connection. Media jobs (HLS/DASH and video pages) report fragment indices and
/// torrents report pieces, so drawing those as connections would be wrong.
/// Relative colours are opt-in: the window keeps its state colours until the user asks for the
/// share-based scale.
fn relative_speed_colors(settings: &Settings) -> bool {
    matches!(settings.appearance.connection_speed_colors, ConnectionSpeedColors::Relative)
}

fn shows_connections(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Http | ItemKind::Ftp)
}

fn refresh_details(w: &DetailsWindow, id: &str) {
    let Some(d) = app().core.item_details(id) else {
        return close_details(id);
    };
    let item = &d.item;
    let p = d.progress.as_ref();
    let status = p.map(|p| p.status).unwrap_or(item.status);
    let downloaded = p.map(|p| p.downloaded).unwrap_or(item.downloaded);
    let size = p.and_then(|p| p.size).or(item.size);
    let speed = p.map(|p| p.speed).unwrap_or(0);

    w.set_name(item.file_name.as_str().into());
    w.set_url(item.final_url.as_deref().unwrap_or(&item.url).into());
    w.set_folder(item.save_dir.display().to_string().into());
    w.set_status(
        p.and_then(|p| p.detail.clone())
            .unwrap_or_else(|| rows::status_text(status).to_string())
            .into(),
    );
    w.set_size_text(rows::size_text(downloaded, size).into());
    w.set_speed_text(if speed > 0 { format!("{}/s", rows::bytes(speed)) } else { "–".into() }.into());
    w.set_eta_text(p.and_then(|p| p.eta_secs).map(rows::eta).unwrap_or_else(|| "–".into()).into());
    let peers = d.torrent.as_ref().map(|t| t.peers.len());
    let connections = p.map(|p| p.connections).unwrap_or(0);
    w.set_connections_text(connections_text(peers, connections, d.segments.len()).into());
    w.set_progress(match (status, p.and_then(|p| p.fraction)) {
        (Status::Completed, _) => 1.0,
        (_, Some(f)) => f as f32,
        _ => rows::fraction(downloaded, size),
    });
    w.set_tone(rows::tone(status));
    let (can_start, can_pause) = rows::actions(status);
    w.set_can_start(can_start);
    w.set_can_pause(can_pause);
    w.set_error(item.error.clone().unwrap_or_default().into());

    w.set_segments(ModelRc::from(Rc::new(VecModel::from(segment_rows(&d.segments, size)))));

    w.set_shows_connections(shows_connections(item.kind));
    w.set_relative_speed_colors(relative_speed_colors(&app().core.settings()));
    w.set_is_torrent(d.torrent.is_some());
    if let Some(t) = &d.torrent {
        match &t.pieces {
            Some(p) => {
                w.set_pieces(ModelRc::new(VecModel::from(p.map.clone())));
                w.set_pieces_text(pieces_text(p.done, p.total).into());
            }
            None => w.set_pieces_text(i18n::t("Getting the torrent's details…").into()),
        }
        let peer_rates: Vec<u64> = t.peers.iter().map(|p| p.speed).filter(|v| *v > 0).collect();
        let peers: Vec<crate::PeerRow> = t
            .peers
            .iter()
            .map(|p| crate::PeerRow {
                address: p.address.as_str().into(),
                client: p.client.clone().unwrap_or_default().into(),
                speed: if p.speed > 0 { format!("{}/s", rows::bytes(p.speed)) } else { String::new() }.into(),
                downloaded: rows::bytes(p.downloaded).into(),
                speed_level: speed_level(p.speed, &peer_rates),
            })
            .collect();
        w.set_peers(ModelRc::new(VecModel::from(peers)));
    }

    let (graph, max) = speed_graph(&d.speed_history, w.get_graph_aspect());
    w.set_graph(graph.into());
    w.set_graph_max(if max > 0 { format!("{}/s", rows::bytes(max)) } else { String::new() }.into());
}

/// The details window's connection count: a torrent counts its peers, anything else counts its
/// open connections. A plain count is a number, not a phrase.
fn connections_text(peers: Option<usize>, connections: u32, total: usize) -> String {
    match peers {
        Some(n) => i18n::tn("{count} peers", n as i64, &[]),
        // While the details window lists every range, a bare active count reads like a
        // contradiction ("0 connections" next to eight rows), so show both numbers.
        None if total > 1 => format!("{connections} / {total}"),
        None => connections.to_string(),
    }
}

/// The torrent's pieces line, in the language in force.
fn pieces_text(done: u32, total: u32) -> String {
    i18n::t_with("{done} of {total}", &[("done", done.to_string()), ("total", total.to_string())])
}

/// SVG path of a speed history in a 100 x 100 box, and the highest speed in it.
/// `aspect` is the graph area's width / height: the path is drawn `100 * aspect` wide so it
/// fills the area.
fn speed_graph(history: &[u64], aspect: f32) -> (String, u64) {
    let width = 100.0 * f64::from(aspect.max(0.1));
    let max = history.iter().copied().max().unwrap_or(0);
    if history.len() < 2 || max == 0 {
        return (format!("M 0 100 L {width:.2} 100"), max);
    }
    let step = width / (history.len() - 1) as f64;
    let mut path = String::new();
    for (i, v) in history.iter().enumerate() {
        let x = i as f64 * step;
        let y = 100.0 - (*v as f64 / max as f64) * 95.0;
        path.push_str(&format!("{} {x:.2} {y:.2} ", if i == 0 { "M" } else { "L" }));
    }
    (path, max)
}

// ---------------------------------------------------------------- "Download video"

/// The picks offered for a playlist (the same for every video in it), as upstream does. The
/// words follow the language; a resolution and a bitrate are technical and stay as they are.
fn playlist_choices() -> Vec<Value> {
    let v = |id: &str, label: &str, sub: &str, height: u32| {
        json!({"id": id, "kind": "video", "label": label, "subLabel": sub, "height": height})
    };
    let a = |id: &str, label: &str, sub: &str, fmt: &str| {
        json!({"id": id, "kind": "audio", "label": label, "subLabel": sub, "audioFormat": fmt})
    };
    let mut best = v(
        "best",
        &i18n::t("Best available"),
        &i18n::t("Highest resolution per video"),
        0,
    );
    best.as_object_mut().map(|o| o.remove("height"));
    vec![
        best,
        v("v1080", "1080p", &i18n::t("or the closest below"), 1080),
        v("v720", "720p", &i18n::t("smaller files"), 720),
        v("v480", "480p", &i18n::t("smaller files"), 480),
        v("v360", "360p", &i18n::t("smaller files"), 360),
        a("a-mp3", "MP3", "320 kbps", "mp3"),
        a("a-m4a", "M4A", "", "m4a"),
        a("a-opus", "Opus", "", "opus"),
        a("a-flac", "FLAC", "", "flac"),
    ]
}

pub fn open_video(v: VideoCapture) {
    let a = app();
    if let Some(st) = a.videos.borrow().get(&v.id) {
        let _ = st.window.show();
        return;
    }
    let w = match VideoWindow::new() {
        Ok(w) => w,
        Err(e) => return tracing::error!("video window: {e}"),
    };
    w.set_page_url(v.page_url.as_str().into());
    w.set_video_title(v.title.clone().unwrap_or_default().into());
    w.set_loading(true);

    let id = v.id.clone();
    let i = id.clone();
    w.on_download(move || download_video(&i));
    let i = id.clone();
    w.on_cancel(move || close_video(&i));
    let weak = w.as_weak();
    w.on_browse(move || {
        let Some(w) = weak.upgrade() else { return };
        let weak = weak.clone();
        pick_folder(w.get_folder().to_string(), move |dir| {
            if let Some(w) = weak.upgrade() {
                w.set_folder(dir.into());
            }
        });
    });
    let i = id.clone();
    w.window().on_close_requested(move || {
        close_video(&i);
        CloseRequestResponse::HideWindow
    });
    if let Err(e) = w.show() {
        tracing::error!("show video window: {e}");
    }

    // yt-dlp takes a few seconds; the window shows a spinner meanwhile.
    let core = a.core.clone();
    let page = v.page_url.clone();
    let i = id.clone();
    a.rt.spawn(async move {
        let result = core.probe_video_for_window(&page).await.map_err(|e| format!("{e:#}"));
        let _ = slint::invoke_from_event_loop(move || video_probed(&i, result));
    });

    a.videos.borrow_mut().insert(
        id,
        VideoState {
            window: w,
            page_url: v.page_url,
            probe: None,
            choices: Vec::new(),
            preselected: v.preselected,
            title: v.title.unwrap_or_default(),
            playlist_videos: None,
            error: None,
        },
    );
}

/// What a video window shows, derived from its stored state alone: no window needed, so a test
/// can render it without a display.
struct VideoView {
    title: String,
    info: String,
    choices: Vec<Value>,
    selected: i32,
}

/// The texts and the choices of a video window: a playlist puts its video count in the title, a
/// failed probe puts its error in the info line, and `wanted`'s choice is selected.
fn video_view(
    title: &str,
    playlist_videos: Option<usize>,
    error: Option<&str>,
    choices: &[Value],
    wanted: Option<&str>,
) -> VideoView {
    if let Some(e) = error {
        return VideoView {
            title: title.to_string(),
            info: i18n::t_with("Could not read this video: {e}", &[("e", e.to_string())]),
            choices: Vec::new(),
            selected: -1,
        };
    }
    let shown = match playlist_videos {
        Some(_) => playlist_choices(),
        None => choices.to_vec(),
    };
    let selected = selected_index(&shown, wanted);
    let title = match playlist_videos {
        Some(n) => i18n::t_with(
            "{title} ({count} videos)",
            &[("title", title.to_string()), ("count", n.to_string())],
        ),
        None => title.to_string(),
    };
    VideoView { title, info: String::new(), choices: shown, selected }
}

/// The index a choice id has among the shown choices, or the first one when it is not there
/// (`-1` when there is no choice at all).
fn selected_index(choices: &[Value], wanted: Option<&str>) -> i32 {
    if choices.is_empty() {
        return -1;
    }
    let Some(wanted) = wanted else { return 0 };
    choices
        .iter()
        .position(|c| c.get("id").and_then(Value::as_str) == Some(wanted))
        .unwrap_or(0) as i32
}

/// The choices a single video's probe offers. A playlist's are built by `playlist_choices`, so
/// they follow the language.
fn probe_choices(probe: Option<&Value>) -> Vec<Value> {
    probe
        .and_then(|p| p.get("choices"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// One choice as the window's list shows it.
fn choice_row(c: &Value) -> VideoChoice {
    VideoChoice {
        id: c.get("id").and_then(Value::as_str).unwrap_or_default().into(),
        label: c.get("label").and_then(Value::as_str).unwrap_or_default().into(),
        sub: c.get("subLabel").and_then(Value::as_str).unwrap_or_default().into(),
    }
}

/// Fill a video window from the state it keeps: the probe's title or error, the choices, and
/// `wanted`'s quality still selected. Only the words change with the language; the probe and the
/// user's pick stay.
fn render_video(st: &mut VideoState, wanted: Option<&str>) {
    let view = video_view(
        &st.title,
        st.playlist_videos,
        st.error.as_deref(),
        &probe_choices(st.probe.as_ref()),
        wanted,
    );
    {
        let w = &st.window;
        w.set_video_title(view.title.as_str().into());
        w.set_info(view.info.as_str().into());
        w.set_selected(view.selected);
        let rows: Vec<VideoChoice> = view.choices.iter().map(choice_row).collect();
        w.set_choices(ModelRc::from(Rc::new(VecModel::from(rows))));
    }
    st.choices = view.choices;
}

/// The id of the choice the window has selected, while the list still holds it.
fn shown_choice(st: &VideoState) -> Option<String> {
    let index = usize::try_from(st.window.get_selected()).ok()?;
    st.choices.get(index)?.get("id")?.as_str().map(str::to_string)
}

fn video_probed(id: &str, result: Result<Value, String>) {
    let a = app();
    let mut videos = a.videos.borrow_mut();
    let Some(st) = videos.get_mut(id) else { return };
    st.window.set_loading(false);
    match result {
        Ok(probe) => {
            let title = probe.get("title").and_then(Value::as_str).unwrap_or_default();
            if !title.is_empty() {
                st.title = title.to_string();
            }
            if probe.get("kind").and_then(Value::as_str) == Some("playlist") {
                st.playlist_videos =
                    Some(probe.get("entries").and_then(Value::as_array).map_or(0, Vec::len));
            }
            st.probe = Some(probe);
            st.error = None;
        }
        Err(e) => st.error = Some(e),
    }
    let wanted = st.preselected.clone();
    render_video(st, wanted.as_deref());
}

fn download_video(id: &str) {
    let a = app();
    let decision = {
        let videos = a.videos.borrow();
        let Some(st) = videos.get(id) else { return };
        let w = &st.window;
        let Some(probe) = &st.probe else { return };
        let Some(choice) = usize::try_from(w.get_selected()).ok().and_then(|i| st.choices.get(i)) else {
            return;
        };
        let audio = choice.get("audioFormat").cloned().unwrap_or_else(|| json!("mp3"));
        let entries = probe
            .get("entries")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .enumerate()
                    .filter_map(|(i, e)| {
                        Some(VideoEntry {
                            url: e.get("url")?.as_str()?.to_string(),
                            title: e.get("title").and_then(Value::as_str).map(str::to_string),
                            index: Some(i as u32 + 1),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let name = w.get_file_name().trim().to_string();
        let dir = w.get_folder().trim().to_string();
        VideoDecision {
            capture_id: id.to_string(),
            page_url: st.page_url.clone(),
            choice: choice.clone(),
            options: json!({"container": "mp4", "audioFormat": audio}),
            save_dir: (!dir.is_empty()).then(|| PathBuf::from(dir)),
            title: probe.get("title").and_then(Value::as_str).map(str::to_string),
            thumbnail: probe.get("thumbnail").and_then(Value::as_str).map(str::to_string),
            duration: probe.get("duration").and_then(Value::as_f64),
            entries,
            mode: StartMode::Now,
            file_name: (!name.is_empty()).then_some(name),
            ..VideoDecision::default()
        }
    };
    match a.core.confirm_video(decision) {
        Ok(items) => {
            a.main.set_message(added_text(items.len()).into());
            close_video(id);
        }
        Err(e) => {
            if let Some(st) = a.videos.borrow().get(id) {
                st.window.set_info(format!("{e:#}").into());
            }
        }
    }
}

fn close_video(id: &str) {
    let a = app();
    a.core.cancel_video(id);
    if let Some(st) = a.videos.borrow_mut().remove(id) {
        let _ = st.window.hide();
        later(move || drop(st));
    }
}

/// The note a video download leaves in the main window's message area.
fn added_text(count: usize) -> String {
    i18n::t_with("Added {count} video download(s)", &[("count", count.to_string())])
}

/// The language changed: re-fill the texts of the windows of this module that are open, from the
/// state each of them keeps. Nothing is shown, hidden or closed, and nothing is asked of the
/// network again.
pub fn retranslate() {
    let a = app();
    // "Download file": the stored probe holds every text the window shows.
    for st in a.captures.borrow().values() {
        fill_capture(&st.window, &st.info);
        st.window.set_zip_info(zip_info_text(&st.zip_info).into());
    }
    // Details: `refresh_details` renders from the core's last state and closes a window whose item
    // is gone, so it must run without a borrow of the map held here, and only for an item that is
    // still there: a language change closes nothing.
    let details: Vec<(String, slint::Weak<DetailsWindow>)> = a
        .details
        .borrow()
        .iter()
        .map(|(id, (w, _))| (id.clone(), w.as_weak()))
        .collect();
    for (id, weak) in details {
        if a.core.item(&id).is_none() {
            continue;
        }
        if let Some(w) = weak.upgrade() {
            refresh_details(&w, &id);
        }
    }
    // Video: the probe and the quality the user picked stay; only the words change, and a
    // playlist's own choices are built again in the new language.
    for st in a.videos.borrow_mut().values_mut() {
        let wanted = shown_choice(st).or_else(|| st.preselected.clone());
        render_video(st, wanted.as_deref());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_and_ftp_downloads_show_byte_range_connections() {
        // A plain HTTP/FTP download is split into byte ranges, one per connection.
        assert!(shows_connections(ItemKind::Http));
        assert!(shows_connections(ItemKind::Ftp));
    }

    #[test]
    fn media_and_torrent_downloads_do_not_show_connections() {
        // Their "segments" are fragment indices or pieces, not connections, so the bar would lie.
        assert!(!shows_connections(ItemKind::Hls));
        assert!(!shows_connections(ItemKind::Dash));
        assert!(!shows_connections(ItemKind::Video));
        assert!(!shows_connections(ItemKind::Torrent));
    }

    #[test]
    fn graph_path() {
        assert_eq!(speed_graph(&[], 1.0).0, "M 0 100 L 100.00 100");
        let (path, max) = speed_graph(&[0, 10], 1.0);
        assert_eq!(max, 10);
        assert_eq!(path.trim(), "M 0.00 100.00 L 100.00 5.00");
    }

    #[test]
    fn playlist_picks() {
        let picks = playlist_choices();
        assert_eq!(picks[0]["id"], "best");
        assert!(picks[0].get("height").is_none());
        assert_eq!(picks[5]["audioFormat"], "mp3");
    }

    /// The playlist's own choices and a torrent's peer count are built when they are shown, so
    /// they follow the language; a resolution and a bitrate stay as they are in both.
    #[test]
    fn video_choices_and_peer_count_follow_language() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("ru");
        let picks = playlist_choices();
        assert_eq!(picks[0]["label"], "Лучшее доступное");
        assert_eq!(picks[0]["subLabel"], "Максимальное разрешение для каждого видео");
        assert_eq!(picks[1]["label"], "1080p");
        assert_eq!(picks[1]["subLabel"], "или ближайшее меньшее");
        assert_eq!(picks[2]["subLabel"], "файлы меньше");
        assert_eq!(picks[5]["label"], "MP3");
        assert_eq!(picks[5]["subLabel"], "320 kbps");
        assert_eq!(connections_text(Some(5), 5, 5), "5 пиров");
        crate::i18n::apply("en");
        let picks = playlist_choices();
        assert_eq!(picks[0]["label"], "Best available");
        assert_eq!(picks[0]["subLabel"], "Highest resolution per video");
        assert_eq!(picks[1]["subLabel"], "or the closest below");
        assert_eq!(picks[2]["subLabel"], "smaller files");
        assert_eq!(connections_text(Some(5), 5, 5), "5 peers");
    }

    /// A torrent's peer count is a phrase and takes the plural forms of the language; a plain
    /// download's connection count stays a bare number.
    #[test]
    fn details_connections_follow_language_and_count() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("en");
        // English keeps the plural for one, as the source did: the words are byte-identical.
        assert_eq!(connections_text(Some(0), 0, 0), "0 peers");
        assert_eq!(connections_text(Some(1), 1, 0), "1 peers");
        assert_eq!(connections_text(Some(12), 12, 0), "12 peers");
        assert_eq!(connections_text(None, 0, 0), "0");
        assert_eq!(connections_text(None, 4, 0), "4");
        assert_eq!(pieces_text(3, 10), "3 of 10");
        crate::i18n::apply("ru");
        assert_eq!(connections_text(Some(0), 0, 0), "0 пиров");
        assert_eq!(connections_text(Some(1), 1, 0), "1 пир");
        assert_eq!(connections_text(Some(3), 3, 0), "3 пира");
        assert_eq!(connections_text(Some(12), 12, 0), "12 пиров");
        assert_eq!(connections_text(Some(21), 21, 0), "21 пир");
        assert_eq!(connections_text(None, 4, 0), "4", "a connection count is a number, not a phrase");
        assert_eq!(pieces_text(3, 10), "3 из 10");
        crate::i18n::apply("en");
    }

    /// The "Download file" window's size line is derived from the stored probe, so the same state
    /// renders in either language without a window.
    #[test]
    fn stored_capture_state_renders_in_either_language() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("en");
        let unknown = CaptureInfo {
            size: None,
            resumable: Some(false),
            already: Some("a.zip".into()),
            ..CaptureInfo::default()
        };
        assert_eq!(
            capture_size_text(&unknown),
            "Size unknown · can't be resumed · already in your list"
        );
        let sized = CaptureInfo { size: Some(1536), ..CaptureInfo::default() };
        assert_eq!(capture_size_text(&sized), "1.5 KB");
        crate::i18n::apply("ru");
        assert_eq!(
            capture_size_text(&unknown),
            "Размер неизвестен · нельзя продолжить · уже в вашем списке"
        );
        assert_eq!(capture_size_text(&sized), "1.5 KB", "a byte count is never translated");
        crate::i18n::apply("en");
        assert_eq!(capture_size_text(&unknown), "Size unknown · can't be resumed · already in your list");
    }

    /// The "Download file" window's archive line is stored as state and rendered when it is
    /// shown, so the same outcome says itself again in either language; a path and the core's own
    /// wording stay as they are.
    #[test]
    fn stored_zip_line_renders_in_either_language() {
        let _guard = crate::i18n::test_lock();
        crate::i18n::apply("en");
        assert_eq!(zip_info_text(&ZipInfo::None), "");
        assert_eq!(zip_info_text(&ZipInfo::Loading), "Getting the file…");
        assert_eq!(
            zip_info_text(&ZipInfo::Saved(PathBuf::from("/tmp/a.zip"))),
            "Saved /tmp/a.zip"
        );
        assert_eq!(
            zip_info_text(&ZipInfo::Failed("no space".into())),
            "Could not get the file: no space"
        );
        assert_eq!(zip_info_text(&ZipInfo::Raw("zip said no".into())), "zip said no");
        assert_eq!(added_text(3), "Added 3 video download(s)");

        crate::i18n::apply("ru");
        assert_eq!(zip_info_text(&ZipInfo::None), "");
        assert_eq!(zip_info_text(&ZipInfo::Loading), "Получение файла…");
        assert_eq!(
            zip_info_text(&ZipInfo::Saved(PathBuf::from("/tmp/a.zip"))),
            "Сохранено: /tmp/a.zip",
            "a path is never translated"
        );
        assert_eq!(
            zip_info_text(&ZipInfo::Failed("no space".into())),
            "Не удалось получить файл: no space",
            "the core's wording is never translated"
        );
        assert_eq!(
            zip_info_text(&ZipInfo::Raw("zip said no".into())),
            "zip said no",
            "the core's own listing error is never translated"
        );
        assert_eq!(added_text(3), "Добавлено видеозаписей: 3");

        crate::i18n::apply("en");
        assert_eq!(zip_info_text(&ZipInfo::Loading), "Getting the file…");
        assert_eq!(
            zip_info_text(&ZipInfo::Saved(PathBuf::from("/tmp/a.zip"))),
            "Saved /tmp/a.zip"
        );
    }

    /// A video window's texts and choices come from the state the probe left behind, so a stored
    /// state renders in either language, and the chosen quality is found again by its id.
    #[test]
    fn stored_video_state_renders_in_either_language() {
        let _guard = crate::i18n::test_lock();
        let single = vec![
            json!({"id": "v720", "label": "720p", "subLabel": "smaller files"}),
            json!({"id": "v480", "label": "480p", "subLabel": "smaller files"}),
        ];
        crate::i18n::apply("en");
        let view = video_view("Clip", None, None, &single, Some("v480"));
        assert_eq!(view.title, "Clip");
        assert_eq!(view.info, "");
        assert_eq!(view.selected, 1, "the chosen quality stays chosen");
        assert_eq!(view.choices[0]["label"], "720p", "a single video keeps the probe's own labels");
        let playlist = video_view("Mix", Some(3), None, &[], None);
        assert_eq!(playlist.title, "Mix (3 videos)");
        assert_eq!(playlist.selected, 0, "without a pick the first choice is selected");
        assert_eq!(playlist.choices.len(), 9);

        crate::i18n::apply("ru");
        let view = video_view("Mix", Some(3), None, &[], Some("v1080"));
        assert_eq!(view.title, "Mix (3 видео)");
        assert_eq!(view.choices[0]["label"], "Лучшее доступное");
        assert_eq!(view.selected, 1, "the playlist's choices keep their order");
        let failed = video_view("Clip", None, Some("yt-dlp said no"), &single, Some("v480"));
        assert_eq!(failed.info, "Не удалось прочитать это видео: yt-dlp said no");
        assert_eq!(failed.title, "Clip", "a failed probe leaves the page's title");
        assert_eq!(failed.selected, -1);
        assert!(failed.choices.is_empty());

        crate::i18n::apply("en");
        let failed = video_view("Clip", None, Some("yt-dlp said no"), &single, Some("v480"));
        assert_eq!(failed.info, "Could not read this video: yt-dlp said no");
    }

    // ------------------------------------------------------------ details segments
    use prism_core::model::SegmentInfo;

    fn seg(start: u64, pos: u64, end: u64, speed: u64, state: &str) -> SegmentInfo {
        SegmentInfo { start, pos, end, speed, state: state.into() }
    }

    #[test]
    fn segment_rows_of_an_empty_list_is_empty() {
        assert!(segment_rows(&[], Some(1000)).is_empty());
        assert!(segment_rows(&[], None).is_empty());
    }

    #[test]
    fn segment_rows_converts_one_range_to_fractions() {
        let rows = segment_rows(&[seg(0, 250, 500, 1024, "active")], Some(1000));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].start, 0.0);
        assert_eq!(rows[0].span, 0.5);
        assert_eq!(rows[0].done, 0.5);
        assert!(rows[0].active);
        assert_eq!(rows[0].speed, "1.0 KB/s");
        assert_eq!(rows[0].state, SEGMENT_ACTIVE);
    }

    #[test]
    fn segment_rows_places_several_ranges_side_by_side() {
        let rows = segment_rows(&[seg(0, 500, 500, 0, "done"), seg(500, 600, 1000, 0, "idle")], Some(1000));
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].start, rows[0].span, rows[0].done), (0.0, 0.5, 1.0));
        assert_eq!((rows[1].start, rows[1].span, rows[1].done), (0.5, 0.5, 0.2));
        assert!(!rows[0].active && !rows[1].active);
        assert_eq!(rows[0].speed, "");
        assert_eq!((rows[0].state, rows[1].state), (SEGMENT_DONE, SEGMENT_IDLE));
    }

    #[test]
    fn segment_rows_keeps_a_zero_range_visible() {
        let rows = segment_rows(&[seg(10, 10, 10, 0, "idle")], Some(1000));
        assert_eq!(rows[0].span, 0.001);
        assert_eq!(rows[0].done, 0.0);
    }

    #[test]
    fn segment_rows_maps_every_state() {
        let rows = segment_rows(
            &[
                seg(0, 0, 100, 0, "idle"),
                seg(100, 50, 200, 10, "active"),
                seg(200, 200, 300, 0, "retrying"),
                seg(300, 300, 400, 0, "failed"),
                seg(400, 500, 500, 0, "done"),
            ],
            Some(500),
        );
        let states: Vec<i32> = rows.iter().map(|r| r.state).collect();
        assert_eq!(states, vec![SEGMENT_IDLE, SEGMENT_ACTIVE, SEGMENT_RETRYING, SEGMENT_FAILED, SEGMENT_DONE]);
        assert_eq!(rows.iter().filter(|r| r.active).count(), 1);
        assert_eq!(rows[4].done, 1.0);
    }

    #[test]
    fn segment_rows_falls_back_to_the_last_end_without_a_size() {
        let rows = segment_rows(&[seg(0, 400, 400, 0, "done"), seg(400, 600, 800, 0, "idle")], None);
        assert_eq!((rows[0].start, rows[0].span, rows[0].done), (0.0, 0.5, 1.0));
        assert_eq!((rows[1].start, rows[1].span, rows[1].done), (0.5, 0.5, 0.5));
    }

    #[test]
    fn segment_rows_survives_an_unknown_size() {
        let rows = segment_rows(&[seg(0, 0, u64::MAX, 0, "active")], None);
        assert!(rows[0].start.is_finite() && rows[0].span.is_finite() && rows[0].done.is_finite());
        assert!((0.0..=1.0).contains(&rows[0].start));
        assert!((0.0..=1.0).contains(&rows[0].span));
        assert_eq!(rows[0].done, 0.0);
    }

    #[test]
    fn segment_rows_of_a_zero_sized_file_does_not_divide_by_zero() {
        let rows = segment_rows(&[seg(0, 0, 0, 0, "idle")], Some(0));
        assert!(rows[0].start.is_finite() && rows[0].span.is_finite() && rows[0].done.is_finite());
        assert_eq!(rows[0].span, 1.0);
    }

    #[test]
    fn segment_ranges_show_the_exclusive_end_as_the_last_byte() {
        // `end` is exclusive, so the range ends at `end - 1`: the first 4 MiB are `0 – 4194303`.
        assert_eq!(segment_range(0, 4 * 1024 * 1024), "0 B – 4.0 MB");
        assert_eq!(
            segment_range(4 * 1024 * 1024, 8 * 1024 * 1024),
            "4.0 MB – 8.0 MB"
        );
    }

    #[test]
    fn segment_ranges_keep_an_unknown_end_open() {
        // A range that runs to the end of an unknown file has no last byte to show.
        assert_eq!(segment_range(1024, u64::MAX), "1.0 KB – …");
    }

    #[test]
    fn segment_rows_number_the_connections_and_keep_their_ranges() {
        let rows = segment_rows(
            &[
                seg(0, 1024, 4 * 1024 * 1024, 900, "active"),
                seg(4 * 1024 * 1024, 4 * 1024 * 1024, 8 * 1024 * 1024, 0, "idle"),
            ],
            Some(8 * 1024 * 1024),
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].index, 1);
        assert_eq!(rows[1].index, 2);
        assert_eq!(rows[0].range, "0 B – 4.0 MB");
        assert_eq!(rows[1].range, "4.0 MB – 8.0 MB");
        assert_eq!(rows[0].speed, "900 B/s");
        assert_eq!(rows[1].speed, "");
    }

    #[test]
    fn connections_counter_reads_active_over_total() {
        assert_eq!(connections_text(None, 8, 8), "8 / 8");
        assert_eq!(connections_text(None, 0, 8), "0 / 8");
        assert_eq!(connections_text(None, 3, 8), "3 / 8");
        // A single connection has nothing to compare with, and no list to explain.
        assert_eq!(connections_text(None, 1, 1), "1");
        assert_eq!(connections_text(None, 0, 0), "0");
    }

    #[test]
    fn speed_levels_split_the_job_speed_between_the_connections() {
        // 100/200/300/400 of 1000 is 10 %, 20 %, 30 % and 40 % of the job.
        let speeds = [100, 200, 300, 400];
        assert_eq!(speed_level(100, &speeds), 2);
        assert_eq!(speed_level(200, &speeds), 3);
        assert_eq!(speed_level(300, &speeds), 4);
        assert_eq!(speed_level(400, &speeds), 4);
        // The order of the rows must not matter.
        let shuffled = [300, 100, 400, 200];
        assert_eq!(speed_level(100, &shuffled), 2);
        assert_eq!(speed_level(400, &shuffled), 4);
    }

    #[test]
    fn speed_levels_put_the_thresholds_on_the_higher_band() {
        // Exactly 5 %, 15 % and 30 % of the job belong to the band above the threshold.
        assert_eq!(speed_level(1, &[1, 19]), 2, "5 % of 1000");
        assert_eq!(speed_level(3, &[3, 17]), 3, "15 % of 20");
        assert_eq!(speed_level(3, &[3, 7]), 4, "30 % of 10");
        // Just below each threshold stays in the lower band.
        assert_eq!(speed_level(4, &[4, 96]), 1, "4 % of 20");
        assert_eq!(speed_level(14, &[14, 86]), 2, "14 % of 20");
        assert_eq!(speed_level(29, &[29, 71]), 3, "29 % of 20");
    }

    #[test]
    fn speed_levels_keep_even_speeds_and_lone_connections_middle() {
        // Three equal connections are a third of the job each, so all of them are the top band.
        let speeds = [500, 500, 500];
        for speed in speeds {
            assert_eq!(speed_level(speed, &speeds), 4);
        }
        // A single working connection has nothing to compare with and stays average.
        assert_eq!(speed_level(500, &[500]), 2);
    }

    #[test]
    fn speed_levels_treat_a_stalled_connection_as_no_transfer() {
        assert_eq!(speed_level(0, &[0, 1000]), 0);
        assert_eq!(speed_level(0, &[]), 0);
        assert_eq!(speed_level(1000, &[]), 2);
        // The total must not overflow with extreme rates.
        assert_eq!(speed_level(u64::MAX, &[1, u64::MAX]), 4);
        assert_eq!(speed_level(1, &[1, u64::MAX]), 1);
    }

    #[test]
    fn segment_rows_carry_the_relative_level_of_each_connection() {
        let segments = [
            seg(0, 0, 4 * 1024 * 1024, 100, "active"),
            seg(4 * 1024 * 1024, 0, 8 * 1024 * 1024, 1000, "active"),
            seg(8 * 1024 * 1024, 0, 12 * 1024 * 1024, 0, "idle"),
        ];
        let rows = segment_rows(&segments, Some(12 * 1024 * 1024));
        assert_eq!(rows[0].speed_level, 2, "100 B/s of 1100 B/s is 9 %");
        assert_eq!(rows[1].speed_level, 4);
        assert_eq!(rows[2].speed_level, 0, "an idle connection transfers nothing");
    }

    #[test]
    fn connection_speed_colours_default_to_standard_and_survive_a_reload() {
        let standard = Settings::default();
        assert!(!relative_speed_colors(&standard), "the window keeps state colours by default");
        let json = serde_json::to_string(&standard).unwrap();
        assert!(json.contains("\"connectionSpeedColors\":\"standard\""), "{json}");
        let again: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(again.appearance.connection_speed_colors, ConnectionSpeedColors::Standard);

        let relative: Settings =
            serde_json::from_str(&json.replace("\"standard\"", "\"relative\"")).unwrap();
        assert!(relative_speed_colors(&relative), "the stored choice switches the scale on");
    }
}
