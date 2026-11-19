//! Sound and video through AVFoundation (media slice), reached with
//! `msg_send!` on classes looked up by name, plus CoreVideo's pixel-buffer
//! calls declared here. No new crates.
//!
//! Safety rules:
//!
//! - Objective-C objects are held as `Retained`, which objc2 retains and
//!   releases by Cocoa's naming rules; every message runs inside an
//!   autorelease pool, so temporary objects are freed promptly on worker
//!   threads too.
//! - Each class is looked up with `AnyClass::get`; a missing class is an
//!   error, never a crash.
//! - Every argument and return type has its exact Objective-C encoding
//!   (`CMTime`, `CGSize`, pixel buffers, CGImages), which objc2 checks in
//!   debug builds.
//! - A pixel buffer from a *copy* method is released exactly once, after its
//!   base address is unlocked; a CGImage from a *copy* method is owned by a
//!   [`sys::Cf`] guard.
//! - These objects are not `Send`: a player lives and dies on its own
//!   worker thread.
#![allow(non_upper_case_globals, dead_code)]
use super::sys::{self, CFTypeRef, Cf};
use objc2::rc::{autoreleasepool, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2::{msg_send, Encode, Encoding, RefEncode};
use objc2_foundation::{NSString, NSURL};
use std::ffi::c_void;
use std::path::Path;

/// AVFoundation's time: `value / timescale` seconds.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CMTime {
    pub value: i64,
    pub timescale: i32,
    pub flags: u32,
    pub epoch: i64,
}
// SAFETY: matches CoreMedia's `CMTime` layout and its encoding `{?=qiIq}`.
unsafe impl Encode for CMTime {
    const ENCODING: Encoding = Encoding::Struct(
        "?",
        &[
            Encoding::LongLong,
            Encoding::Int,
            Encoding::UInt,
            Encoding::LongLong,
        ],
    );
}
// SAFETY: a pointer to the struct above.
unsafe impl RefEncode for CMTime {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Self::ENCODING);
}
const VALID: u32 = 1;
impl CMTime {
    pub fn seconds(s: f64) -> Self {
        let s = if s.is_finite() { s.max(0.0) } else { 0.0 };
        Self {
            value: (s * 600.0).round() as i64,
            timescale: 600,
            flags: VALID,
            epoch: 0,
        }
    }
    pub fn frame(index: i64, per_second: i32) -> Self {
        Self {
            value: index,
            timescale: per_second.max(1),
            flags: VALID,
            epoch: 0,
        }
    }
    /// Seconds, when the time is valid and numeric.
    pub fn as_seconds(self) -> Option<f64> {
        (self.flags & VALID != 0 && self.flags & 0x1C == 0 && self.timescale > 0)
            .then(|| self.value as f64 / f64::from(self.timescale))
            .filter(|s| s.is_finite() && *s >= 0.0)
    }
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Size {
    width: f64,
    height: f64,
}
// SAFETY: CoreGraphics' `CGSize` layout and encoding.
unsafe impl Encode for Size {
    const ENCODING: Encoding = Encoding::Struct("CGSize", &[Encoding::Double, Encoding::Double]);
}
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
struct Transform([f64; 6]);
// SAFETY: CoreGraphics' `CGAffineTransform` layout and encoding.
unsafe impl Encode for Transform {
    const ENCODING: Encoding = Encoding::Struct(
        "CGAffineTransform",
        &[
            Encoding::Double,
            Encoding::Double,
            Encoding::Double,
            Encoding::Double,
            Encoding::Double,
            Encoding::Double,
        ],
    );
}
/// An opaque `CVPixelBuffer` (`struct __CVBuffer`).
#[repr(C)]
pub struct CVBuffer {
    _private: [u8; 0],
}
// SAFETY: only ever used behind a pointer, encoded as CoreVideo's.
unsafe impl RefEncode for CVBuffer {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__CVBuffer", &[]));
}
/// An opaque `CGImage` (`struct CGImage`).
#[repr(C)]
pub struct CGImage {
    _private: [u8; 0],
}
// SAFETY: only ever used behind a pointer, encoded as CoreGraphics'.
unsafe impl RefEncode for CGImage {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("CGImage", &[]));
}

#[link(name = "AVFoundation", kind = "framework")]
extern "C" {
    static AVMediaTypeVideo: *const AnyObject;
    static AVMediaTypeAudio: *const AnyObject;
    static AVFileTypeMPEG4: *const AnyObject;
    static AVVideoCodecKey: *const AnyObject;
    static AVVideoCodecTypeH264: *const AnyObject;
    static AVVideoWidthKey: *const AnyObject;
    static AVVideoHeightKey: *const AnyObject;
}
#[link(name = "CoreVideo", kind = "framework")]
extern "C" {
    static kCVPixelBufferPixelFormatTypeKey: CFTypeRef;
    fn CVPixelBufferCreate(
        allocator: CFTypeRef,
        width: usize,
        height: usize,
        format: u32,
        attributes: CFTypeRef,
        out: *mut *mut CVBuffer,
    ) -> i32;
    fn CVPixelBufferLockBaseAddress(buffer: *mut CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferUnlockBaseAddress(buffer: *mut CVBuffer, flags: u64) -> i32;
    fn CVPixelBufferGetBaseAddress(buffer: *mut CVBuffer) -> *mut c_void;
    fn CVPixelBufferGetBytesPerRow(buffer: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetWidth(buffer: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetHeight(buffer: *mut CVBuffer) -> usize;
    fn CVPixelBufferGetPixelFormatType(buffer: *mut CVBuffer) -> u32;
    fn CVPixelBufferRelease(buffer: *mut CVBuffer);
}
/// `kCVPixelFormatType_32BGRA`.
const BGRA: u32 = u32::from_be_bytes(*b"BGRA");
const READ_ONLY: u64 = 1;
/// Frames copied from a video are at most this wide or tall.
pub const MAX_FRAME_SIDE: u32 = 1920;

fn class(name: &std::ffi::CStr) -> Result<&'static AnyClass, String> {
    AnyClass::get(name).ok_or_else(|| "AVFoundation is not available".to_owned())
}
fn file_url(path: &Path) -> Retained<NSURL> {
    NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()))
}
fn describe(error: *mut AnyObject) -> Option<String> {
    if error.is_null() {
        return None;
    }
    // SAFETY: a live NSError; `localizedDescription` returns an NSString.
    let text: Option<Retained<NSString>> = unsafe { msg_send![error, localizedDescription] };
    text.map(|t| t.to_string())
}
/// `{kCVPixelBufferPixelFormatTypeKey: 'BGRA'}`.
fn bgra_attributes() -> Option<Cf> {
    let format = sys::number_i32(BGRA as i32)?;
    // SAFETY: CoreVideo's own key constant and a live number.
    unsafe { sys::dictionary(&[(kCVPixelBufferPixelFormatTypeKey, format.ptr())]) }
}

/// Lock a BGRA pixel buffer and copy it out as RGBA rows, taking every
/// `step`-th pixel so neither side passes `MAX_FRAME_SIDE`.
///
/// # Safety
/// `buffer` must be a live pixel buffer.
unsafe fn copy_rgba(buffer: *mut CVBuffer) -> Option<([u32; 2], Vec<u8>)> {
    if buffer.is_null() || CVPixelBufferGetPixelFormatType(buffer) != BGRA {
        return None;
    }
    if CVPixelBufferLockBaseAddress(buffer, READ_ONLY) != 0 {
        return None;
    }
    let (w, h) = (
        CVPixelBufferGetWidth(buffer),
        CVPixelBufferGetHeight(buffer),
    );
    let row = CVPixelBufferGetBytesPerRow(buffer);
    let base = CVPixelBufferGetBaseAddress(buffer) as *const u8;
    let out = (!base.is_null() && w > 0 && h > 0 && row >= w * 4).then(|| {
        let step = w.max(h).div_ceil(MAX_FRAME_SIDE as usize).max(1);
        let (ow, oh) = (w.div_ceil(step), h.div_ceil(step));
        // SAFETY: while locked, the buffer holds `h` rows of `row` bytes.
        let src = std::slice::from_raw_parts(base, row * h);
        let mut px = Vec::with_capacity(ow * oh * 4);
        for y in (0..h).step_by(step) {
            let line = &src[y * row..y * row + w * 4];
            for x in (0..w).step_by(step) {
                let p = &line[x * 4..x * 4 + 4];
                px.extend_from_slice(&[p[2], p[1], p[0], 255]);
            }
        }
        ([ow as u32, oh as u32], px)
    });
    CVPixelBufferUnlockBaseAddress(buffer, READ_ONLY);
    out
}

/// What a sound or video file holds, read without playing it.
#[derive(Clone, Debug, PartialEq)]
pub struct Probe {
    pub duration: Option<f64>,
    /// Displayed size (rotation applied), for a video.
    pub size: Option<[u32; 2]>,
    pub fps: Option<f32>,
}

/// An AVPlayer for one file, with a video output when it has pictures.
pub struct AvPlayer {
    player: Retained<AnyObject>,
    item: Retained<AnyObject>,
    asset: Retained<AnyObject>,
    output: Option<Retained<AnyObject>>,
    pub probe: Probe,
}
impl AvPlayer {
    /// Open a local file. Fails with a reason when macOS cannot play it.
    pub fn open(path: &Path, want_video: bool) -> Result<Self, String> {
        autoreleasepool(|_| {
            let url = file_url(path);
            // SAFETY: class looked up by name; arguments are a live NSURL and
            // nil options; the result follows Cocoa's naming rules.
            let asset: Option<Retained<AnyObject>> = unsafe {
                msg_send![class(c"AVURLAsset")?, URLAssetWithURL: &*url, options: std::ptr::null::<AnyObject>()]
            };
            let asset = asset.ok_or("macOS could not read this file")?;
            // SAFETY: plain property reads of a live asset (they may wait
            // for the file's header; this runs on a worker thread).
            let (playable, duration): (Bool, CMTime) =
                unsafe { (msg_send![&*asset, isPlayable], msg_send![&*asset, duration]) };
            if !playable.as_bool() {
                return Err("macOS cannot play this file".to_owned());
            }
            let mut probe = Probe {
                duration: duration.as_seconds(),
                size: None,
                fps: None,
            };
            // SAFETY: a live asset and AVFoundation's media-type constant.
            let tracks: Option<Retained<AnyObject>> =
                unsafe { msg_send![&*asset, tracksWithMediaType: AVMediaTypeVideo] };
            let track: Option<Retained<AnyObject>> = match &tracks {
                // SAFETY: a live NSArray.
                Some(t) => unsafe { msg_send![&**t, firstObject] },
                None => None,
            };
            if let Some(track) = &track {
                // SAFETY: property reads of a live track.
                let (size, fps, turn): (Size, f32, Transform) = unsafe {
                    (
                        msg_send![&**track, naturalSize],
                        msg_send![&**track, nominalFrameRate],
                        msg_send![&**track, preferredTransform],
                    )
                };
                let [a, b, c, d, _, _] = turn.0;
                let w = (a * size.width + c * size.height).abs();
                let h = (b * size.width + d * size.height).abs();
                if w >= 1.0 && h >= 1.0 && w < 1e5 && h < 1e5 {
                    probe.size = Some([w.round() as u32, h.round() as u32]);
                }
                probe.fps = (fps.is_finite() && fps > 0.0).then_some(fps);
            }
            // SAFETY: a live asset; the result follows the naming rules.
            let item: Option<Retained<AnyObject>> =
                unsafe { msg_send![class(c"AVPlayerItem")?, playerItemWithAsset: &*asset] };
            let item = item.ok_or("macOS could not prepare this file")?;
            let output = if want_video && probe.size.is_some() {
                let attributes = bgra_attributes().ok_or("no pixel format")?;
                let cls = class(c"AVPlayerItemVideoOutput")?;
                // SAFETY: alloc + init pair on a live class; the dictionary is
                // a live CFDictionary (toll-free bridged to NSDictionary).
                let output: Option<Retained<AnyObject>> = unsafe {
                    let allocated: objc2::rc::Allocated<AnyObject> = msg_send![cls, alloc];
                    msg_send![allocated, initWithPixelBufferAttributes: attributes.ptr() as *const AnyObject]
                };
                let output = output.ok_or("macOS could not prepare the video")?;
                // SAFETY: live item and output.
                let _: () = unsafe { msg_send![&*item, addOutput: &*output] };
                Some(output)
            } else {
                None
            };
            // SAFETY: a live item; the result follows the naming rules.
            let player: Option<Retained<AnyObject>> =
                unsafe { msg_send![class(c"AVPlayer")?, playerWithPlayerItem: &*item] };
            let player = player.ok_or("macOS could not make a player")?;
            // SAFETY: `AVPlayerActionAtItemEndPause` is 1.
            let _: () = unsafe { msg_send![&*player, setActionAtItemEnd: 1isize] };
            Ok(Self {
                player,
                item,
                asset,
                output,
                probe,
            })
        })
    }
    /// `Ok(true)` once ready to play, `Ok(false)` while loading.
    pub fn ready(&self) -> Result<bool, String> {
        autoreleasepool(|_| {
            // SAFETY: a property read of a live item.
            let status: isize = unsafe { msg_send![&*self.item, status] };
            match status {
                1 => Ok(true),
                2 => {
                    // SAFETY: a live item; `error` may be nil.
                    let error: *mut AnyObject = unsafe { msg_send![&*self.item, error] };
                    Err(describe(error).unwrap_or_else(|| "macOS could not play this file".into()))
                }
                _ => Ok(false),
            }
        })
    }
    pub fn play(&self, rate: f32) {
        // SAFETY: a live player; the rate is finite and positive.
        autoreleasepool(|_| unsafe {
            let _: () = msg_send![&*self.player, playImmediatelyAtRate: rate.clamp(0.25, 4.0)];
        })
    }
    pub fn pause(&self) {
        // SAFETY: a live player.
        autoreleasepool(|_| unsafe {
            let _: () = msg_send![&*self.player, pause];
        })
    }
    pub fn set_rate(&self, rate: f32) {
        // SAFETY: a live player.
        autoreleasepool(|_| unsafe {
            let _: () = msg_send![&*self.player, setRate: rate.clamp(0.25, 4.0)];
        })
    }
    pub fn set_volume(&self, volume: f32) {
        // SAFETY: a live player.
        autoreleasepool(|_| unsafe {
            let _: () = msg_send![&*self.player, setVolume: volume.clamp(0.0, 1.0)];
        })
    }
    pub fn seek(&self, seconds: f64) {
        let zero = CMTime::frame(0, 600);
        // SAFETY: a live player; exact seeks (zero tolerance).
        autoreleasepool(|_| unsafe {
            let _: () = msg_send![&*self.player, seekToTime: CMTime::seconds(seconds), toleranceBefore: zero, toleranceAfter: zero];
        })
    }
    pub fn position(&self) -> f64 {
        // SAFETY: a property read of a live player.
        let now: CMTime = unsafe { msg_send![&*self.player, currentTime] };
        now.as_seconds().unwrap_or(0.0)
    }
    /// Whether the player is moving (its rate is not zero).
    pub fn moving(&self) -> bool {
        // SAFETY: a property read of a live player.
        let rate: f32 = unsafe { msg_send![&*self.player, rate] };
        rate != 0.0
    }
    /// A new video frame for the item's current time, when there is one.
    pub fn frame(&self) -> Option<([u32; 2], Vec<u8>)> {
        let output = self.output.as_ref()?;
        autoreleasepool(|_| {
            // SAFETY: live item and output; the pixel buffer comes from a
            // *copy* method, is checked for null, read while locked
            // (`copy_rgba`) and released exactly once.
            unsafe {
                let now: CMTime = msg_send![&*self.item, currentTime];
                let fresh: Bool = msg_send![&**output, hasNewPixelBufferForItemTime: now];
                if !fresh.as_bool() {
                    return None;
                }
                let buffer: *mut CVBuffer = msg_send![&**output, copyPixelBufferForItemTime: now, itemTimeForDisplay: std::ptr::null_mut::<CMTime>()];
                if buffer.is_null() {
                    return None;
                }
                let out = copy_rgba(buffer);
                CVPixelBufferRelease(buffer);
                out
            }
        })
    }
    /// The video's first picture, upright and at most `max_side` pixels
    /// (straight RGBA).
    pub fn poster(&self, max_side: u32) -> Option<([u32; 2], Vec<u8>)> {
        poster(&self.asset, max_side)
    }
}
impl Drop for AvPlayer {
    fn drop(&mut self) {
        // Silence first; the objects are released after this by `Retained`.
        self.pause();
    }
}

fn poster(asset: &AnyObject, max_side: u32) -> Option<([u32; 2], Vec<u8>)> {
    autoreleasepool(|_| {
        let cls = AnyClass::get(c"AVAssetImageGenerator")?;
        // SAFETY: a live asset; the generator follows the naming rules; the
        // CGImage comes from a *copy* method and is owned by a guard.
        unsafe {
            let generator: Option<Retained<AnyObject>> =
                msg_send![cls, assetImageGeneratorWithAsset: asset];
            let generator = generator?;
            let _: () = msg_send![&*generator, setAppliesPreferredTrackTransform: true];
            let side = f64::from(max_side.max(1));
            let _: () = msg_send![&*generator, setMaximumSize: Size { width: side, height: side }];
            let zero = CMTime::frame(0, 600);
            let _: () = msg_send![&*generator, setRequestedTimeToleranceBefore: zero];
            let _: () = msg_send![&*generator, setRequestedTimeToleranceAfter: zero];
            let image: *mut CGImage = msg_send![&*generator, copyCGImageAtTime: zero, actualTime: std::ptr::null_mut::<CMTime>(), error: std::ptr::null_mut::<*mut AnyObject>()];
            let image = Cf::owned(image as CFTypeRef)?;
            let (size, mut px) = sys::draw_image(image.ptr(), max_side)?;
            sys::unpremultiply(&mut px);
            Some((size, px))
        }
    })
}

/// Read a file's length and picture size without making a player.
pub fn probe(path: &Path) -> Result<Probe, String> {
    AvPlayer::open(path, false).map(|p| p.probe.clone())
}

/// Write a short silent H.264 MP4 with AVAssetWriter, for tests: one frame
/// per colour, each a left-to-right shading of it with a light bar that
/// moves across. Blocks until written.
pub fn write_mp4(path: &Path, size: [u32; 2], fps: i32, colors: &[[u8; 3]]) -> Result<(), String> {
    autoreleasepool(|_| {
        let url = file_url(path);
        let mut error: *mut AnyObject = std::ptr::null_mut();
        // SAFETY: every message goes to a live object of the named class with
        // AVFoundation's own constants; pixel buffers are created, filled
        // while locked, appended, and released exactly once.
        unsafe {
            let writer: Option<Retained<AnyObject>> = msg_send![class(c"AVAssetWriter")?, assetWriterWithURL: &*url, fileType: AVFileTypeMPEG4, error: &mut error];
            let writer = writer.ok_or_else(|| describe(error).unwrap_or("no writer".into()))?;
            let w = sys::number_i32(size[0] as i32).ok_or("number")?;
            let h = sys::number_i32(size[1] as i32).ok_or("number")?;
            let settings = sys::dictionary(&[
                (
                    AVVideoCodecKey as CFTypeRef,
                    AVVideoCodecTypeH264 as CFTypeRef,
                ),
                (AVVideoWidthKey as CFTypeRef, w.ptr()),
                (AVVideoHeightKey as CFTypeRef, h.ptr()),
            ])
            .ok_or("settings")?;
            let input: Option<Retained<AnyObject>> = msg_send![class(c"AVAssetWriterInput")?, assetWriterInputWithMediaType: AVMediaTypeVideo, outputSettings: settings.ptr() as *const AnyObject];
            let input = input.ok_or("no writer input")?;
            let _: () = msg_send![&*input, setExpectsMediaDataInRealTime: false];
            let adaptor: Option<Retained<AnyObject>> = msg_send![class(c"AVAssetWriterInputPixelBufferAdaptor")?, assetWriterInputPixelBufferAdaptorWithAssetWriterInput: &*input, sourcePixelBufferAttributes: std::ptr::null::<AnyObject>()];
            let adaptor = adaptor.ok_or("no adaptor")?;
            let _: () = msg_send![&*writer, addInput: &*input];
            let started: Bool = msg_send![&*writer, startWriting];
            if !started.as_bool() {
                let e: *mut AnyObject = msg_send![&*writer, error];
                return Err(describe(e).unwrap_or("could not start writing".into()));
            }
            let _: () = msg_send![&*writer, startSessionAtSourceTime: CMTime::frame(0, fps)];
            for (i, rgb) in colors.iter().enumerate() {
                let start = std::time::Instant::now();
                loop {
                    let ready: Bool = msg_send![&*input, isReadyForMoreMediaData];
                    if ready.as_bool() {
                        break;
                    }
                    if start.elapsed() > std::time::Duration::from_secs(20) {
                        return Err("the encoder did not take frames".into());
                    }
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                let mut buffer: *mut CVBuffer = std::ptr::null_mut();
                if CVPixelBufferCreate(
                    std::ptr::null(),
                    size[0] as usize,
                    size[1] as usize,
                    BGRA,
                    std::ptr::null(),
                    &mut buffer,
                ) != 0
                    || buffer.is_null()
                {
                    return Err("no pixel buffer".into());
                }
                if CVPixelBufferLockBaseAddress(buffer, 0) == 0 {
                    let row = CVPixelBufferGetBytesPerRow(buffer);
                    let base = CVPixelBufferGetBaseAddress(buffer) as *mut u8;
                    if !base.is_null() {
                        let px = std::slice::from_raw_parts_mut(base, row * size[1] as usize);
                        let (w, n) = (size[0] as usize, colors.len().max(1));
                        let bar = (i * w / n + w / 3) % w;
                        for y in 0..size[1] as usize {
                            for x in 0..w {
                                let o = y * row + x * 4;
                                let shade = |c: u8| {
                                    (u32::from(c) * (128 + 127 * x as u32 / w as u32) / 255) as u8
                                };
                                let near = x.abs_diff(bar) < (w / 24).max(1);
                                let [r, g, b] = if near {
                                    [240, 240, 240]
                                } else {
                                    [shade(rgb[0]), shade(rgb[1]), shade(rgb[2])]
                                };
                                px[o..o + 4].copy_from_slice(&[b, g, r, 255]);
                            }
                        }
                    }
                    CVPixelBufferUnlockBaseAddress(buffer, 0);
                }
                let ok: Bool = msg_send![&*adaptor, appendPixelBuffer: buffer, withPresentationTime: CMTime::frame(i as i64, fps)];
                CVPixelBufferRelease(buffer);
                if !ok.as_bool() {
                    let e: *mut AnyObject = msg_send![&*writer, error];
                    return Err(describe(e).unwrap_or("could not add a frame".into()));
                }
            }
            let _: () = msg_send![&*input, markAsFinished];
            let _: () = msg_send![&*writer, endSessionAtSourceTime: CMTime::frame(colors.len() as i64, fps)];
            // The blocking form: this runs on a test's own thread.
            let done: Bool = msg_send![&*writer, finishWriting];
            if !done.as_bool() {
                let e: *mut AnyObject = msg_send![&*writer, error];
                return Err(describe(e).unwrap_or("could not finish writing".into()));
            }
            Ok(())
        }
    })
}

// ---------------------------------------------------------------- PDF text (PDFKit)

#[link(name = "PDFKit", kind = "framework")]
extern "C" {
    // Referenced so the framework is linked and its classes can be found.
    static PDFDocumentDidUnlockNotification: *const AnyObject;
}

/// Each page's text, read with PDFKit (CoreGraphics has no text reader):
/// at most `max_pages` pages and about `max_bytes` of text in all. Locked
/// documents have none.
pub fn pdf_text(path: &Path, max_pages: usize, max_bytes: usize) -> Result<Vec<String>, String> {
    autoreleasepool(|_| {
        // SAFETY: a plain read of PDFKit's constant (it is never null).
        let linked = unsafe { !PDFDocumentDidUnlockNotification.is_null() };
        let cls = AnyClass::get(c"PDFDocument")
            .filter(|_| linked)
            .ok_or("PDFKit is not available")?;
        let url = file_url(path);
        // SAFETY: alloc + init pair on a live class with a live NSURL; the
        // document follows Cocoa's naming rules (nil when unreadable).
        let doc: Option<Retained<AnyObject>> = unsafe {
            let allocated: objc2::rc::Allocated<AnyObject> = msg_send![cls, alloc];
            msg_send![allocated, initWithURL: &*url]
        };
        let doc = doc.ok_or("macOS could not read this PDF")?;
        // SAFETY: property reads of a live document.
        let (locked, count): (Bool, usize) =
            unsafe { (msg_send![&*doc, isLocked], msg_send![&*doc, pageCount]) };
        if locked.as_bool() {
            return Err("it is password protected".into());
        }
        let mut pages = Vec::with_capacity(count.min(max_pages));
        let mut total = 0usize;
        for i in 0..count.min(max_pages) {
            let text = autoreleasepool(|_| {
                // SAFETY: an index below the page count of a live document;
                // the page and its text may be nil, which is checked.
                unsafe {
                    let page: Option<Retained<AnyObject>> = msg_send![&*doc, pageAtIndex: i];
                    let page = page?;
                    let text: Option<Retained<NSString>> = msg_send![&*page, string];
                    text.map(|t| t.to_string())
                }
            })
            .unwrap_or_default();
            total += text.len();
            pages.push(text);
            if total > max_bytes {
                break;
            }
        }
        Ok(pages)
    })
}
