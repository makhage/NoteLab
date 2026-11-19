//! Debounced notebook preferences; rendering never waits for a metadata write.
use super::*;
use crate::{graph_preferences::GraphPreferences, pins::PinnedNotes};
use uuid::Uuid;

#[derive(Default)]
pub(super) struct Saved<T> {
    settings: T,
    revision: Option<String>,
}
pub(super) trait PreferenceData: Clone + Default + PartialEq + Send + 'static {
    const LABEL: &'static str;
    fn load(vault: &Vault) -> crate::Result<Saved<Self>>;
    fn save(vault: &Vault, expected: Option<&str>, target: &Self) -> crate::Result<Saved<Self>>;
    fn event(receipt: Receipt<Self>) -> AppEvent;
}
impl PreferenceData for GraphPreferences {
    const LABEL: &'static str = "Graph settings";
    fn load(vault: &Vault) -> crate::Result<Saved<Self>> {
        let s = vault.graph_preferences()?;
        Ok(Saved {
            settings: s.settings,
            revision: s.revision,
        })
    }
    fn save(vault: &Vault, expected: Option<&str>, target: &Self) -> crate::Result<Saved<Self>> {
        let s = vault.save_graph_preferences(expected, target)?;
        Ok(Saved {
            settings: s.settings,
            revision: s.revision,
        })
    }
    fn event(receipt: Receipt<Self>) -> AppEvent {
        AppEvent::PreferencesSaved(receipt)
    }
}
impl PreferenceData for PinnedNotes {
    const LABEL: &'static str = "Pinned notes";
    fn load(vault: &Vault) -> crate::Result<Saved<Self>> {
        let s = vault.pinned_notes()?;
        Ok(Saved {
            settings: s.settings,
            revision: s.revision,
        })
    }
    fn save(vault: &Vault, expected: Option<&str>, target: &Self) -> crate::Result<Saved<Self>> {
        let s = vault.save_pinned_notes(expected, target)?;
        Ok(Saved {
            settings: s.settings,
            revision: s.revision,
        })
    }
    fn event(receipt: Receipt<Self>) -> AppEvent {
        AppEvent::PinsSaved(receipt)
    }
}
struct Writer<T> {
    vault: Vault,
    saved: Saved<T>,
    sequence: u64,
    blocked: Option<String>,
}
pub(super) struct Session<T> {
    key: String,
    writer: Arc<Mutex<Writer<T>>>,
    observed: T,
    saved: T,
    sequence: u64,
    changed: Instant,
    inflight: Option<u64>,
    pub error: Option<String>,
    retryable: bool,
}
pub(super) struct Request<T> {
    key: String,
    writer: Arc<Mutex<Writer<T>>>,
    sequence: u64,
    target: T,
}
pub(super) struct Receipt<T> {
    key: String,
    sequence: u64,
    target: T,
    error: Option<String>,
    retryable: bool,
}
pub(super) type GraphSession = Session<GraphPreferences>;
pub(super) type WriteRequest = Request<GraphPreferences>;
pub(super) type WriteReceipt = Receipt<GraphPreferences>;
pub(super) type PinSession = Session<PinnedNotes>;
pub(super) type PinWriteRequest = Request<PinnedNotes>;
pub(super) type PinWriteReceipt = Receipt<PinnedNotes>;

impl<T: PreferenceData> Session<T> {
    pub fn load(vault: &Vault) -> Self {
        let (saved, error) = match T::load(vault) {
            Ok(saved) => (saved, None),
            Err(e) => (Saved::default(), Some(format!("{} for {} could not be loaded: {e}. Changes will last for this session only. Reopen the notebook after resolving the file or storage problem.", T::LABEL, vault.root().display()))),
        };
        Self {
            key: Uuid::new_v4().to_string(),
            observed: saved.settings.clone(),
            saved: saved.settings.clone(),
            sequence: 0,
            changed: Instant::now(),
            inflight: None,
            error: error.clone(),
            retryable: false,
            writer: Arc::new(Mutex::new(Writer {
                vault: vault.clone(),
                saved,
                sequence: 0,
                blocked: error,
            })),
        }
    }
    pub fn settings(&self) -> &T {
        &self.observed
    }
    pub fn status(&self) -> &'static str {
        if self.error.is_some() {
            "Not saved"
        } else if self.saved != self.observed || self.inflight.is_some() {
            "Saving…"
        } else {
            "Saved"
        }
    }
    pub fn observe(&mut self, settings: T) {
        if self.observed != settings {
            self.observed = settings;
            self.sequence += 1;
            self.changed = Instant::now();
        }
    }
    pub fn request(&mut self, force: bool) -> Option<Request<T>> {
        if (self.saved == self.observed && self.inflight.is_none())
            || (self.error.is_some() && !self.retryable)
        {
            return None;
        }
        if !force
            && (self.inflight.is_some() || self.changed.elapsed() < Duration::from_millis(400))
        {
            return None;
        }
        self.inflight = Some(self.sequence);
        Some(Request {
            key: self.key.clone(),
            writer: self.writer.clone(),
            sequence: self.sequence,
            target: self.observed.clone(),
        })
    }
    pub fn accept(&mut self, receipt: Receipt<T>) -> Option<String> {
        if receipt.key != self.key || self.inflight != Some(receipt.sequence) {
            return None;
        }
        self.inflight = None;
        self.retryable = receipt.retryable;
        self.error = receipt.error.clone();
        if receipt.error.is_some() {
            self.changed = Instant::now();
        } else {
            self.saved = receipt.target;
        }
        receipt.error
    }
}
impl<T: PreferenceData> Request<T> {
    pub fn run(self) -> Receipt<T> {
        // Only workers and the normal-exit fallback take this mutex.
        let mut writer = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        let mut error = None;
        let mut retryable = false;
        if self.sequence >= writer.sequence {
            writer.sequence = self.sequence;
            if let Some(reason) = &writer.blocked {
                error = Some(reason.clone());
            } else if self.target != writer.saved.settings {
                match T::save(
                    &writer.vault,
                    writer.saved.revision.as_deref(),
                    &self.target,
                ) {
                    Ok(saved) => writer.saved = saved,
                    Err(e) => {
                        retryable = matches!(e, crate::Error::Busy);
                        let message = format!("{} for {} were not saved: {e}. Your choices remain available in this session.", T::LABEL, writer.vault.root().display());
                        if !retryable {
                            writer.blocked = Some(message.clone());
                        }
                        error = Some(message);
                    }
                }
            }
        }
        Receipt {
            key: self.key,
            sequence: self.sequence,
            target: self.target,
            error,
            retryable,
        }
    }
    pub fn warning(self) -> Option<String> {
        self.run().error
    }
    pub fn flush(self, tx: &mpsc::Sender<AppEvent>) -> Option<String> {
        let receipt = self.run();
        let warning = receipt.error.clone();
        let _ = tx.send(T::event(receipt));
        warning
    }
}
impl NoteLabApp {
    pub(super) fn preference_request(&mut self) -> Option<WriteRequest> {
        let settings = self.graph_canvas.preferences();
        let session = self.graph_preferences.as_mut()?;
        session.observe(settings);
        session.request(true)
    }
    pub(super) fn dispatch_preferences<T: PreferenceData>(
        &self,
        ctx: &egui::Context,
        request: Request<T>,
    ) {
        let gate = self.io_gate.clone();
        let tx = self.tx.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let receipt = {
                let _guard = gate.lock().unwrap_or_else(|e| e.into_inner());
                request.run()
            };
            let _ = tx.send(T::event(receipt));
            ctx.request_repaint();
        });
    }
    pub(super) fn update_graph_preferences(&mut self, ctx: &egui::Context) {
        let settings = self.graph_canvas.preferences();
        let Some(session) = self.graph_preferences.as_mut() else {
            return;
        };
        session.observe(settings);
        if let Some(request) = session.request(false) {
            self.dispatch_preferences(ctx, request);
        }
    }
    pub(super) fn preferences_saved(&mut self, receipt: WriteReceipt) {
        if let Some(session) = self.graph_preferences.as_mut() {
            if let Some(message) = session.accept(receipt) {
                self.notice = Some(message);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn fixture() -> tempfile::TempDir {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(".test-work");
        assert!(base.parent().unwrap().is_dir());
        fs::create_dir_all(&base).unwrap();
        tempfile::tempdir_in(base).unwrap()
    }
    fn receive(app: &mut NoteLabApp, ctx: &egui::Context) {
        let event = app.rx.recv_timeout(Duration::from_secs(10)).unwrap();
        app.tx.send(event).unwrap();
        app.last_edit = Instant::now();
        app.last_refresh = Instant::now();
        app.poll(ctx);
    }
    fn open(app: &mut NoteLabApp, ctx: &egui::Context, path: &std::path::Path) {
        app.open(ctx, path.into(), DraftCheckpoint::default());
        while app.busy.is_some() {
            receive(app, ctx);
        }
        assert_eq!(app.vault.as_ref().unwrap().root(), path);
    }
    fn arrows() -> GraphPreferences {
        GraphPreferences {
            arrows: true,
            controls: true,
            ..GraphPreferences::default()
        }
    }
    #[test]
    fn switching_notebooks_flushes_and_restores_only_their_own_choices() {
        let a = fixture();
        let b = fixture();
        let ctx = egui::Context::default();
        let mut app = NoteLabApp::empty();
        open(&mut app, &ctx, a.path());
        app.graph_canvas = GraphCanvas::from_preferences(&arrows());
        // Switch before the debounce delay has elapsed.
        open(&mut app, &ctx, b.path());
        assert_eq!(app.graph_canvas.preferences(), GraphPreferences::default());
        assert_eq!(
            Vault::open(a.path())
                .unwrap()
                .graph_preferences()
                .unwrap()
                .settings,
            arrows()
        );
        let local = GraphPreferences {
            local: true,
            depth: 3,
            ..GraphPreferences::default()
        };
        app.graph_canvas = GraphCanvas::from_preferences(&local);
        open(&mut app, &ctx, a.path());
        assert_eq!(app.graph_canvas.preferences(), arrows());
        assert_eq!(
            Vault::open(b.path())
                .unwrap()
                .graph_preferences()
                .unwrap()
                .settings,
            local
        );
        // Opening the same notebook loads the result of its own pending write.
        app.graph_canvas = GraphCanvas::from_preferences(&local);
        open(&mut app, &ctx, a.path());
        assert_eq!(app.graph_canvas.preferences(), local);
    }
    #[test]
    fn latest_revert_wins_even_when_an_older_worker_runs_after_the_flush() {
        let dir = fixture();
        let vault = Vault::open(dir.path()).unwrap();
        let mut session = GraphSession::load(&vault);
        session.observe(arrows());
        let older = session.request(true).unwrap();
        session.observe(GraphPreferences::default());
        let revert = session
            .request(true)
            .expect("must flush a revert while an older write is pending");
        assert!(revert.run().error.is_none());
        assert!(older.run().error.is_none());
        assert_eq!(
            vault.graph_preferences().unwrap().settings,
            GraphPreferences::default()
        );
        assert!(!dir.path().join(".note-lab/graph-preferences.json").exists());
    }
    #[test]
    fn normal_exit_flushes_a_change_before_the_debounce_delay() {
        let dir = fixture();
        let ctx = egui::Context::default();
        let mut app = NoteLabApp::empty();
        open(&mut app, &ctx, dir.path());
        app.graph_canvas = GraphCanvas::from_preferences(&arrows());
        eframe::App::on_exit(&mut app);
        assert_eq!(
            Vault::open(dir.path())
                .unwrap()
                .graph_preferences()
                .unwrap()
                .settings,
            arrows()
        );
    }
    #[test]
    fn preference_completion_never_clears_foreground_busy_or_loses_newer_input() {
        let dir = fixture();
        let ctx = egui::Context::default();
        let mut app = NoteLabApp::empty();
        open(&mut app, &ctx, dir.path());
        let gate = app.io_gate.clone();
        let held = gate.lock().unwrap();
        app.graph_canvas = GraphCanvas::from_preferences(&arrows());
        app.update_graph_preferences(&ctx);
        app.graph_preferences.as_mut().unwrap().changed = Instant::now() - Duration::from_secs(1);
        let snapshot = app.snapshot.clone().unwrap();
        let generation = app.worker_generation.load(Ordering::SeqCst);
        app.update_graph_preferences(&ctx);
        assert!(app.busy.is_none());
        assert_eq!(app.worker_generation.load(Ordering::SeqCst), generation);
        let newer = GraphPreferences {
            node_scale: 1.8,
            ..arrows()
        };
        app.graph_canvas = GraphCanvas::from_preferences(&newer);
        app.update_graph_preferences(&ctx);
        app.busy = Some("Saving a note".into());
        drop(held);
        receive(&mut app, &ctx);
        assert_eq!(app.busy.as_deref(), Some("Saving a note"));
        assert!(Arc::ptr_eq(&snapshot, app.snapshot.as_ref().unwrap()));
        assert_eq!(app.graph_canvas.preferences(), newer);
        app.graph_preferences.as_mut().unwrap().changed = Instant::now() - Duration::from_secs(1);
        app.update_graph_preferences(&ctx);
        receive(&mut app, &ctx);
        assert_eq!(
            app.vault
                .as_ref()
                .unwrap()
                .graph_preferences()
                .unwrap()
                .settings,
            newer
        );
        assert_eq!(app.busy.as_deref(), Some("Saving a note"));
        // Late completion from a previous notebook cannot acknowledge this session.
        let stale_dir = fixture();
        let mut stale = GraphSession::load(&Vault::open(stale_dir.path()).unwrap());
        stale.observe(arrows());
        app.preferences_saved(stale.request(true).unwrap().run());
        assert_eq!(app.graph_preferences.as_ref().unwrap().saved, newer);
    }
    #[test]
    fn invalid_preferences_do_not_block_notes_or_get_replaced_by_defaults() {
        let dir = fixture();
        let vault = Vault::open(dir.path()).unwrap();
        fs::write(dir.path().join("A.md"), "Keep writing").unwrap();
        let path = dir.path().join(".note-lab/graph-preferences.json");
        fs::write(&path, "future or damaged data").unwrap();
        let mut app = NoteLabApp::empty();
        let ctx = egui::Context::default();
        open(&mut app, &ctx, dir.path());
        assert_eq!(app.snapshot.as_ref().unwrap().notes.len(), 1);
        assert!(app.notice.as_ref().unwrap().contains("session only"));
        app.graph_canvas = GraphCanvas::from_preferences(&arrows());
        assert!(app.preference_request().is_none());
        eframe::App::on_exit(&mut app);
        assert_eq!(fs::read_to_string(path).unwrap(), "future or damaged data");
        assert_eq!(vault.snapshot().unwrap().notes[0].text, "Keep writing");
    }
    #[test]
    fn contention_can_retry_but_an_external_edit_blocks_later_overwrites() {
        let dir = fixture();
        let vault = Vault::open(dir.path()).unwrap();
        let mut session = GraphSession::load(&vault);
        session.observe(arrows());
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(dir.path().join(".note-lab/lock"))
            .unwrap();
        fs2::FileExt::lock_exclusive(&lock).unwrap();
        let receipt = session.request(true).unwrap().run();
        assert!(receipt.retryable && receipt.error.is_some());
        drop(lock);
        assert!(session.request(true).unwrap().run().error.is_none());
        let before = vault.graph_preferences().unwrap();
        let external = GraphPreferences {
            always_labels: true,
            ..arrows()
        };
        vault
            .save_graph_preferences(before.revision.as_deref(), &external)
            .unwrap();
        session.observe(GraphPreferences {
            local: true,
            ..arrows()
        });
        let receipt = session.request(true).unwrap().run();
        assert!(receipt.error.is_some() && !receipt.retryable);
        session.observe(GraphPreferences {
            depth: 2,
            ..arrows()
        });
        assert!(session.request(true).unwrap().run().error.is_some());
        assert_eq!(vault.graph_preferences().unwrap().settings, external);
    }
}
