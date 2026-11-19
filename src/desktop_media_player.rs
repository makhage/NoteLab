//! In-note sound and video players (media slice).
//!
//! `![[clip.mp3]]` and `![[video.mp4]]` play inside the note. The pure part
//! (the player's state machine, seeking, speeds and time text) is tested on
//! its own. Each player's engine (AVFoundation on macOS, or a fake one in
//! tests) lives on its own worker thread: the UI thread only reads a copy
//! of the player's state, sends commands, and uploads a new video picture
//! as a texture. Pictures are copied only while the video plays and is on
//! screen, at its frame rate (60 per second at most). Nothing plays until
//! the reader asks; one player plays at a time; playing stops when the note
//! closes, the tab or view changes, or the window is hidden.
use super::super::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

// ---------------------------------------------------------------- pure

/// Playback speeds offered, slowest first.
pub(in crate::desktop) const SPEEDS: [f32; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
/// ← and → seek this far, in seconds.
pub(in crate::desktop) const SEEK_STEP: f64 = 5.0;
/// Video pictures per second, at most.
pub(in crate::desktop) const MAX_FPS: f32 = 60.0;
/// Players kept alive, at most (each has a worker thread).
const MAX_PLAYERS: usize = 24;
/// A playing item not drawn for this long (it scrolled far away, or its
/// embed went) is paused.
const UNSEEN_PAUSE: Duration = Duration::from_secs(3);
/// With no frame drawn for this long (the window is hidden), the worker
/// pauses by itself.
const WATCHDOG: Duration = Duration::from_millis(1500);
/// A paused player not drawn for this long is closed (its thread ends).
const IDLE_CLOSE: Duration = Duration::from_secs(30);

/// The next speed after `rate`, wrapping to the slowest.
pub(in crate::desktop) fn next_speed(rate: f32) -> f32 {
    SPEEDS
        .iter()
        .copied()
        .find(|s| *s > rate + 0.01)
        .unwrap_or(SPEEDS[0])
}
/// `1×`, `0.75×`.
pub(in crate::desktop) fn speed_text(rate: f32) -> String {
    let text = format!("{rate:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    format!("{text}×")
}
/// `0:05`, `12:03`, or `1:02:03` (with `hours`, `0:00:05`).
pub(in crate::desktop) fn clock(seconds: f64, hours: bool) -> String {
    let total = if seconds.is_finite() {
        seconds.max(0.0).floor() as u64
    } else {
        0
    };
    let (h, m, s) = (total / 3600, total / 60 % 60, total % 60);
    if hours || h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}
/// Elapsed and total time, in the same form: `0:05 / 3:05`.
pub(in crate::desktop) fn time_text(position: f64, duration: Option<f64>) -> String {
    let hours = duration.unwrap_or(position) >= 3600.0;
    match duration {
        Some(d) => format!("{} / {}", clock(position, hours), clock(d, hours)),
        None => clock(position, hours),
    }
}
/// Where a seek by `delta` lands: never before the start or past the end.
pub(in crate::desktop) fn seek_target(position: f64, delta: f64, duration: Option<f64>) -> f64 {
    let t = position + delta;
    let end = duration
        .filter(|d| d.is_finite() && *d > 0.0)
        .unwrap_or(f64::MAX);
    if t.is_finite() {
        t.clamp(0.0, end)
    } else {
        0.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum Status {
    Loading,
    Ready,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) enum Cmd {
    Play,
    Pause,
    Seek(f64),
    Volume(f32),
    Rate(f32),
    Loop(bool),
}

/// What a player shows and means to do, shared by the UI and its worker.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct Model {
    pub status: Status,
    pub duration: Option<f64>,
    pub position: f64,
    /// The reader wants it playing.
    pub playing: bool,
    pub volume: f32,
    pub rate: f32,
    pub looping: bool,
    /// It played to the end and stopped there.
    pub ended: bool,
    pub size: Option<[u32; 2]>,
    pub fps: Option<f32>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            status: Status::Loading,
            duration: None,
            position: 0.0,
            playing: false,
            volume: 1.0,
            rate: 1.0,
            looping: false,
            ended: false,
            size: None,
            fps: None,
        }
    }
}
impl Model {
    /// The reader's intent, applied at once (the engine follows).
    pub fn apply(&mut self, cmd: &Cmd) {
        match cmd {
            Cmd::Play => {
                if self.ended {
                    self.position = 0.0;
                    self.ended = false;
                }
                self.playing = true;
            }
            Cmd::Pause => self.playing = false,
            Cmd::Seek(t) => {
                self.position = seek_target(*t, 0.0, self.duration);
                self.ended = false;
            }
            Cmd::Volume(v) => self.volume = v.clamp(0.0, 1.0),
            Cmd::Rate(r) => self.rate = r.clamp(SPEEDS[0], SPEEDS[SPEEDS.len() - 1]),
            Cmd::Loop(on) => self.looping = *on,
        }
    }
    /// The play/pause button: what it asks for.
    pub fn toggle(&self) -> Vec<Cmd> {
        if self.playing {
            vec![Cmd::Pause]
        } else if self.ended {
            vec![Cmd::Seek(0.0), Cmd::Play]
        } else {
            vec![Cmd::Play]
        }
    }
    /// ← and →.
    pub fn seek_by(&self, delta: f64) -> Cmd {
        Cmd::Seek(seek_target(self.position, delta, self.duration))
    }
    /// The engine's report. At the end: back to the start when looping
    /// (the commands returned), otherwise stopped there.
    pub fn tick(&mut self, position: f64, moving: bool) -> Vec<Cmd> {
        if position.is_finite() {
            self.position = position.max(0.0);
        }
        let at_end = self
            .duration
            .is_some_and(|d| d > 0.0 && self.position >= d - 0.06);
        if self.playing && at_end && !moving {
            if self.looping {
                return vec![Cmd::Seek(0.0), Cmd::Play];
            }
            self.playing = false;
            self.ended = true;
        }
        Vec::new()
    }
    /// How long the worker waits between looks at its engine.
    pub fn interval(&self, video: bool, visible: bool) -> Duration {
        match (&self.status, self.playing) {
            (Status::Loading, _) => Duration::from_millis(50),
            (Status::Ready, true) if video && visible => {
                let fps = self.fps.unwrap_or(30.0).clamp(1.0, MAX_FPS);
                Duration::from_secs_f32(1.0 / fps)
            }
            (Status::Ready, true) => Duration::from_millis(200),
            _ => Duration::from_millis(250),
        }
    }
}

// ---------------------------------------------------------------- engines

/// One video picture: opaque RGBA rows.
#[derive(Clone, Debug, PartialEq)]
pub(in crate::desktop) struct Frame {
    pub size: [u32; 2],
    pub rgba: Vec<u8>,
}
/// A playing file. It lives on its worker thread only.
pub(in crate::desktop) trait Engine {
    /// `Ok(true)` once it can play.
    fn ready(&mut self) -> Result<bool, String>;
    /// Length, picture size and frame rate, when known.
    fn info(&self) -> (Option<f64>, Option<[u32; 2]>, Option<f32>);
    /// The first picture of a video.
    fn poster(&mut self) -> Option<Frame>;
    fn play(&mut self, rate: f32);
    fn pause(&mut self);
    fn seek(&mut self, seconds: f64);
    fn set_volume(&mut self, volume: f32);
    fn set_rate(&mut self, rate: f32);
    fn position(&mut self) -> f64;
    fn moving(&mut self) -> bool;
    /// A new video picture since the last one, if any.
    fn frame(&mut self) -> Option<Frame>;
}
/// Makes engines; shared with worker threads.
pub(in crate::desktop) trait Backend: Send + Sync {
    fn open(&self, path: &Path, video: bool) -> Result<Box<dyn Engine>, String>;
}

/// AVFoundation, on macOS.
#[cfg(target_os = "macos")]
pub(in crate::desktop) struct System;
#[cfg(target_os = "macos")]
impl Backend for System {
    fn open(&self, path: &Path, video: bool) -> Result<Box<dyn Engine>, String> {
        Ok(Box::new(Av(super::av::AvPlayer::open(path, video)?)))
    }
}
#[cfg(target_os = "macos")]
struct Av(super::av::AvPlayer);
#[cfg(target_os = "macos")]
impl Engine for Av {
    fn ready(&mut self) -> Result<bool, String> {
        self.0.ready()
    }
    fn info(&self) -> (Option<f64>, Option<[u32; 2]>, Option<f32>) {
        let p = &self.0.probe;
        (p.duration, p.size, p.fps)
    }
    fn poster(&mut self) -> Option<Frame> {
        let (size, rgba) = self.0.poster(super::av::MAX_FRAME_SIDE)?;
        Some(Frame { size, rgba })
    }
    fn play(&mut self, rate: f32) {
        self.0.play(rate)
    }
    fn pause(&mut self) {
        self.0.pause()
    }
    fn seek(&mut self, seconds: f64) {
        self.0.seek(seconds)
    }
    fn set_volume(&mut self, volume: f32) {
        self.0.set_volume(volume)
    }
    fn set_rate(&mut self, rate: f32) {
        self.0.set_rate(rate)
    }
    fn position(&mut self) -> f64 {
        self.0.position()
    }
    fn moving(&mut self) -> bool {
        self.0.moving()
    }
    fn frame(&mut self) -> Option<Frame> {
        let (size, rgba) = self.0.frame()?;
        Some(Frame { size, rgba })
    }
}

/// The platform's engine maker, if it has one.
fn system_backend() -> Option<Arc<dyn Backend>> {
    #[cfg(target_os = "macos")]
    {
        Some(Arc::new(System))
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

// ---------------------------------------------------------------- the worker

struct Shared {
    model: Model,
    /// The newest video picture, made ready for upload on the worker.
    frame: Option<egui::ColorImage>,
    /// The UI drew a frame (the window is showing).
    heartbeat: Instant,
    /// The video was on screen.
    visible: Instant,
}
fn lock_shared(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

/// The UI's side of one player.
pub(in crate::desktop) struct Handle {
    tx: mpsc::Sender<Cmd>,
    shared: Arc<Mutex<Shared>>,
    /// A copy of the shared state, taken each frame it is drawn.
    pub model: Model,
    texture: Option<egui::TextureHandle>,
    /// Pictures uploaded so far (tests and diagnostics).
    pub uploads: u64,
    /// The video spans the column.
    pub wide: bool,
}
impl Handle {
    fn start(backend: Arc<dyn Backend>, path: PathBuf, video: bool, ctx: egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        let now = Instant::now();
        let shared = Arc::new(Mutex::new(Shared {
            model: Model::default(),
            frame: None,
            heartbeat: now,
            visible: now,
        }));
        let worker = shared.clone();
        let spawned = std::thread::Builder::new()
            .name("note-lab-player".into())
            .spawn(move || run(backend, path, video, worker, rx, ctx));
        if spawned.is_err() {
            lock_shared(&shared).model.status = Status::Failed("no player thread".into());
        }
        Self {
            tx,
            shared,
            model: Model::default(),
            texture: None,
            uploads: 0,
            wide: false,
        }
    }
    /// Ask for something: the state changes at once, the engine follows.
    pub fn send(&mut self, cmd: Cmd) {
        self.model.apply(&cmd);
        lock_shared(&self.shared).model.apply(&cmd);
        let _ = self.tx.send(cmd);
    }
    /// Take the worker's state and any new picture (uploaded here: the
    /// only work the UI thread does for a playing video).
    fn sync(&mut self, ctx: &egui::Context, name: &str) {
        let frame = {
            let mut s = lock_shared(&self.shared);
            self.model = s.model.clone();
            s.frame.take()
        };
        if let Some(image) = frame {
            match &mut self.texture {
                Some(t) if t.size() == image.size => t.set(image, egui::TextureOptions::LINEAR),
                _ => {
                    self.texture = Some(ctx.load_texture(
                        format!("video:{name}"),
                        image,
                        egui::TextureOptions::LINEAR,
                    ))
                }
            }
            self.uploads += 1;
        }
    }
    fn beat(&self, visible: bool) {
        let mut s = lock_shared(&self.shared);
        let now = Instant::now();
        s.heartbeat = now;
        if visible {
            s.visible = now;
        }
    }
    pub fn texture(&self) -> Option<(egui::TextureId, [usize; 2])> {
        self.texture.as_ref().map(|t| (t.id(), t.size()))
    }
}

/// A picture as egui's image, checked against its size.
fn color_image(f: Frame) -> Option<egui::ColorImage> {
    (f.rgba.len() == f.size[0] as usize * f.size[1] as usize * 4).then(|| {
        egui::ColorImage::from_rgba_unmultiplied([f.size[0] as usize, f.size[1] as usize], &f.rgba)
    })
}

/// The worker: owns the engine, follows the shared state, reports back.
fn run(
    backend: Arc<dyn Backend>,
    path: PathBuf,
    video: bool,
    shared: Arc<Mutex<Shared>>,
    rx: mpsc::Receiver<Cmd>,
    ctx: egui::Context,
) {
    let mut engine = match backend.open(&path, video) {
        Ok(e) => e,
        Err(reason) => {
            lock_shared(&shared).model.status = Status::Failed(reason);
            ctx.request_repaint();
            return;
        }
    };
    let (duration, size, fps) = engine.info();
    let poster = if video { engine.poster() } else { None };
    {
        let mut s = lock_shared(&shared);
        s.model.duration = duration;
        s.model.size = size.or(poster.as_ref().map(|p| p.size));
        s.model.fps = fps;
        s.frame = poster.and_then(color_image);
    }
    ctx.request_repaint();
    let mut ready = false;
    let opened = Instant::now();
    let mut pending_seek: Option<f64> = None;
    let mut settle_until = Instant::now();
    let mut moving = false;
    let mut volume = 1.0f32;
    let mut rate = 1.0f32;
    loop {
        let (interval, playing) = {
            let s = lock_shared(&shared);
            let visible = s.visible.elapsed() < Duration::from_millis(400);
            (s.model.interval(video, visible), s.model.playing)
        };
        let mut cmds = Vec::new();
        match rx.recv_timeout(interval) {
            Ok(cmd) => cmds.push(cmd),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
        }
        cmds.extend(rx.try_iter());
        for cmd in &cmds {
            if let Cmd::Seek(t) = cmd {
                pending_seek = Some(*t);
            }
        }
        if !ready {
            match engine.ready() {
                Ok(true) => {
                    ready = true;
                    lock_shared(&shared).model.status = Status::Ready;
                    ctx.request_repaint();
                }
                Ok(false) => {
                    // Still loading after a long while: look less often.
                    if opened.elapsed() > Duration::from_secs(10) {
                        std::thread::sleep(Duration::from_millis(450));
                    }
                    continue;
                }
                Err(reason) => {
                    lock_shared(&shared).model.status = Status::Failed(reason);
                    ctx.request_repaint();
                    return;
                }
            }
        }
        if let Some(t) = pending_seek.take() {
            engine.seek(t);
            settle_until = Instant::now() + Duration::from_millis(300);
        }
        // Follow the shared state: volume, speed, play or pause.
        let (want, want_volume, want_rate, stale) = {
            let s = lock_shared(&shared);
            (
                s.model.playing,
                s.model.volume,
                s.model.rate,
                s.heartbeat.elapsed() > WATCHDOG,
            )
        };
        if (want_volume - volume).abs() > f32::EPSILON {
            engine.set_volume(want_volume);
            volume = want_volume;
        }
        let want = if want && stale {
            // No frame drawn for a while: the window is hidden. Stop.
            lock_shared(&shared).model.playing = false;
            false
        } else {
            want
        };
        if want && !moving {
            engine.play(want_rate);
            rate = want_rate;
        } else if want && (want_rate - rate).abs() > f32::EPSILON {
            engine.set_rate(want_rate);
            rate = want_rate;
        } else if !want && moving {
            engine.pause();
        }
        moving = engine.moving();
        let position = engine.position();
        let settled = Instant::now() >= settle_until;
        let (again, show) = {
            let mut s = lock_shared(&shared);
            let again = if settled {
                s.model.tick(position, moving)
            } else {
                s.model.position = position.max(0.0);
                Vec::new()
            };
            for cmd in &again {
                s.model.apply(cmd);
            }
            let visible = s.visible.elapsed() < Duration::from_millis(400);
            (again, video && visible && (playing || !settled))
        };
        for cmd in again {
            if let Cmd::Seek(t) = cmd {
                engine.seek(t);
                settle_until = Instant::now() + Duration::from_millis(300);
            }
        }
        if show {
            // Converted here, so the UI thread only uploads it.
            if let Some(image) = engine.frame().and_then(color_image) {
                lock_shared(&shared).frame = Some(image);
            }
        }
        if want || playing || !cmds.is_empty() || show {
            ctx.request_repaint();
        }
    }
    engine.pause();
}

// ---------------------------------------------------------------- the registry

struct Entry {
    handle: Handle,
    path: PathBuf,
    /// The frame it was last drawn in, and what the window showed then.
    drawn: u64,
    view: u64,
    drawn_at: Instant,
}
/// Every player of the open window, in egui's memory.
pub(in crate::desktop) struct Players {
    entries: HashMap<egui::Id, Entry>,
    frame: u64,
    view: u64,
    backend: Option<Arc<dyn Backend>>,
    /// Occurrences of each (note, file) drawn this frame.
    seen: HashMap<(Option<String>, String), usize>,
    /// The video shown over the whole window.
    pub full: Option<egui::Id>,
}
impl Default for Players {
    fn default() -> Self {
        Self {
            entries: HashMap::new(),
            frame: 0,
            view: 0,
            backend: system_backend(),
            seen: HashMap::new(),
            full: None,
        }
    }
}
pub(in crate::desktop) type SharedPlayers = Arc<Mutex<Players>>;
pub(in crate::desktop) fn players(ctx: &egui::Context) -> SharedPlayers {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_insert_with(egui::Id::new("media_players"), SharedPlayers::default)
            .clone()
    })
}
pub(in crate::desktop) fn lock(p: &SharedPlayers) -> std::sync::MutexGuard<'_, Players> {
    p.lock().unwrap_or_else(|e| e.into_inner())
}
/// Use another engine maker (tests use a fake one so nothing sounds).
#[cfg(test)]
pub(in crate::desktop) fn install_backend(ctx: &egui::Context, backend: Arc<dyn Backend>) {
    let shared = players(ctx);
    let mut p = lock(&shared);
    p.entries.clear();
    p.backend = Some(backend);
}
impl Players {
    /// After a frame is drawn: pause what left the view, close what is long
    /// gone, and start the next frame's count.
    pub(in crate::desktop) fn end_frame(&mut self, view: u64, hidden: bool) {
        let frame = self.frame;
        for e in self.entries.values_mut() {
            e.handle.beat(false);
            let gone = e.drawn != frame && (e.view != view || e.drawn_at.elapsed() > UNSEEN_PAUSE);
            if e.handle.model.playing && (hidden || gone) {
                e.handle.send(Cmd::Pause);
            }
        }
        if self.full.is_some_and(|id| {
            self.entries
                .get(&id)
                .is_none_or(|e| e.drawn != frame && e.view != view)
        }) {
            self.full = None;
        }
        // Paused players long out of view are closed; and never more than
        // `MAX_PLAYERS` at once.
        self.entries.retain(|_, e| {
            e.handle.model.playing || e.drawn == frame || e.drawn_at.elapsed() < IDLE_CLOSE
        });
        if self.entries.len() > MAX_PLAYERS {
            let mut idle: Vec<(Instant, egui::Id)> = self
                .entries
                .iter()
                .filter(|(_, e)| !e.handle.model.playing && e.drawn != frame)
                .map(|(id, e)| (e.drawn_at, *id))
                .collect();
            idle.sort_by_key(|(at, _)| *at);
            for (_, id) in idle.into_iter().take(self.entries.len() - MAX_PLAYERS) {
                self.entries.remove(&id);
            }
        }
        self.view = view;
        self.frame += 1;
        self.seen.clear();
    }
    /// Pause every player but `keep`.
    fn solo(&mut self, keep: egui::Id) {
        for (id, e) in self.entries.iter_mut() {
            if *id != keep && e.handle.model.playing {
                e.handle.send(Cmd::Pause);
            }
        }
    }
    #[cfg(test)]
    pub(in crate::desktop) fn playing(&self) -> usize {
        self.entries
            .values()
            .filter(|e| e.handle.model.playing)
            .count()
    }
    #[cfg(test)]
    pub(in crate::desktop) fn handle(&self, id: egui::Id) -> Option<&Handle> {
        self.entries.get(&id).map(|e| &e.handle)
    }
    #[cfg(test)]
    pub(in crate::desktop) fn ids(&self) -> Vec<egui::Id> {
        self.entries.keys().copied().collect()
    }
}

// ---------------------------------------------------------------- drawing

/// The kind of player a file gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::desktop) enum Kind {
    Sound,
    Video,
}

/// Commands from one frame's clicks and keys.
#[derive(Default)]
struct Asked {
    cmds: Vec<Cmd>,
    wide: Option<bool>,
    full: Option<bool>,
}

/// A player for `path` in the note. `None` when this platform cannot play
/// (the caller then shows the file's card).
pub(in crate::desktop) fn show(
    ui: &mut egui::Ui,
    image: &images::ImageRef,
    path: &Path,
    kind: Kind,
) -> Option<egui::Response> {
    let ctx = ui.ctx().clone();
    let shared = players(&ctx);
    let note = images::scope_note();
    let id = {
        let mut guard = lock(&shared);
        let p: &mut Players = &mut guard;
        let backend = p.backend.clone()?;
        let n = p
            .seen
            .entry((note.clone(), image.target.clone()))
            .or_default();
        *n += 1;
        let id = egui::Id::new(("media_player", &note, &image.target, *n));
        let (frame, view) = (p.frame, p.view);
        let fresh = || Entry {
            handle: Handle::start(
                backend.clone(),
                path.to_path_buf(),
                kind == Kind::Video,
                ctx.clone(),
            ),
            path: path.to_path_buf(),
            drawn: frame,
            view,
            drawn_at: Instant::now(),
        };
        let entry = p.entries.entry(id).or_insert_with(fresh);
        if entry.path != path {
            // The embed now names another file: a new player.
            *entry = fresh();
        }
        entry.drawn = frame;
        entry.view = view;
        entry.drawn_at = Instant::now();
        entry.handle.sync(&ctx, image.name());
        id
    };
    let (model, texture, wide) = {
        let p = lock(&shared);
        let e = p.entries.get(&id)?;
        (e.handle.model.clone(), e.handle.texture(), e.handle.wide)
    };
    if let Status::Failed(reason) = &model.status {
        return Some(failed_card(ui, image, path, kind, reason));
    }
    let name = image.name().to_owned();
    let mut asked = Asked::default();
    // Keys, before any control can take them: Space plays and pauses,
    // ← and → seek, while one of this player's controls has focus.
    let focused = ctx
        .memory(|m| m.focused())
        .is_some_and(|f| control_ids(id).contains(&f));
    if focused {
        let (space, left, right) = ctx.input_mut(|i| {
            (
                i.consume_key(egui::Modifiers::NONE, egui::Key::Space),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
                i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
            )
        });
        if space {
            asked.cmds.extend(model.toggle());
        }
        if left {
            asked.cmds.push(model.seek_by(-SEEK_STEP));
        }
        if right {
            asked.cmds.push(model.seek_by(SEEK_STEP));
        }
    }
    let width = ui.available_width().clamp(1.0, 4000.0);
    let response = egui::Frame::NONE
        .fill(theme::surface())
        .stroke(egui::Stroke::new(1.0, theme::rule()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            let inner = if kind == Kind::Video {
                let natural = model.size.map_or(640.0, |s| s[0] as f32);
                let w = if wide {
                    width - 24.0
                } else {
                    image
                        .width
                        .map_or(natural.min(640.0), |w| w as f32)
                        .min(width - 24.0)
                };
                w.max(120.0)
            } else {
                (width - 24.0).clamp(1.0, 536.0)
            };
            ui.set_width(inner);
            if kind == Kind::Video {
                let visible = video_picture(ui, id, &name, &model, texture, inner, &mut asked);
                if let Some(e) = lock(&shared).entries.get(&id) {
                    e.handle.beat(visible);
                }
                ui.add_space(8.0);
            }
            controls(ui, id, image, path, kind, &model, wide, &mut asked);
        })
        .response;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            true,
            format!(
                "{} — {}",
                image.alt,
                if kind == Kind::Video {
                    "video player"
                } else {
                    "sound player"
                }
            ),
        )
    });
    apply(&ctx, &shared, id, asked);
    if model.playing {
        // The scrubber and time move.
        ctx.request_repaint_after(Duration::from_millis(250));
    }
    Some(response)
}

fn control_ids(id: egui::Id) -> [egui::Id; 7] {
    [
        id.with("play"),
        id.with("seek"),
        id.with("volume"),
        id.with("speed"),
        id.with("loop"),
        id.with("picture"),
        id.with("wide"),
    ]
}

/// Send what this frame asked for; starting one player pauses the others.
fn apply(ctx: &egui::Context, shared: &SharedPlayers, id: egui::Id, asked: Asked) {
    if asked.cmds.is_empty() && asked.wide.is_none() && asked.full.is_none() {
        return;
    }
    let mut p = lock(shared);
    if asked.cmds.contains(&Cmd::Play) {
        p.solo(id);
    }
    if let Some(full) = asked.full {
        p.full = full.then_some(id);
    }
    if let Some(e) = p.entries.get_mut(&id) {
        for cmd in asked.cmds {
            e.handle.send(cmd);
        }
        if let Some(wide) = asked.wide {
            e.handle.wide = wide;
        }
    }
    ctx.request_repaint();
}

/// The video's picture at its shape; a click plays or pauses. True when it
/// is on screen.
fn video_picture(
    ui: &mut egui::Ui,
    id: egui::Id,
    name: &str,
    model: &Model,
    texture: Option<(egui::TextureId, [usize; 2])>,
    width: f32,
    asked: &mut Asked,
) -> bool {
    let shape = texture
        .map(|(_, s)| [s[0] as f32, s[1] as f32])
        .or(model.size.map(|s| [s[0] as f32, s[1] as f32]))
        .unwrap_or([16.0, 9.0]);
    let height = (width * shape[1] / shape[0].max(1.0)).clamp(40.0, 4000.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
    let response = ui.interact(rect, id.with("picture"), egui::Sense::click());
    let visible = ui.is_rect_visible(rect);
    if visible {
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6, Color32::from_rgb(12, 12, 14));
        if let Some((tex, _)) = texture {
            let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            painter.image(tex, rect, uv, Color32::WHITE);
        } else {
            painter.text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                if model.status == Status::Loading {
                    "Loading video…"
                } else {
                    ""
                },
                egui::FontId::proportional(12.5),
                Color32::from_gray(200),
            );
        }
        if !model.playing {
            // A large play mark over the picture.
            let c = rect.center();
            painter.circle_filled(c, 26.0, Color32::from_black_alpha(150));
            play_glyph(&painter, c, 11.0, Color32::WHITE);
        }
    }
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Image,
            true,
            format!(
                "Video {name}{}",
                if model.playing { ", playing" } else { "" }
            ),
        )
    });
    if response.clicked() {
        asked.cmds.extend(model.toggle());
        response.request_focus();
    }
    visible
}

fn play_glyph(painter: &egui::Painter, c: egui::Pos2, r: f32, color: Color32) {
    painter.add(egui::Shape::convex_polygon(
        vec![
            c + Vec2::new(-0.6 * r, -r),
            c + Vec2::new(r, 0.0),
            c + Vec2::new(-0.6 * r, r),
        ],
        color,
        egui::Stroke::NONE,
    ));
}
fn pause_glyph(painter: &egui::Painter, c: egui::Pos2, r: f32, color: Color32) {
    for dx in [-0.45 * r, 0.45 * r] {
        painter.rect_filled(
            egui::Rect::from_center_size(c + Vec2::new(dx, 0.0), Vec2::new(0.42 * r, 1.8 * r)),
            1,
            color,
        );
    }
}

/// Play/pause, the name and what it is, Open; then time, scrubber, volume,
/// speed and loop (and, for a video, full width and full window).
#[allow(clippy::too_many_arguments)]
fn controls(
    ui: &mut egui::Ui,
    id: egui::Id,
    image: &images::ImageRef,
    path: &Path,
    kind: Kind,
    model: &Model,
    wide: bool,
    asked: &mut Asked,
) {
    let name = image.name();
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_uppercase();
    let what = if kind == Kind::Video {
        "Video"
    } else {
        "Sound"
    };
    let detail = match (&model.status, model.duration) {
        (_, Some(d)) => format!("{what} · {ext} · {}", super::super::render::text::clock(d)),
        (Status::Loading, None) => format!("{what} · {ext} · reading…"),
        _ => format!("{what} · {ext}"),
    };
    let ready = model.status == Status::Ready;
    let mut clicked_any = false;
    ui.horizontal(|ui| {
        // Play / pause.
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(34.0), egui::Sense::hover());
        let play = ui.interact(rect, id.with("play"), egui::Sense::click());
        let label = format!("{} {name}", if model.playing { "Pause" } else { "Play" });
        play.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &label));
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let fill = if play.hovered() {
                theme::accent_hover()
            } else {
                theme::accent_fill()
            };
            painter.circle_filled(rect.center(), 16.0, fill);
            if play.has_focus() {
                painter.circle_stroke(rect.center(), 18.5, egui::Stroke::new(1.5, theme::focus()));
            }
            if model.playing {
                pause_glyph(painter, rect.center(), 7.0, Color32::WHITE);
            } else {
                play_glyph(
                    painter,
                    rect.center() + Vec2::new(1.5, 0.0),
                    7.0,
                    Color32::WHITE,
                );
            }
        }
        if play.on_hover_text(&label).clicked() {
            asked.cmds.extend(model.toggle());
            clicked_any = true;
        }
        ui.add_space(4.0);
        let room = (ui.available_width() - 64.0).max(40.0);
        ui.vertical(|ui| {
            ui.set_width(room);
            ui.add(egui::Label::new(RichText::new(&image.alt).size(14.5).color(ink())).truncate());
            ui.add(egui::Label::new(RichText::new(&detail).size(12.5).color(muted())).truncate());
        });
        let open = ui.add(chrome::Action::new("Open").small());
        open.widget_info(|| {
            egui::WidgetInfo::labeled(egui::WidgetType::Button, true, format!("Open {name}"))
        });
        if open.on_hover_text("Open in its own app").clicked() {
            super::super::open_with::open(ui.ctx(), path);
        }
    });
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        let time = time_text(model.position, model.duration);
        let elapsed_text = time.split(" / ").next().unwrap_or("").to_owned();
        let total_text = time.split(" / ").nth(1).unwrap_or("–:––").to_owned();
        ui.label(RichText::new(&elapsed_text).size(12.0).color(muted()));
        // From the right: the buttons, the volume and the length; the
        // scrubber takes the room left between the two times.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if kind == Kind::Video {
                let full = ui.add(
                    chrome::Action::new("Expand")
                        .role(chrome::Role::Quiet)
                        .small(),
                );
                full.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Full window {name}"),
                    )
                });
                if full.on_hover_text("Show over the whole window").clicked() {
                    asked.full = Some(true);
                }
                let w = ui.add(
                    chrome::Action::new("Wide")
                        .role(chrome::Role::Quiet)
                        .toggle(wide)
                        .small(),
                );
                w.widget_info(|| {
                    egui::WidgetInfo::selected(
                        egui::WidgetType::Checkbox,
                        true,
                        wide,
                        format!("Full width {name}"),
                    )
                });
                if w.on_hover_text("Use the column's full width").clicked() {
                    asked.wide = Some(!wide);
                }
            }
            let looping = ui.add(
                chrome::Action::new("Loop")
                    .role(chrome::Role::Quiet)
                    .toggle(model.looping)
                    .small(),
            );
            looping.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::WidgetType::Checkbox,
                    true,
                    model.looping,
                    format!("Loop {name}"),
                )
            });
            if looping.clicked() {
                asked.cmds.push(Cmd::Loop(!model.looping));
                clicked_any = true;
            }
            let speed_label = speed_text(model.rate);
            let speed = ui.add(
                chrome::Action::new(&speed_label)
                    .role(chrome::Role::Quiet)
                    .small(),
            );
            speed.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::WidgetType::Button,
                    true,
                    format!("Speed {speed_label} for {name}"),
                )
            });
            if speed.on_hover_text("Playback speed").clicked() {
                asked.cmds.push(Cmd::Rate(next_speed(model.rate)));
                clicked_any = true;
            }
            if let Some(v) = volume(ui, id, name, model.volume) {
                asked.cmds.push(Cmd::Volume(v));
                clicked_any = true;
            }
            ui.label(RichText::new(&total_text).size(12.0).color(muted()));
            let track = ui.available_width().max(40.0);
            if let Some(t) = scrubber(ui, id, name, model, track, ready) {
                asked.cmds.push(Cmd::Seek(t));
                clicked_any = true;
            }
        });
    });
    if clicked_any {
        ui.memory_mut(|m| m.request_focus(id.with("play")));
    }
}

/// The position bar: click or drag to seek. Returns where to.
fn scrubber(
    ui: &mut egui::Ui,
    id: egui::Id,
    name: &str,
    model: &Model,
    width: f32,
    ready: bool,
) -> Option<f64> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 22.0), egui::Sense::hover());
    let sense = if ready {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::hover()
    };
    let response = ui.interact(rect, id.with("seek"), sense);
    let duration = model.duration.filter(|d| *d > 0.0);
    let drag_key = id.with("seek_drag");
    let mut fraction = duration.map_or(0.0, |d| (model.position / d).clamp(0.0, 1.0) as f32);
    let mut seek = None;
    if let (Some(d), Some(pos)) = (duration, response.interact_pointer_pos()) {
        let f = ((pos.x - rect.left()) / rect.width().max(1.0)).clamp(0.0, 1.0);
        fraction = f;
        ui.data_mut(|m| m.insert_temp(drag_key, f));
        if response.clicked() {
            seek = Some(f64::from(f) * d);
        }
    }
    if response.drag_stopped() {
        if let (Some(d), Some(f)) = (duration, ui.data(|m| m.get_temp::<f32>(drag_key))) {
            seek = Some(f64::from(f) * d);
        }
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let track = egui::Rect::from_center_size(rect.center(), Vec2::new(rect.width(), 4.0));
        painter.rect_filled(track, 2, theme::rule_strong());
        let filled = egui::Rect::from_min_max(
            track.min,
            egui::pos2(track.left() + track.width() * fraction, track.bottom()),
        );
        painter.rect_filled(filled, 2, theme::accent_fill());
        let knob = egui::pos2(track.left() + track.width() * fraction, track.center().y);
        let r = if response.hovered() || response.dragged() {
            6.5
        } else {
            5.0
        };
        painter.circle_filled(knob, r, theme::accent_fill());
        if response.has_focus() {
            painter.rect_stroke(
                rect.expand(1.0),
                4,
                egui::Stroke::new(1.5, theme::focus()),
                egui::StrokeKind::Outside,
            );
        }
    }
    let value = model.position;
    response.widget_info(|| egui::WidgetInfo::slider(true, value, format!("Position in {name}")));
    seek
}

/// A small volume bar. Returns the new volume while it is dragged.
fn volume(ui: &mut egui::Ui, id: egui::Id, name: &str, volume: f32) -> Option<f32> {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(64.0, 22.0), egui::Sense::hover());
    let response = ui.interact(rect, id.with("volume"), egui::Sense::click_and_drag());
    let mut out = None;
    let mut level = volume;
    if let Some(pos) = response.interact_pointer_pos() {
        level = ((pos.x - rect.left() - 14.0) / (rect.width() - 14.0)).clamp(0.0, 1.0);
        if (level - volume).abs() > 0.005 {
            out = Some(level);
        }
    }
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        // A speaker.
        let c = egui::pos2(rect.left() + 5.0, rect.center().y);
        painter.add(egui::Shape::convex_polygon(
            vec![
                c + Vec2::new(-3.0, -2.0),
                c + Vec2::new(0.0, -2.0),
                c + Vec2::new(4.0, -5.5),
                c + Vec2::new(4.0, 5.5),
                c + Vec2::new(0.0, 2.0),
                c + Vec2::new(-3.0, 2.0),
            ],
            muted(),
            egui::Stroke::NONE,
        ));
        let track = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 14.0, rect.center().y - 1.5),
            egui::pos2(rect.right(), rect.center().y + 1.5),
        );
        painter.rect_filled(track, 1, theme::rule_strong());
        let filled = egui::Rect::from_min_max(
            track.min,
            egui::pos2(track.left() + track.width() * level, track.bottom()),
        );
        painter.rect_filled(filled, 1, muted());
        if response.has_focus() {
            painter.rect_stroke(
                rect.expand(1.0),
                4,
                egui::Stroke::new(1.5, theme::focus()),
                egui::StrokeKind::Outside,
            );
        }
    }
    response.widget_info(|| {
        egui::WidgetInfo::slider(true, f64::from(level), format!("Volume of {name}"))
    });
    out
}

/// A player that could not load: the file's card with the reason, and Open.
fn failed_card(
    ui: &mut egui::Ui,
    image: &images::ImageRef,
    path: &Path,
    kind: Kind,
    reason: &str,
) -> egui::Response {
    let name = image.name().to_owned();
    let detail = format!(
        "{} · could not play here: {reason}",
        if kind == Kind::Video {
            "Video"
        } else {
            "Sound"
        }
    );
    let response = egui::Frame::NONE
        .fill(theme::surface())
        .stroke(egui::Stroke::new(1.0, theme::rule()))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(12, 9))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().clamp(1.0, 560.0));
            ui.horizontal(|ui| {
                let room = (ui.available_width() - 58.0).max(40.0);
                ui.vertical(|ui| {
                    ui.set_width(room);
                    ui.add(
                        egui::Label::new(RichText::new(&image.alt).size(14.5).color(ink()))
                            .truncate(),
                    );
                    ui.add(
                        egui::Label::new(RichText::new(&detail).size(12.5).color(muted())).wrap(),
                    );
                });
                let open = ui.add(chrome::Action::new("Open").small());
                open.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Button,
                        true,
                        format!("Open {name}"),
                    )
                });
                if open.on_hover_text("Open in its own app").clicked() {
                    super::super::open_with::open(ui.ctx(), path);
                }
            });
        })
        .response;
    response.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Other,
            true,
            format!("{} — {detail}", image.alt),
        )
    });
    response
}

/// The video shown over the whole window, with the same controls.
pub(in crate::desktop) fn full_window(ctx: &egui::Context) {
    let shared = players(ctx);
    let Some(id) = lock(&shared).full else {
        return;
    };
    let (model, texture, path) = {
        let p = lock(&shared);
        let Some(e) = p.entries.get(&id) else {
            return;
        };
        (e.handle.model.clone(), e.handle.texture(), e.path.clone())
    };
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let image = images::ImageRef {
        target: name.clone(),
        wiki: true,
        alt: name.clone(),
        width: None,
    };
    let mut asked = Asked::default();
    let screen = ctx.screen_rect();
    // Over the whole window its keys need no focus: Escape closes, Space
    // plays and pauses, ← and → seek.
    let (close, space, left, right) = ctx.input_mut(|i| {
        (
            i.consume_key(egui::Modifiers::NONE, egui::Key::Escape),
            i.consume_key(egui::Modifiers::NONE, egui::Key::Space),
            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft),
            i.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight),
        )
    });
    if space {
        asked.cmds.extend(model.toggle());
    }
    if left {
        asked.cmds.push(model.seek_by(-SEEK_STEP));
    }
    if right {
        asked.cmds.push(model.seek_by(SEEK_STEP));
    }
    // Its own widget ids: the player in the note is drawn this frame too.
    let full = id.with("full_window");
    egui::Area::new(egui::Id::new("media_full_window"))
        .order(egui::Order::Foreground)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            let painter = ui.painter();
            painter.rect_filled(screen, 0, Color32::from_black_alpha(235));
            let bar = 96.0;
            let room = egui::Rect::from_min_max(
                screen.min + Vec2::new(24.0, 48.0),
                screen.max - Vec2::new(24.0, bar),
            );
            if let Some((tex, size)) = texture {
                let scale = (room.width() / size[0] as f32).min(room.height() / size[1] as f32);
                let at = egui::Rect::from_center_size(
                    room.center(),
                    Vec2::new(size[0] as f32, size[1] as f32) * scale,
                );
                let uv = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
                painter.image(tex, at, uv, Color32::WHITE);
                let r = ui.interact(at, full.with("picture"), egui::Sense::click());
                r.widget_info(|| {
                    egui::WidgetInfo::labeled(
                        egui::WidgetType::Image,
                        true,
                        format!("Video {name}"),
                    )
                });
                if r.clicked() {
                    asked.cmds.extend(model.toggle());
                }
            }
            let close_at = egui::Rect::from_min_size(
                egui::pos2(screen.right() - 48.0, screen.top() + 12.0),
                Vec2::splat(28.0),
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(close_at));
            if chrome::icon_button(&mut child, chrome::Icon::Close, "Close full window").clicked() {
                asked.full = Some(false);
            }
            let panel = egui::Rect::from_min_max(
                egui::pos2(room.center().x - 330.0, screen.bottom() - bar + 8.0),
                egui::pos2(room.center().x + 330.0, screen.bottom() - 8.0),
            );
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(panel));
            egui::Frame::NONE
                .fill(theme::surface())
                .corner_radius(10)
                .inner_margin(egui::Margin::symmetric(12, 8))
                .show(&mut child, |ui| {
                    ui.set_width(panel.width() - 24.0);
                    let wide = false;
                    controls(
                        ui,
                        full,
                        &image,
                        &path,
                        Kind::Video,
                        &model,
                        wide,
                        &mut asked,
                    );
                });
        });
    if close {
        asked.full = Some(false);
    }
    // The player keeps being drawn while it covers the window.
    if let Some(e) = lock(&shared).entries.get_mut(&id) {
        e.drawn_at = Instant::now();
        e.handle.beat(true);
    }
    apply(ctx, &shared, id, asked);
    if model.playing {
        ctx.request_repaint_after(Duration::from_millis(250));
    }
}

// ---------------------------------------------------------------- a fake engine

/// An engine with no sound or pictures of its own (tests): it is ready at
/// once, its clock runs while it plays, and each look while playing yields
/// a new solid-colour picture.
#[cfg(test)]
pub(in crate::desktop) struct Fake {
    pub duration: f64,
    pub size: Option<[u32; 2]>,
    pub fail: Option<String>,
}
#[cfg(test)]
impl Backend for Fake {
    fn open(&self, _path: &Path, video: bool) -> Result<Box<dyn Engine>, String> {
        if let Some(reason) = &self.fail {
            return Err(reason.clone());
        }
        Ok(Box::new(FakeEngine {
            duration: self.duration,
            size: if video { self.size } else { None },
            started: None,
            at: 0.0,
            rate: 1.0,
            frames: 0,
        }))
    }
}
#[cfg(test)]
struct FakeEngine {
    duration: f64,
    size: Option<[u32; 2]>,
    started: Option<Instant>,
    at: f64,
    rate: f32,
    frames: u32,
}
#[cfg(test)]
impl FakeEngine {
    fn now(&self) -> f64 {
        let moved = self
            .started
            .map_or(0.0, |s| s.elapsed().as_secs_f64() * f64::from(self.rate));
        (self.at + moved).min(self.duration)
    }
    fn picture(&self, shade: u8) -> Option<Frame> {
        let [w, h] = self.size?;
        let rgba = (0..w * h)
            .flat_map(|_| [shade, 40, 200 - shade / 2, 255])
            .collect();
        Some(Frame { size: [w, h], rgba })
    }
}
#[cfg(test)]
impl Engine for FakeEngine {
    fn ready(&mut self) -> Result<bool, String> {
        Ok(true)
    }
    fn info(&self) -> (Option<f64>, Option<[u32; 2]>, Option<f32>) {
        (Some(self.duration), self.size, Some(30.0))
    }
    fn poster(&mut self) -> Option<Frame> {
        self.picture(0)
    }
    fn play(&mut self, rate: f32) {
        self.at = self.now();
        if self.at >= self.duration {
            self.at = 0.0;
        }
        self.rate = rate;
        self.started = Some(Instant::now());
    }
    fn pause(&mut self) {
        self.at = self.now();
        self.started = None;
    }
    fn seek(&mut self, seconds: f64) {
        self.at = seconds.clamp(0.0, self.duration);
        if self.started.is_some() {
            self.started = Some(Instant::now());
        }
    }
    fn set_volume(&mut self, _volume: f32) {}
    fn set_rate(&mut self, rate: f32) {
        self.at = self.now();
        self.rate = rate;
        if self.started.is_some() {
            self.started = Some(Instant::now());
        }
    }
    fn position(&mut self) -> f64 {
        let now = self.now();
        if now >= self.duration && self.started.is_some() {
            self.at = self.duration;
            self.started = None;
        }
        now
    }
    fn moving(&mut self) -> bool {
        self.started.is_some()
    }
    fn frame(&mut self) -> Option<Frame> {
        self.started?;
        self.frames += 1;
        self.picture((self.frames * 37 % 200) as u8 + 40)
    }
}
