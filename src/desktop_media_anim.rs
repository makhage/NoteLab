//! Animated pictures (media slice): how long each frame shows, which frame
//! is due at a moment, whether an animation fits the memory bounds, and its
//! play/pause state. Pure and tested; the frames themselves are decoded by
//! ImageIO (`desktop_media_sys.rs`) on the picture thread.

/// Frames kept for one animation, at most.
pub const MAX_FRAMES: usize = 200;
/// Decoded RGBA kept for one animation's frames, at most.
pub const MAX_BYTES: usize = 128 * 1024 * 1024;
/// Animation frames are shrunk at most this much (per side) to fit
/// `MAX_BYTES`; beyond it only the first frame shows.
const MIN_SHRINK: f64 = 0.5;

/// A frame's delay in seconds. Missing, zero and very short delays read as
/// 100 ms (as web browsers show them); very long ones are capped at a minute.
pub fn delay(seconds: Option<f64>) -> f64 {
    match seconds {
        Some(d) if d.is_finite() && d >= 0.011 => d.min(60.0),
        _ => 0.1,
    }
}

/// An animation's timing, read with its first frame; the other frames are
/// decoded only once it plays.
#[derive(Clone, Debug, PartialEq)]
pub struct Frames {
    /// Each frame's delay in seconds (empty when it does not play).
    pub delays: Vec<f64>,
    /// Times it plays; 0 for ever.
    pub loops: u32,
    /// The size every frame is decoded at.
    pub size: [u32; 2],
    /// Why only the first frame shows.
    pub note: Option<String>,
}

/// What an animated file becomes.
#[derive(Clone, Debug, PartialEq)]
pub enum Plan {
    /// Every frame decoded at `size`.
    Animate { size: [u32; 2] },
    /// Only the first frame, with the reason shown under it.
    Still(String),
}

/// Frames of `size` (already brought within the longest-side limit), `count`
/// of them: animate them within the bounds, shrinking them a little when
/// that is enough, or show the first frame only.
pub fn plan(size: [u32; 2], count: usize) -> Plan {
    if count > MAX_FRAMES {
        return Plan::Still(format!(
            "Animation paused on its first frame: it has {count} frames (Note Lab plays up to {MAX_FRAMES})"
        ));
    }
    let bytes = |s: [u32; 2]| s[0] as usize * s[1] as usize * 4 * count;
    if bytes(size) <= MAX_BYTES {
        return Plan::Animate { size };
    }
    let scale = (MAX_BYTES as f64 / bytes(size) as f64).sqrt();
    let smaller = [
        ((f64::from(size[0]) * scale).floor() as u32).max(1),
        ((f64::from(size[1]) * scale).floor() as u32).max(1),
    ];
    if scale >= MIN_SHRINK && bytes(smaller) <= MAX_BYTES {
        Plan::Animate { size: smaller }
    } else {
        Plan::Still(format!(
            "Animation paused on its first frame: its {count} frames need {} MB (Note Lab keeps up to {} MB)",
            bytes(size) / (1024 * 1024),
            MAX_BYTES / (1024 * 1024)
        ))
    }
}

/// When each frame is due: frame `i` shows from `starts[i]` for `delays[i]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Timeline {
    starts: Vec<f64>,
    total: f64,
    /// Times the animation plays; 0 for ever.
    loops: u32,
}
impl Timeline {
    pub fn new(delays: &[f64], loops: u32) -> Self {
        let mut starts = Vec::with_capacity(delays.len());
        let mut total = 0.0;
        for d in delays {
            starts.push(total);
            total += d.max(0.0);
        }
        Self {
            starts,
            total,
            loops,
        }
    }
    pub fn frames(&self) -> usize {
        self.starts.len()
    }
    #[cfg(test)]
    pub fn duration(&self) -> f64 {
        self.total
    }
    /// The frame showing `elapsed` seconds in, and how long until the next
    /// one (`None` once a finite animation has finished, or for one frame).
    pub fn at(&self, elapsed: f64) -> (usize, Option<f64>) {
        let n = self.starts.len();
        if n < 2 || self.total <= 0.0 || !elapsed.is_finite() {
            return (0, None);
        }
        let elapsed = elapsed.max(0.0);
        if self.loops > 0 && elapsed >= self.total * f64::from(self.loops) {
            return (n - 1, None);
        }
        let t = elapsed % self.total;
        // The last frame that has started (binary search: linear frames
        // would not matter, but this keeps per-frame work tiny).
        let i = self.starts.partition_point(|s| *s <= t).saturating_sub(1);
        let end = self.starts.get(i + 1).copied().unwrap_or(self.total);
        (i, Some((end - t).max(0.001)))
    }
}

/// One animation's play state on egui's clock (seconds).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Playback {
    started: f64,
    paused_at: Option<f64>,
    /// The reader's own choice (a click), which wins over the setting.
    chosen: Option<bool>,
}
impl Playback {
    pub fn new(now: f64) -> Self {
        Self {
            started: now,
            paused_at: None,
            chosen: None,
        }
    }
    /// Playing, given whether animations play by themselves.
    pub fn playing(&self, auto: bool) -> bool {
        self.chosen.unwrap_or(auto)
    }
    /// Seconds into the animation. Paused without a click (the setting is
    /// off, or motion is reduced), it rests on the first frame.
    pub fn elapsed(&self, now: f64, auto: bool) -> f64 {
        if self.playing(auto) {
            (now - self.started).max(0.0)
        } else {
            self.paused_at.map_or(0.0, |p| (p - self.started).max(0.0))
        }
    }
    /// A click: pause where it is, or play on from there.
    pub fn toggle(&mut self, now: f64, auto: bool) {
        if self.playing(auto) {
            let at = self.elapsed(now, auto);
            self.paused_at = Some(self.started + at);
            self.chosen = Some(false);
        } else {
            let at = self.elapsed(now, auto);
            self.started = now - at;
            self.paused_at = None;
            self.chosen = Some(true);
        }
    }
}

/// Whether animations play by themselves: the setting, unless motion is
/// reduced (by the setting, or by macOS when the setting follows it).
pub fn auto_play(play_animations: bool, reduce_motion: &str, system_reduces: bool) -> bool {
    let reduced = match reduce_motion {
        "on" => true,
        "off" => false,
        _ => system_reduces,
    };
    play_animations && !reduced
}
