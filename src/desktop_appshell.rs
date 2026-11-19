//! Appshell slice: the translucent window (macOS frosted glass), and the
//! app icon on the main window.
//!
//! With Settings ▸ Appearance ▸ "Translucent window" on (kept for the app in
//! `state.json`, like "Keep the window on top", since it belongs to the
//! window rather than to a notebook), the window opens transparent and an
//! `NSVisualEffectView` sits behind its content: the sidebar material,
//! blending with what is behind the window and following the window's
//! active state, in the appearance Note Lab draws. The desk areas (toolbar,
//! sidebars, status bar and the opening screen) are then filled with a
//! see-through tint of the desk colour, so the frosted desktop shows through
//! them; the paper (notes, the graph, canvases, dialogs) stays opaque.
//!
//! The tint's opacity follows "Glass strength", but never drops below what
//! keeps every desk text colour at 4.5:1 over the material's worst cases
//! (`opacity`), for each accent and theme file.
//!
//! eframe chooses the window surface's alpha mode when the window opens,
//! so a window that opened opaque turns see-through at the next launch (the
//! setting says so). A window that opened transparent turns the glass on
//! and off live, telling winit (`ViewportCommand::Transparent`) and hiding
//! the effect view. With macOS's Reduce transparency on, everything is drawn
//! opaque and the setting says why; a change is noticed within two seconds,
//! on frames the app paints anyway. Nothing here asks for extra repaints.
use super::*;
use crate::session::AppState;
use std::sync::atomic::AtomicBool;

/// Whether this build can show frosted glass.
pub(super) const SUPPORTED: bool = cfg!(target_os = "macos");
/// "Glass strength" when nothing was chosen.
pub const DEFAULT_STRENGTH: f32 = crate::session::DEFAULT_GLASS;
/// The desk's opacity at the weakest glass, and the least it may ever be.
const MOST_ALPHA: f32 = 0.9;
const LEAST_ALPHA: f32 = 0.3;
/// How often Reduce transparency is read again, in seconds.
const RECHECK: f64 = 2.0;

/// The main window opened transparent (set before it opens).
static LAUNCHED_GLASS: AtomicBool = AtomicBool::new(false);

/// The main window's options: Note Lab's icon (window and Dock), and a
/// transparent window when the translucent window is on, as the app's
/// state says before the window opens.
pub fn main_window(builder: egui::ViewportBuilder) -> egui::ViewportBuilder {
    let mut builder = builder;
    if let Some(icon) = super::app_icon::window_icon() {
        builder = builder.with_icon(Arc::new(icon));
    }
    let on = SUPPORTED
        && crate::session::app_dir()
            .and_then(|dir| AppState::read(&dir).ok())
            .is_some_and(|s| s.translucent_window);
    LAUNCHED_GLASS.store(on, Ordering::Relaxed);
    if on {
        builder = builder.with_transparent(true);
    }
    builder
}

/// Whether the main window opened transparent (`main_window` decided).
pub(super) fn launched_glass() -> bool {
    LAUNCHED_GLASS.load(Ordering::Relaxed)
}

/// What the window shows for the setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Glass {
    /// The setting is off.
    Off,
    /// Frosted glass shows behind the desk areas.
    On,
    /// The setting is on, but the window is drawn opaque, and why.
    Opaque(Why),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Why {
    /// Not macOS.
    Unsupported,
    /// macOS's Reduce transparency is on.
    ReduceTransparency,
    /// The window opened opaque; it opens see-through next time.
    NextLaunch,
}

/// The glass for the setting, the platform, how the window opened and
/// Reduce transparency.
pub(super) fn decide(setting: bool, supported: bool, opened_glass: bool, reduce: bool) -> Glass {
    match (setting, supported, reduce, opened_glass) {
        (false, ..) => Glass::Off,
        (true, false, ..) => Glass::Opaque(Why::Unsupported),
        (true, true, true, _) => Glass::Opaque(Why::ReduceTransparency),
        (true, true, false, false) => Glass::Opaque(Why::NextLaunch),
        (true, true, false, true) => Glass::On,
    }
}

/// A stored strength made usable: finite, 0 (subtle) to 1 (strongest).
pub fn clean_strength(strength: f32) -> f32 {
    if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        DEFAULT_STRENGTH
    }
}

// ---------------------------------------------------------------- contrast

/// The frosted material behind the glass, as modelled for contrast: AppKit's
/// sidebar material tints the blurred desktop toward its own light or dark
/// base by at least this much, whatever the desktop shows.
const MATERIAL_TINT: f32 = 0.8;
const MATERIAL_BASE: [[u8; 3]; 2] = [[246, 246, 248], [30, 31, 34]];
/// The desktop's extremes: black, white and the six pure hues.
const BACKDROPS: [[u8; 3]; 8] = [
    [0, 0, 0],
    [255, 255, 255],
    [255, 0, 0],
    [0, 255, 0],
    [0, 0, 255],
    [255, 255, 0],
    [0, 255, 255],
    [255, 0, 255],
];
/// The least contrast between desk text and the glass behind it.
pub(super) const MIN_CONTRAST: f32 = 4.5;

fn mix(a: [u8; 3], b: [u8; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|k| f32::from(a[k]) + (f32::from(b[k]) - f32::from(a[k])) * t)
}
fn linear(v: f32) -> f32 {
    let v = (v / 255.0).clamp(0.0, 1.0);
    if v <= 0.04045 {
        v / 12.92
    } else {
        ((v + 0.055) / 1.055).powf(2.4)
    }
}
/// WCAG relative luminance of an sRGB colour (0–255 channels).
pub(super) fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * linear(c[0]) + 0.7152 * linear(c[1]) + 0.0722 * linear(c[2])
}
pub(super) fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}
/// The material's worst cases for one appearance.
pub(super) fn materials(dark: bool) -> impl Iterator<Item = [f32; 3]> {
    let base = MATERIAL_BASE[usize::from(dark)];
    BACKDROPS
        .into_iter()
        .map(move |b| mix(b, base, MATERIAL_TINT))
}
/// The glass's own colour for a desk colour: a step lighter (light) or
/// darker (dark) than the opaque desk, which leaves the text more room.
pub(super) fn tint(desk: [u8; 3], dark: bool) -> [u8; 3] {
    let (to, t) = if dark {
        ([0; 3], 0.3)
    } else {
        ([255; 3], 0.35)
    };
    mix(desk, to, t).map(|v| v.round() as u8)
}
/// `tint` at `alpha` over the material `m`.
pub(super) fn seen(tint: [u8; 3], alpha: f32, m: [f32; 3]) -> [f32; 3] {
    [0, 1, 2].map(|k| f32::from(tint[k]) * alpha + m[k] * (1.0 - alpha))
}

/// Text drawn straight on the toolbar, sidebars and rail.
pub(super) fn desk_texts() -> [Color32; 4] {
    [theme::ink(), theme::muted(), theme::blue(), theme::red()]
}
/// Text drawn straight on the status bar (the save state too).
pub(super) fn status_texts() -> [Color32; 5] {
    [
        theme::ink(),
        theme::muted(),
        theme::saved(),
        theme::unsaved(),
        theme::red(),
    ]
}
fn rgb(c: &[Color32]) -> Vec<[u8; 3]> {
    c.iter().map(|c| [c.r(), c.g(), c.b()]).collect()
}

/// The least opacity, to a hundredth (and all above it), at which every
/// text keeps `MIN_CONTRAST` over each desk colour's glass on every
/// modelled material; 1.0 when not even opaque glass does.
pub(super) fn floor_alpha(desks: &[[u8; 3]], texts: &[[u8; 3]], dark: bool) -> f32 {
    let lums: Vec<f32> = texts.iter().map(|t| luminance(t.map(f32::from))).collect();
    let passes = |alpha: f32| {
        desks.iter().all(|d| {
            let t = tint(*d, dark);
            materials(dark).all(|m| {
                let ground = luminance(seen(t, alpha, m));
                lums.iter().all(|l| contrast(*l, ground) >= MIN_CONTRAST)
            })
        })
    };
    let mut floor = 1.0;
    for step in (0..100).rev() {
        let alpha = step as f32 / 100.0;
        if alpha < LEAST_ALPHA || !passes(alpha) {
            break;
        }
        floor = alpha;
    }
    if passes(1.0) {
        floor
    } else {
        1.0
    }
}

/// The glass's opacities: the desk areas', and the status bar's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Opacity {
    pub desk: f32,
    pub status: f32,
}
/// The opacities for `strength`: the desk's from `MOST_ALPHA` (subtle) down
/// to its floor (strongest); the status bar's the same, never below the
/// floor its save-state colours need.
pub(super) fn opacity(
    strength: f32,
    desks: &[[u8; 3]; 2],
    desk_texts: &[[u8; 3]],
    status_texts: &[[u8; 3]],
    dark: bool,
) -> Opacity {
    let floor = floor_alpha(desks, desk_texts, dark);
    let top = MOST_ALPHA.max(floor);
    let desk = top - clean_strength(strength) * (top - floor);
    Opacity {
        desk,
        status: desk.max(floor_alpha(&desks[..1], status_texts, dark)),
    }
}
/// The opacities for the colours this frame paints.
pub(super) fn opacity_now(strength: f32) -> Opacity {
    let desks = [theme::nav(), theme::rail()].map(|c| [c.r(), c.g(), c.b()]);
    opacity(
        strength,
        &desks,
        &rgb(&desk_texts()),
        &rgb(&status_texts()),
        theme::dark(),
    )
}

// ---------------------------------------------------------------- state

/// The glass's state for this window.
#[derive(Default)]
pub(super) struct State {
    /// The window opened transparent (its surface has alpha).
    pub opened_glass: bool,
    /// macOS's Reduce transparency as last read, and when (input time).
    reduce: bool,
    checked: Option<f64>,
    /// This frame's glass, and its opacities when it shows.
    pub glass: Option<Glass>,
    pub alpha: Option<Opacity>,
    /// The inputs the opacities were last worked out from, and them.
    #[allow(clippy::type_complexity)]
    alpha_key: Option<((u32, bool, Vec<[u8; 3]>), Opacity)>,
    /// What the window was last told (transparent or not).
    told: Option<bool>,
    /// A changed strength waits for the pointer to let go before it is written.
    save_later: bool,
    /// The native effect view, and what it was last set to (shown, dark).
    #[cfg(target_os = "macos")]
    effect: Option<native::Effect>,
    #[cfg(target_os = "macos")]
    applied: Option<(bool, bool)>,
}

#[cfg(test)]
thread_local! {
    /// Tests: what Reduce transparency reads, and how often the opacity
    /// was worked out.
    pub(super) static TEST_REDUCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(super) static ALPHA_RUNS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}
fn reduce_transparency() -> bool {
    #[cfg(test)]
    return TEST_REDUCE.with(std::cell::Cell::get);
    #[cfg(all(target_os = "macos", not(test)))]
    return native::reduce_transparency();
    #[cfg(all(not(target_os = "macos"), not(test)))]
    return false;
}

/// The eframe clear colour: nothing for a transparent window, else
/// eframe's own default.
pub(super) fn clear_color(opened_glass: bool) -> [f32; 4] {
    if opened_glass {
        [0.0; 4]
    } else {
        Color32::from_rgba_unmultiplied(12, 12, 12, 180).to_normalized_gamma_f32()
    }
}

/// What the Appearance page shows and changes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Rows {
    pub on: bool,
    pub strength: f32,
    /// How the window opened and what Reduce transparency read.
    pub opened_glass: bool,
    pub reduce: bool,
}
impl Rows {
    /// The glass these rows give.
    pub(super) fn glass(&self) -> Glass {
        decide(self.on, SUPPORTED, self.opened_glass, self.reduce)
    }
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.add_space(4.0);
    ui.label(RichText::new(title).size(14.5).color(ink()));
    ui.add_space(2.0);
}

/// Settings ▸ Appearance ▸ Window: "Translucent window", what it does or
/// why it stays opaque, and "Glass strength" while the glass shows.
pub(super) fn settings_rows(ui: &mut egui::Ui, rows: &mut Rows) {
    ui.add_space(12.0);
    section(ui, "Window");
    ui.add_enabled_ui(SUPPORTED, |ui| {
        ui.checkbox(&mut rows.on, "Translucent window");
    });
    let glass = rows.glass();
    chrome::note(
        ui,
        match glass {
            Glass::Opaque(Why::Unsupported) => {
                "Frosted glass needs macOS; here the window stays opaque."
            }
            Glass::Opaque(Why::ReduceTransparency) => {
                "Reduce transparency is on in System Settings ▸ Accessibility ▸ Display, so the window stays opaque."
            }
            Glass::Opaque(Why::NextLaunch) => {
                "Takes effect when you reopen the window (quit Note Lab and open it again)."
            }
            Glass::Off | Glass::On if SUPPORTED => {
                "The desktop shows through frosted glass behind the sidebars, toolbar and status bar. Notes stay on opaque paper."
            }
            _ => "Frosted glass needs macOS; here the window stays opaque.",
        },
    );
    if glass == Glass::On {
        ui.add_space(8.0);
        ui.label(RichText::new("Glass strength").size(13.5).color(ink()));
        ui.horizontal(|ui| {
            chrome::note(ui, "Subtle");
            ui.spacing_mut().slider_width = 220.0;
            let slider = ui.add(egui::Slider::new(&mut rows.strength, 0.0..=1.0).show_value(false));
            slider.widget_info(|| {
                egui::WidgetInfo::slider(true, f64::from(rows.strength), "Glass strength")
            });
            chrome::note(ui, "Strong");
        });
        chrome::note(
            ui,
            "For the side areas only. At every strength, text keeps at least 4.5:1 contrast.",
        );
    }
}

impl NoteLabApp {
    /// At the start of each frame: the glass for this frame, set into the
    /// theme (the desk colours) and told to the window when it changes.
    pub(super) fn update_glass(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let app = &self.workbench.app;
        let (setting, strength) = (app.translucent_window, app.glass_strength);
        let s = &mut self.appshell;
        if s.checked.is_none_or(|t| now - t >= RECHECK || now < t) {
            s.reduce = reduce_transparency();
            s.checked = Some(now);
        }
        let glass = decide(setting, SUPPORTED, s.opened_glass, s.reduce);
        s.glass = Some(glass);
        s.alpha = None;
        if glass == Glass::On {
            let mut colours = vec![theme::nav(), theme::rail()];
            colours.extend(desk_texts());
            colours.extend(status_texts());
            let key = (
                clean_strength(strength).to_bits(),
                theme::dark(),
                rgb(&colours),
            );
            if s.alpha_key.as_ref().is_none_or(|(k, _)| *k != key) {
                #[cfg(test)]
                ALPHA_RUNS.with(|r| r.set(r.get() + 1));
                s.alpha_key = Some((key, opacity_now(strength)));
            }
            s.alpha = s.alpha_key.as_ref().map(|(_, a)| *a);
        }
        theme::set_glass(s.alpha.map(|a| (a.desk, a.status)));
        // Only a window that opened transparent changes at once.
        let want = s.alpha.is_some();
        if s.opened_glass && s.told != Some(want) {
            ctx.send_viewport_cmd_to(
                egui::ViewportId::ROOT,
                egui::ViewportCommand::Transparent(want),
            );
            s.told = Some(want);
        }
        if s.save_later && !ctx.input(|i| i.pointer.any_down()) {
            s.save_later = false;
            let strength = self.workbench.app.glass_strength;
            self.update_app_state(move |s| s.glass_strength = strength);
        }
    }

    /// The Appearance page's rows, as the app's state has them.
    pub(super) fn glass_rows(&self) -> Rows {
        let app = &self.workbench.app;
        Rows {
            on: app.translucent_window,
            strength: clean_strength(app.glass_strength),
            opened_glass: self.appshell.opened_glass,
            reduce: self.appshell.reduce,
        }
    }

    /// Apply what the Appearance page changed: the switch is written at
    /// once, a strength once the slider is let go.
    pub(super) fn set_glass(&mut self, ctx: &egui::Context, rows: Rows) {
        let before = self.glass_rows();
        if rows.on != before.on {
            let on = rows.on;
            self.update_app_state(move |s| s.translucent_window = on);
        }
        let strength = clean_strength(rows.strength);
        if strength != before.strength {
            self.workbench.app.glass_strength = strength;
            self.appshell.save_later = true;
        }
        if rows != before {
            // The desk colours follow on the next frame.
            ctx.request_repaint();
        }
    }

    /// After the frame (the app, not tests): show or hide the effect view
    /// behind the main window, in the appearance drawn.
    #[cfg(target_os = "macos")]
    pub(super) fn native_glass(&mut self, frame: &eframe::Frame) {
        use eframe::wgpu::rwh::{HasWindowHandle, RawWindowHandle};
        let s = &mut self.appshell;
        if !s.opened_glass {
            return;
        }
        let want = (s.alpha.is_some(), theme::dark());
        if s.applied == Some(want) || (s.applied.is_none() && !want.0) {
            return;
        }
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::AppKit(h) = handle.as_raw() else {
            return;
        };
        if native::show(&mut s.effect, h.ns_view, want.0, want.1) {
            s.applied = Some(want);
        }
    }
}

// ---------------------------------------------------------------- AppKit

/// The AppKit side: Reduce transparency and the effect view, through
/// `msg_send!` (NSVisualEffectView and NSAppearance are in objc2-app-kit
/// features this build does not compile). Every call runs on the main
/// thread, inside an autorelease pool, and checks what it gets back.
#[cfg(target_os = "macos")]
mod native {
    use objc2::rc::{autoreleasepool, Allocated, Retained};
    use objc2::runtime::{AnyClass, AnyObject, Bool};
    use objc2::{msg_send, MainThreadMarker};
    use objc2_foundation::{NSRect, NSString};
    use std::{ffi::c_void, ptr::NonNull};

    /// `NSVisualEffectMaterialSidebar`.
    const MATERIAL_SIDEBAR: isize = 7;
    /// `NSVisualEffectBlendingModeBehindWindow`.
    const BEHIND_WINDOW: isize = 0;
    /// `NSVisualEffectStateFollowsWindowActiveState`.
    const FOLLOWS_WINDOW: isize = 0;
    /// `NSViewWidthSizable | NSViewHeightSizable`.
    const RESIZES: usize = 2 | 16;
    /// `NSWindowBelow`.
    const BELOW: isize = -1;

    /// `NSWorkspace.accessibilityDisplayShouldReduceTransparency`.
    #[cfg_attr(test, allow(dead_code))]
    pub(super) fn reduce_transparency() -> bool {
        if MainThreadMarker::new().is_none() {
            return false;
        }
        autoreleasepool(|_| {
            let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
            // SAFETY: a BOOL property of NSWorkspace (macOS 10.10+).
            unsafe { msg_send![&*workspace, accessibilityDisplayShouldReduceTransparency] }
        })
    }

    /// The effect view behind the window's content (also kept by its
    /// superview while the window lives).
    pub(super) struct Effect(Retained<AnyObject>);

    /// Show (made the first time) or hide the effect view behind the window
    /// that holds `ns_view`, with the light or dark material. Returns
    /// whether that was done.
    pub(super) fn show(
        effect: &mut Option<Effect>,
        ns_view: NonNull<c_void>,
        on: bool,
        dark: bool,
    ) -> bool {
        if MainThreadMarker::new().is_none() {
            return false;
        }
        autoreleasepool(|_| {
            if effect.is_none() {
                if !on {
                    return true;
                }
                // SAFETY: `ns_view` is the live NSView eframe draws into,
                // handed out by its window handle for this frame.
                match unsafe { make(ns_view) } {
                    Some(made) => *effect = Some(made),
                    None => return false,
                }
            }
            let Some(Effect(view)) = effect.as_ref() else {
                return false;
            };
            // SAFETY: NSView's hidden and appearance properties.
            unsafe {
                let _: () = msg_send![&**view, setHidden: Bool::new(!on)];
                if on {
                    set_appearance(view, dark);
                }
            }
            true
        })
    }

    /// Make the effect view and put it behind the window's content view,
    /// inside the window's frame view, covering the whole window (the
    /// title bar too). The content view is winit's own; it stays the
    /// window's content view.
    unsafe fn make(ns_view: NonNull<c_void>) -> Option<Effect> {
        let view: *mut AnyObject = ns_view.as_ptr().cast();
        let window: Option<Retained<AnyObject>> = msg_send![view, window];
        let window = window?;
        let content: Option<Retained<AnyObject>> = msg_send![&*window, contentView];
        let content = content?;
        let frame: Option<Retained<AnyObject>> = msg_send![&*content, superview];
        let frame = frame?;
        let class = AnyClass::get(c"NSVisualEffectView")?;
        let bounds: NSRect = msg_send![&*frame, bounds];
        let made: Allocated<AnyObject> = msg_send![class, alloc];
        let effect: Option<Retained<AnyObject>> = msg_send![made, initWithFrame: bounds];
        let effect = effect?;
        let _: () = msg_send![&*effect, setMaterial: MATERIAL_SIDEBAR];
        let _: () = msg_send![&*effect, setBlendingMode: BEHIND_WINDOW];
        let _: () = msg_send![&*effect, setState: FOLLOWS_WINDOW];
        let _: () = msg_send![&*effect, setAutoresizingMask: RESIZES];
        let _: () =
            msg_send![&*frame, addSubview: &*effect, positioned: BELOW, relativeTo: &*content];
        Some(Effect(effect))
    }

    /// Draw the material in Note Lab's appearance, not only the system's.
    unsafe fn set_appearance(view: &AnyObject, dark: bool) {
        let Some(class) = AnyClass::get(c"NSAppearance") else {
            return;
        };
        let name = NSString::from_str(if dark {
            "NSAppearanceNameDarkAqua"
        } else {
            "NSAppearanceNameAqua"
        });
        let appearance: Option<Retained<AnyObject>> = msg_send![class, appearanceNamed: &*name];
        if let Some(appearance) = appearance {
            let _: () = msg_send![view, setAppearance: &*appearance];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glass_follows_the_setting_the_platform_the_window_and_reduce_transparency() {
        use Glass::*;
        assert_eq!(decide(false, true, true, false), Off);
        assert_eq!(decide(false, true, true, true), Off);
        assert_eq!(decide(true, true, true, false), On);
        assert_eq!(
            decide(true, true, true, true),
            Opaque(Why::ReduceTransparency)
        );
        // Reduce transparency wins over "reopen": it would stay opaque anyway.
        assert_eq!(
            decide(true, true, false, true),
            Opaque(Why::ReduceTransparency)
        );
        assert_eq!(decide(true, true, false, false), Opaque(Why::NextLaunch));
        assert_eq!(decide(true, false, false, false), Opaque(Why::Unsupported));
        assert_eq!(decide(true, false, true, true), Opaque(Why::Unsupported));
    }

    #[test]
    fn the_settings_default_off_round_trip_and_old_files_still_load() {
        let fresh = AppState::default();
        assert!(!fresh.translucent_window);
        assert_eq!(fresh.glass_strength, DEFAULT_STRENGTH);
        // Defaults are not written, so an old build's file stays as it was.
        let text = serde_json::to_string(&fresh).unwrap();
        assert!(
            !text.contains("translucent") && !text.contains("glass"),
            "{text}"
        );
        // A file from before this slice loads with the defaults.
        let old: AppState =
            serde_json::from_str(r#"{"version":1,"compatible":1,"last":"","recent":[]}"#).unwrap();
        assert!(!old.translucent_window && old.glass_strength == DEFAULT_STRENGTH);
        // On and a strength round trip; a newer build's field survives.
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(crate::session::STATE_FILE),
            r#"{"version":1,"compatible":1,"translucent_window":true,"glass_strength":0.8,"glass_hue":"teal"}"#,
        )
        .unwrap();
        let read = AppState::read(dir.path()).unwrap();
        assert!(read.translucent_window);
        assert!((read.glass_strength - 0.8).abs() < 1e-6);
        read.write(dir.path()).unwrap();
        let back: serde_json::Value = serde_json::from_str(
            &std::fs::read_to_string(dir.path().join(crate::session::STATE_FILE)).unwrap(),
        )
        .unwrap();
        assert_eq!(back["translucent_window"], true);
        assert_eq!(back["glass_hue"], "teal");
        // A strength out of range (a hand edit, a newer build) is made usable
        // and never costs the list of notebooks.
        for (written, kept) in [("7.5", 1.0), ("-2", 0.0)] {
            std::fs::write(
                dir.path().join(crate::session::STATE_FILE),
                format!(r#"{{"version":1,"compatible":1,"last":"/x","glass_strength":{written}}}"#),
            )
            .unwrap();
            let read = AppState::read(dir.path()).unwrap();
            assert_eq!((read.glass_strength, read.last.as_str()), (kept, "/x"));
        }
        assert_eq!(clean_strength(f32::NAN), DEFAULT_STRENGTH);
    }

    /// The built-in desk text, for every accent, keeps 4.5:1 over the glass
    /// at every strength, in light and dark, on every modelled material.
    #[test]
    fn the_translucent_palette_keeps_text_readable() {
        for dark in [false, true] {
            theme::set_dark(dark);
            for accent in 0..theme::ACCENTS.len() {
                theme::set_accent(accent);
                let mut last = None;
                for strength in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let o = opacity_now(strength);
                    assert!(
                        o.desk < 1.0 && o.status < 1.0,
                        "the glass shows (dark {dark})"
                    );
                    assert!(o.status >= o.desk);
                    if let Some(before) = last {
                        assert!(o.desk < before, "stronger glass is more see-through");
                    }
                    last = Some(o.desk);
                    // The fills the panels really use, composited by hand.
                    theme::set_glass(Some((o.desk, o.status)));
                    let areas = [
                        (theme::desk(), desk_texts().to_vec()),
                        (theme::rail_fill(), desk_texts().to_vec()),
                        (theme::status_fill(), status_texts().to_vec()),
                    ];
                    for (fill, texts) in areas {
                        assert!(fill.a() < 255);
                        let a = f32::from(fill.a()) / 255.0;
                        for m in materials(dark) {
                            let ground = [0, 1, 2].map(|k| f32::from(fill[k]) + m[k] * (1.0 - a));
                            for t in &texts {
                                let c = contrast(
                                    luminance([t.r(), t.g(), t.b()].map(f32::from)),
                                    luminance(ground),
                                );
                                assert!(
                                    c >= MIN_CONTRAST,
                                    "{t:?} on {ground:?}: {c:.2} (dark {dark}, accent {accent}, strength {strength})"
                                );
                            }
                        }
                    }
                    theme::set_glass(None);
                }
            }
        }
        theme::set_dark(false);
        theme::set_accent(0);
        // Text too faint for any glass leaves the desk opaque.
        assert_eq!(
            floor_alpha(&[[237, 241, 246]], &[[200, 200, 200]], false),
            1.0
        );
    }

    #[test]
    fn a_transparent_window_clears_to_nothing() {
        assert_eq!(clear_color(true), [0.0; 4]);
        assert!(clear_color(false)[3] > 0.0);
    }
}
