//! macOS's own decoders, reached without new crates (media slice): ImageIO
//! for pictures and their animation frames, CoreGraphics for drawing them
//! (and PDF pages) into RGBA, and the encoders the tests use to make small
//! files at test time.
//!
//! Safety rules for everything below:
//!
//! - Every Core Foundation object made here by a *Create* or *Copy* call is
//!   owned by a [`Cf`] guard, which releases it exactly once when dropped.
//!   Objects reached by a *Get* call are borrowed from their owner and never
//!   released; their owner outlives every use.
//! - Every pointer a framework returns is checked for null before it is used.
//! - Pixel buffers handed to CoreGraphics are Rust `Vec`s sized for the
//!   context (`width × height × 4`), and the context is released before the
//!   buffer is returned, so nothing writes into it afterwards.
//! - Nothing here keeps global state; the guards are not `Send`, so each
//!   object stays on the thread that made it.
#![allow(non_upper_case_globals, dead_code)]
use std::ffi::{c_char, c_void, CString};
use std::path::Path;

pub type CFTypeRef = *const c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}
impl CGRect {
    pub fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self {
            origin: CGPoint { x, y },
            size: CGSize {
                width: w,
                height: h,
            },
        }
    }
}
/// `x' = a·x + c·y + tx`, `y' = b·x + d·y + ty`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CGAffineTransform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

#[repr(C)]
pub struct KeyCallBacks([usize; 6]);
#[repr(C)]
pub struct ValueCallBacks([usize; 5]);

#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    static kCFTypeDictionaryKeyCallBacks: KeyCallBacks;
    static kCFTypeDictionaryValueCallBacks: ValueCallBacks;
    static kCFBooleanTrue: CFTypeRef;
    fn CFRelease(cf: CFTypeRef);
    fn CFGetTypeID(cf: CFTypeRef) -> usize;
    fn CFNumberGetTypeID() -> usize;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFDataCreate(allocator: CFTypeRef, bytes: *const u8, length: isize) -> CFTypeRef;
    fn CFDataCreateMutable(allocator: CFTypeRef, capacity: isize) -> CFTypeRef;
    fn CFDataGetLength(data: CFTypeRef) -> isize;
    fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    fn CFDictionaryCreate(
        allocator: CFTypeRef,
        keys: *const CFTypeRef,
        values: *const CFTypeRef,
        count: isize,
        key_callbacks: *const KeyCallBacks,
        value_callbacks: *const ValueCallBacks,
    ) -> CFTypeRef;
    fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
    fn CFNumberCreate(allocator: CFTypeRef, kind: isize, value: *const c_void) -> CFTypeRef;
    fn CFNumberGetValue(number: CFTypeRef, kind: isize, value: *mut c_void) -> bool;
    fn CFStringCreateWithBytes(
        allocator: CFTypeRef,
        bytes: *const u8,
        length: isize,
        encoding: u32,
        external: bool,
    ) -> CFTypeRef;
    fn CFStringGetCString(s: CFTypeRef, buffer: *mut c_char, size: isize, encoding: u32) -> bool;
    fn CFArrayGetCount(array: CFTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CFTypeRef, index: isize) -> CFTypeRef;
}
const kCFNumberSInt32Type: isize = 3;
const kCFNumberFloat64Type: isize = 6;
const kCFStringEncodingUTF8: u32 = 0x0800_0100;

#[link(name = "ImageIO", kind = "framework")]
extern "C" {
    fn CGImageSourceCreateWithData(data: CFTypeRef, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceGetCount(source: CFTypeRef) -> usize;
    fn CGImageSourceGetType(source: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceCopyProperties(source: CFTypeRef, options: CFTypeRef) -> CFTypeRef;
    fn CGImageSourceCopyPropertiesAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageSourceCreateImageAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageSourceCreateThumbnailAtIndex(
        source: CFTypeRef,
        index: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageDestinationCreateWithData(
        data: CFTypeRef,
        kind: CFTypeRef,
        count: usize,
        options: CFTypeRef,
    ) -> CFTypeRef;
    fn CGImageDestinationSetProperties(destination: CFTypeRef, properties: CFTypeRef);
    fn CGImageDestinationAddImage(destination: CFTypeRef, image: CFTypeRef, properties: CFTypeRef);
    fn CGImageDestinationFinalize(destination: CFTypeRef) -> bool;
    fn CGImageDestinationCopyTypeIdentifiers() -> CFTypeRef;
    static kCGImagePropertyPixelWidth: CFTypeRef;
    static kCGImagePropertyPixelHeight: CFTypeRef;
    static kCGImagePropertyGIFDictionary: CFTypeRef;
    static kCGImagePropertyGIFDelayTime: CFTypeRef;
    static kCGImagePropertyGIFUnclampedDelayTime: CFTypeRef;
    static kCGImagePropertyGIFLoopCount: CFTypeRef;
    static kCGImagePropertyPNGDictionary: CFTypeRef;
    static kCGImagePropertyAPNGDelayTime: CFTypeRef;
    static kCGImagePropertyAPNGUnclampedDelayTime: CFTypeRef;
    static kCGImagePropertyAPNGLoopCount: CFTypeRef;
    static kCGImagePropertyWebPDictionary: CFTypeRef;
    static kCGImagePropertyWebPDelayTime: CFTypeRef;
    static kCGImagePropertyWebPUnclampedDelayTime: CFTypeRef;
    static kCGImagePropertyWebPLoopCount: CFTypeRef;
    static kCGImagePropertyHEICSDictionary: CFTypeRef;
    static kCGImagePropertyHEICSDelayTime: CFTypeRef;
    static kCGImagePropertyHEICSUnclampedDelayTime: CFTypeRef;
    static kCGImagePropertyHEICSLoopCount: CFTypeRef;
    static kCGImageSourceShouldCache: CFTypeRef;
    static kCGImageSourceThumbnailMaxPixelSize: CFTypeRef;
    static kCGImageSourceCreateThumbnailFromImageAlways: CFTypeRef;
    static kCGImageSourceCreateThumbnailWithTransform: CFTypeRef;
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    static kCGColorSpaceSRGB: CFTypeRef;
    fn CGColorSpaceCreateWithName(name: CFTypeRef) -> CFTypeRef;
    fn CGImageGetWidth(image: CFTypeRef) -> usize;
    fn CGImageGetHeight(image: CFTypeRef) -> usize;
    fn CGBitmapContextCreate(
        data: *mut c_void,
        width: usize,
        height: usize,
        bits_per_component: usize,
        bytes_per_row: usize,
        space: CFTypeRef,
        bitmap_info: u32,
    ) -> CFTypeRef;
    fn CGBitmapContextCreateImage(context: CFTypeRef) -> CFTypeRef;
    fn CGContextDrawImage(context: CFTypeRef, rect: CGRect, image: CFTypeRef);
    fn CGContextSetInterpolationQuality(context: CFTypeRef, quality: i32);
    fn CGContextSetRGBFillColor(context: CFTypeRef, r: f64, g: f64, b: f64, a: f64);
    fn CGContextFillRect(context: CFTypeRef, rect: CGRect);
    fn CGContextConcatCTM(context: CFTypeRef, transform: CGAffineTransform);
    fn CGContextClipToRect(context: CFTypeRef, rect: CGRect);
    fn CGContextBeginPage(context: CFTypeRef, media_box: *const CGRect);
    fn CGContextEndPage(context: CFTypeRef);
    fn CGDataProviderCreateWithFilename(filename: *const c_char) -> CFTypeRef;
    fn CGDataConsumerCreateWithCFData(data: CFTypeRef) -> CFTypeRef;
    fn CGPDFDocumentCreateWithProvider(provider: CFTypeRef) -> CFTypeRef;
    fn CGPDFDocumentGetNumberOfPages(document: CFTypeRef) -> usize;
    fn CGPDFDocumentGetPage(document: CFTypeRef, page_number: usize) -> CFTypeRef;
    fn CGPDFDocumentIsEncrypted(document: CFTypeRef) -> bool;
    fn CGPDFDocumentIsUnlocked(document: CFTypeRef) -> bool;
    fn CGPDFDocumentUnlockWithPassword(document: CFTypeRef, password: *const c_char) -> bool;
    fn CGPDFPageGetBoxRect(page: CFTypeRef, box_kind: i32) -> CGRect;
    fn CGPDFPageGetRotationAngle(page: CFTypeRef) -> i32;
    fn CGContextDrawPDFPage(context: CFTypeRef, page: CFTypeRef);
    fn CGPDFContextCreate(
        consumer: CFTypeRef,
        media_box: *const CGRect,
        auxiliary: CFTypeRef,
    ) -> CFTypeRef;
    fn CGPDFContextClose(context: CFTypeRef);
    static kCGPDFContextUserPassword: CFTypeRef;
    static kCGPDFContextOwnerPassword: CFTypeRef;
}
/// `kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big`: bytes in
/// memory read R, G, B, A, colour premultiplied by alpha.
const RGBA_PREMULTIPLIED: u32 = 1 | (4 << 12);
const kCGInterpolationHigh: i32 = 3;
const kCGPDFCropBox: i32 = 1;

// ---------------------------------------------------------------- ownership

/// An owned Core Foundation object (from a Create or Copy call), released
/// exactly once when dropped. Not `Send`: it stays on its own thread.
pub struct Cf(CFTypeRef);
impl Cf {
    /// Take ownership of a +1 reference; `None` for null.
    pub fn owned(p: CFTypeRef) -> Option<Self> {
        // Lazily: a guard is never made (and so never released) for null.
        (!p.is_null()).then(|| Self(p))
    }
    pub fn ptr(&self) -> CFTypeRef {
        self.0
    }
}
impl Drop for Cf {
    fn drop(&mut self) {
        // SAFETY: `self.0` is a non-null +1 reference this guard owns, and
        // this is the only place it is released.
        unsafe { CFRelease(self.0) }
    }
}

fn cf_string(text: &str) -> Option<Cf> {
    // SAFETY: the bytes are valid for `len` and copied by the call.
    Cf::owned(unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            text.as_ptr(),
            text.len() as isize,
            kCFStringEncodingUTF8,
            false,
        )
    })
}
fn rust_string(s: CFTypeRef) -> Option<String> {
    // SAFETY: `s` is checked to be a live CFString; the buffer is ours and
    // its size is passed.
    unsafe {
        if s.is_null() || CFGetTypeID(s) != CFStringGetTypeID() {
            return None;
        }
        let mut buffer = vec![0 as c_char; 512];
        if !CFStringGetCString(
            s,
            buffer.as_mut_ptr(),
            buffer.len() as isize,
            kCFStringEncodingUTF8,
        ) {
            return None;
        }
        let bytes: Vec<u8> = buffer
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        String::from_utf8(bytes).ok()
    }
}
fn number_f64(n: f64) -> Option<Cf> {
    // SAFETY: the value is read from a live f64 during the call.
    Cf::owned(unsafe {
        CFNumberCreate(
            std::ptr::null(),
            kCFNumberFloat64Type,
            (&n as *const f64).cast(),
        )
    })
}
pub fn number_i32(n: i32) -> Option<Cf> {
    // SAFETY: as above.
    Cf::owned(unsafe {
        CFNumberCreate(
            std::ptr::null(),
            kCFNumberSInt32Type,
            (&n as *const i32).cast(),
        )
    })
}
/// A dictionary of borrowed keys and values; the dictionary retains them.
pub fn dictionary(pairs: &[(CFTypeRef, CFTypeRef)]) -> Option<Cf> {
    if pairs.iter().any(|(k, v)| k.is_null() || v.is_null()) {
        return None;
    }
    let keys: Vec<CFTypeRef> = pairs.iter().map(|p| p.0).collect();
    let values: Vec<CFTypeRef> = pairs.iter().map(|p| p.1).collect();
    // SAFETY: both arrays hold `len` live CF objects; the standard callbacks
    // retain them for the dictionary's lifetime.
    Cf::owned(unsafe {
        CFDictionaryCreate(
            std::ptr::null(),
            keys.as_ptr(),
            values.as_ptr(),
            keys.len() as isize,
            &kCFTypeDictionaryKeyCallBacks,
            &kCFTypeDictionaryValueCallBacks,
        )
    })
}
/// A borrowed value of a dictionary (checked to be one), or null.
fn get(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef {
    // SAFETY: `dict` is checked to be a live CFDictionary.
    unsafe {
        if dict.is_null() || key.is_null() || CFGetTypeID(dict) != CFDictionaryGetTypeID() {
            return std::ptr::null();
        }
        CFDictionaryGetValue(dict, key)
    }
}
fn get_f64(dict: CFTypeRef, key: CFTypeRef) -> Option<f64> {
    let n = get(dict, key);
    // SAFETY: `n` is checked to be a live CFNumber; the out value is ours.
    unsafe {
        if n.is_null() || CFGetTypeID(n) != CFNumberGetTypeID() {
            return None;
        }
        let mut out = 0f64;
        CFNumberGetValue(n, kCFNumberFloat64Type, (&mut out as *mut f64).cast()).then_some(out)
    }
}
fn data_bytes(data: CFTypeRef) -> Vec<u8> {
    // SAFETY: `data` is a live CFData; its bytes are valid for its length
    // and copied out before it can change.
    unsafe {
        let len = CFDataGetLength(data);
        let ptr = CFDataGetBytePtr(data);
        if len <= 0 || ptr.is_null() {
            return Vec::new();
        }
        std::slice::from_raw_parts(ptr, len as usize).to_vec()
    }
}

// ---------------------------------------------------------------- pictures

/// Draw `image` (a CGImage) into fresh premultiplied RGBA rows of `size`,
/// scaling it with high-quality interpolation and converting to sRGB.
fn draw_rgba(image: CFTypeRef, size: [u32; 2], background: Option<[f64; 3]>) -> Option<Vec<u8>> {
    let [w, h] = size;
    if image.is_null() || w == 0 || h == 0 {
        return None;
    }
    let mut px = vec![0u8; w as usize * h as usize * 4];
    // SAFETY: the colour space and context are owned guards; the context
    // draws into `px`, which is exactly `w × h × 4` bytes with a row of
    // `w × 4`, and is released (end of this block) before `px` is returned.
    unsafe {
        let space = Cf::owned(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
        let ctx = Cf::owned(CGBitmapContextCreate(
            px.as_mut_ptr().cast(),
            w as usize,
            h as usize,
            8,
            w as usize * 4,
            space.ptr(),
            RGBA_PREMULTIPLIED,
        ))?;
        CGContextSetInterpolationQuality(ctx.ptr(), kCGInterpolationHigh);
        let rect = CGRect::new(0.0, 0.0, f64::from(w), f64::from(h));
        if let Some([r, g, b]) = background {
            CGContextSetRGBFillColor(ctx.ptr(), r, g, b, 1.0);
            CGContextFillRect(ctx.ptr(), rect);
        }
        CGContextDrawImage(ctx.ptr(), rect, image);
        drop(ctx);
    }
    Some(px)
}

/// A CGImage drawn so its longest side is at most `max_side`:
/// (size, premultiplied RGBA).
pub fn draw_image(image: CFTypeRef, max_side: u32) -> Option<([u32; 2], Vec<u8>)> {
    if image.is_null() {
        return None;
    }
    // SAFETY: `image` is a live CGImage (checked non-null above).
    let (w, h) = unsafe { (CGImageGetWidth(image), CGImageGetHeight(image)) };
    if w == 0 || h == 0 || w > 1 << 16 || h > 1 << 16 {
        return None;
    }
    let size = fit([w as u32, h as u32], max_side.max(1));
    Some((size, draw_rgba(image, size, None)?))
}
/// The longest side brought within `max`, keeping the shape.
pub fn fit(size: [u32; 2], max: u32) -> [u32; 2] {
    let longest = size[0].max(size[1]);
    if longest <= max {
        return size;
    }
    let scale = f64::from(max) / f64::from(longest);
    [
        ((f64::from(size[0]) * scale).round() as u32).clamp(1, max),
        ((f64::from(size[1]) * scale).round() as u32).clamp(1, max),
    ]
}

/// One picture file opened by ImageIO.
pub struct Source {
    source: Cf,
    _data: Cf,
}
impl Source {
    /// ImageIO's reader for these bytes (copied), when it knows the format.
    pub fn new(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() {
            return None;
        }
        // SAFETY: `bytes` is valid for its length and copied into the CFData.
        let data = Cf::owned(unsafe {
            CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
        })?;
        // SAFETY: `data` is a live CFData; a null result is refused.
        let source =
            Cf::owned(unsafe { CGImageSourceCreateWithData(data.ptr(), std::ptr::null()) })?;
        let s = Self {
            source,
            _data: data,
        };
        (s.count() > 0).then_some(s)
    }
    /// Pictures (frames) in the file.
    pub fn count(&self) -> usize {
        // SAFETY: a live image source.
        unsafe { CGImageSourceGetCount(self.source.ptr()) }
    }
    /// The format's type identifier (`com.compuserve.gif`, `public.heic`, …).
    pub fn type_identifier(&self) -> Option<String> {
        // SAFETY: a live image source; the result is borrowed (a Get call).
        rust_string(unsafe { CGImageSourceGetType(self.source.ptr()) })
    }
    fn properties(&self, index: usize) -> Option<Cf> {
        // SAFETY: a live source; the index is checked; the result is a Copy.
        (index < self.count()).then(|| {
            Cf::owned(unsafe {
                CGImageSourceCopyPropertiesAtIndex(self.source.ptr(), index, std::ptr::null())
            })
        })?
    }
    /// The frame's pixel size, from its header.
    pub fn size(&self, index: usize) -> Option<[u32; 2]> {
        let props = self.properties(index)?;
        // SAFETY: reading two well-known keys of a live dictionary.
        let (w, h) = unsafe {
            (
                get_f64(props.ptr(), kCGImagePropertyPixelWidth)?,
                get_f64(props.ptr(), kCGImagePropertyPixelHeight)?,
            )
        };
        (w >= 1.0 && h >= 1.0 && w < 1e6 && h < 1e6).then_some([w as u32, h as u32])
    }
    /// How long frame `index` shows, in seconds, as the file says
    /// (GIF, animated PNG, animated WebP or HEIC sequence).
    pub fn delay(&self, index: usize) -> Option<f64> {
        let props = self.properties(index)?;
        // SAFETY: borrowed values of a live dictionary, read while it lives.
        unsafe {
            for (dict, unclamped, clamped) in [
                (
                    kCGImagePropertyGIFDictionary,
                    kCGImagePropertyGIFUnclampedDelayTime,
                    kCGImagePropertyGIFDelayTime,
                ),
                (
                    kCGImagePropertyPNGDictionary,
                    kCGImagePropertyAPNGUnclampedDelayTime,
                    kCGImagePropertyAPNGDelayTime,
                ),
                (
                    kCGImagePropertyWebPDictionary,
                    kCGImagePropertyWebPUnclampedDelayTime,
                    kCGImagePropertyWebPDelayTime,
                ),
                (
                    kCGImagePropertyHEICSDictionary,
                    kCGImagePropertyHEICSUnclampedDelayTime,
                    kCGImagePropertyHEICSDelayTime,
                ),
            ] {
                let inner = get(props.ptr(), dict);
                if inner.is_null() {
                    continue;
                }
                let found = get_f64(inner, unclamped)
                    .filter(|d| *d > 0.0)
                    .or_else(|| get_f64(inner, clamped));
                if found.is_some() {
                    return found;
                }
            }
        }
        None
    }
    /// How many times the animation plays (`0`: for ever), when the file says.
    pub fn loop_count(&self) -> Option<u32> {
        // SAFETY: a live source; the result is a Copy owned by the guard.
        let props =
            Cf::owned(unsafe { CGImageSourceCopyProperties(self.source.ptr(), std::ptr::null()) })?;
        // SAFETY: borrowed values of a live dictionary.
        unsafe {
            for (dict, key) in [
                (kCGImagePropertyGIFDictionary, kCGImagePropertyGIFLoopCount),
                (kCGImagePropertyPNGDictionary, kCGImagePropertyAPNGLoopCount),
                (
                    kCGImagePropertyWebPDictionary,
                    kCGImagePropertyWebPLoopCount,
                ),
                (
                    kCGImagePropertyHEICSDictionary,
                    kCGImagePropertyHEICSLoopCount,
                ),
            ] {
                if let Some(n) = get_f64(get(props.ptr(), dict), key) {
                    return Some(n.clamp(0.0, 1e6) as u32);
                }
            }
        }
        None
    }
    /// Frame `index` drawn at `size` (premultiplied RGBA). ImageIO composes
    /// animation frames onto the ones before them.
    pub fn frame(&self, index: usize, size: [u32; 2]) -> Option<Vec<u8>> {
        if index >= self.count() {
            return None;
        }
        // SAFETY: a live source and a checked index; the image is a Create
        // result owned by the guard until it has been drawn.
        let image = Cf::owned(unsafe {
            CGImageSourceCreateImageAtIndex(self.source.ptr(), index, std::ptr::null())
        })?;
        draw_rgba(image.ptr(), size, None)
    }
    /// The picture turned upright by its orientation and shrunk so its
    /// longest side is at most `max_side`: (size, premultiplied RGBA).
    pub fn upright(&self, max_side: u32) -> Option<([u32; 2], Vec<u8>)> {
        let max = number_i32(max_side.clamp(1, 1 << 15) as i32)?;
        // SAFETY: keys are ImageIO's own constants; values are live objects.
        let options = unsafe {
            dictionary(&[
                (kCGImageSourceThumbnailMaxPixelSize, max.ptr()),
                (kCGImageSourceCreateThumbnailFromImageAlways, kCFBooleanTrue),
                (kCGImageSourceCreateThumbnailWithTransform, kCFBooleanTrue),
                (kCGImageSourceShouldCache, kCFBooleanTrue),
            ])?
        };
        // SAFETY: a live source and options; the image is owned by the guard.
        let image = Cf::owned(unsafe {
            CGImageSourceCreateThumbnailAtIndex(self.source.ptr(), 0, options.ptr())
        })?;
        // SAFETY: a live CGImage.
        let size = unsafe { [CGImageGetWidth(image.ptr()), CGImageGetHeight(image.ptr())] };
        if size[0] == 0 || size[1] == 0 || size[0] > 1 << 15 || size[1] > 1 << 15 {
            return None;
        }
        let size = [size[0] as u32, size[1] as u32];
        Some((size, draw_rgba(image.ptr(), size, None)?))
    }
}

/// Premultiplied RGBA back to straight alpha (in place).
pub fn unpremultiply(px: &mut [u8]) {
    for p in px.chunks_exact_mut(4) {
        let a = p[3];
        if a != 0 && a != 255 {
            for c in &mut p[..3] {
                *c = ((u32::from(*c) * 255 + u32::from(a) / 2) / u32::from(a)).min(255) as u8;
            }
        }
    }
}

// ---------------------------------------------------------------- PDF

/// Where a PDF page's crop box goes so the page is drawn upright at
/// `scale`, with its rotation (0, 90, 180 or 270 degrees clockwise) applied.
/// The result maps page space to a bitmap whose origin is bottom-left.
pub fn page_transform(crop: CGRect, rotation: i32, scale: f64) -> CGAffineTransform {
    let (w, h) = (crop.size.width, crop.size.height);
    // Page point (u, v), relative to the crop box, to display space.
    let (a, b, c, d, tx, ty) = match rotation.rem_euclid(360) {
        90 => (0.0, -1.0, 1.0, 0.0, 0.0, w),
        180 => (-1.0, 0.0, 0.0, -1.0, w, h),
        270 => (0.0, 1.0, -1.0, 0.0, h, 0.0),
        _ => (1.0, 0.0, 0.0, 1.0, 0.0, 0.0),
    };
    // First move the crop box's corner to the origin.
    let (ox, oy) = (-crop.origin.x, -crop.origin.y);
    CGAffineTransform {
        a: a * scale,
        b: b * scale,
        c: c * scale,
        d: d * scale,
        tx: (a * ox + c * oy + tx) * scale,
        ty: (b * ox + d * oy + ty) * scale,
    }
}
/// A page's displayed size in points (rotation applied).
pub fn displayed_size(crop: CGRect, rotation: i32) -> [f64; 2] {
    let (w, h) = (crop.size.width.abs(), crop.size.height.abs());
    if rotation.rem_euclid(180) == 90 {
        [h, w]
    } else {
        [w, h]
    }
}

/// Why a PDF cannot be shown.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PdfError {
    Unreadable,
    Locked,
    Empty,
}

/// One PDF document opened by CoreGraphics (read lazily from its file).
pub struct Pdf {
    doc: Cf,
}
impl Pdf {
    pub fn open(path: &Path) -> Result<Self, PdfError> {
        use std::os::unix::ffi::OsStrExt;
        let name = CString::new(path.as_os_str().as_bytes()).map_err(|_| PdfError::Unreadable)?;
        // SAFETY: `name` is a NUL-terminated path; the provider and document
        // are Create results owned by guards (the document retains the
        // provider, which is released here).
        let doc = unsafe {
            let provider = Cf::owned(CGDataProviderCreateWithFilename(name.as_ptr()))
                .ok_or(PdfError::Unreadable)?;
            Cf::owned(CGPDFDocumentCreateWithProvider(provider.ptr()))
                .ok_or(PdfError::Unreadable)?
        };
        let pdf = Self { doc };
        // SAFETY: a live document; the empty password is NUL-terminated.
        unsafe {
            if CGPDFDocumentIsEncrypted(pdf.doc.ptr())
                && !CGPDFDocumentIsUnlocked(pdf.doc.ptr())
                && !CGPDFDocumentUnlockWithPassword(pdf.doc.ptr(), c"".as_ptr())
            {
                return Err(PdfError::Locked);
            }
        }
        if pdf.pages() == 0 {
            return Err(PdfError::Empty);
        }
        Ok(pdf)
    }
    pub fn pages(&self) -> usize {
        // SAFETY: a live document.
        unsafe { CGPDFDocumentGetNumberOfPages(self.doc.ptr()) }
    }
    /// Page `number` (1-based), borrowed from the document.
    fn page(&self, number: usize) -> Option<CFTypeRef> {
        if number == 0 || number > self.pages() {
            return None;
        }
        // SAFETY: a live document and an index in range; the page is
        // borrowed (a Get call) and the document outlives its use.
        let page = unsafe { CGPDFDocumentGetPage(self.doc.ptr(), number) };
        (!page.is_null()).then_some(page)
    }
    fn geometry(&self, number: usize) -> Option<(CFTypeRef, CGRect, i32)> {
        let page = self.page(number)?;
        // SAFETY: a live borrowed page.
        let (crop, rotation) = unsafe {
            (
                CGPDFPageGetBoxRect(page, kCGPDFCropBox),
                CGPDFPageGetRotationAngle(page),
            )
        };
        let ok = crop.size.width.abs() >= 1.0
            && crop.size.height.abs() >= 1.0
            && crop.size.width.abs() < 1e6
            && crop.size.height.abs() < 1e6;
        ok.then_some((page, crop, rotation))
    }
    /// Page `number`'s displayed size in points.
    pub fn page_size(&self, number: usize) -> Option<[f64; 2]> {
        let (_, crop, rotation) = self.geometry(number)?;
        Some(displayed_size(crop, rotation))
    }
    /// Page `number` drawn `width` pixels wide on white: (size, RGBA).
    pub fn render(&self, number: usize, width: u32) -> Option<([u32; 2], Vec<u8>)> {
        let (page, crop, rotation) = self.geometry(number)?;
        let [pw, ph] = displayed_size(crop, rotation);
        let width = width.clamp(1, 4096);
        let scale = f64::from(width) / pw;
        let height = ((ph * scale).round() as u32).clamp(1, 8192);
        let mut px = vec![0u8; width as usize * height as usize * 4];
        // SAFETY: as in `draw_rgba`: the context draws into `px` (sized for
        // it) and is released before `px` is returned; the page is borrowed
        // from the live document.
        unsafe {
            let space = Cf::owned(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
            let ctx = Cf::owned(CGBitmapContextCreate(
                px.as_mut_ptr().cast(),
                width as usize,
                height as usize,
                8,
                width as usize * 4,
                space.ptr(),
                RGBA_PREMULTIPLIED,
            ))?;
            let all = CGRect::new(0.0, 0.0, f64::from(width), f64::from(height));
            CGContextSetRGBFillColor(ctx.ptr(), 1.0, 1.0, 1.0, 1.0);
            CGContextFillRect(ctx.ptr(), all);
            CGContextClipToRect(ctx.ptr(), all);
            CGContextSetInterpolationQuality(ctx.ptr(), kCGInterpolationHigh);
            CGContextConcatCTM(ctx.ptr(), page_transform(crop, rotation, scale));
            CGContextDrawPDFPage(ctx.ptr(), page);
            drop(ctx);
        }
        Some(([width, height], px))
    }
}

// ---------------------------------------------------------------- encoders (tests)

/// A CGImage of straight RGBA rows (premultiplied on the way in).
fn image_from_rgba(size: [u32; 2], rgba: &[u8]) -> Option<Cf> {
    let [w, h] = size;
    if rgba.len() != w as usize * h as usize * 4 || w == 0 || h == 0 {
        return None;
    }
    let mut px: Vec<u8> = rgba.to_vec();
    for p in px.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        for c in &mut p[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
    // SAFETY: the context draws from `px` (sized for it); the image it makes
    // is a copy, so `px` may go once the context is released.
    unsafe {
        let space = Cf::owned(CGColorSpaceCreateWithName(kCGColorSpaceSRGB))?;
        let ctx = Cf::owned(CGBitmapContextCreate(
            px.as_mut_ptr().cast(),
            w as usize,
            h as usize,
            8,
            w as usize * 4,
            space.ptr(),
            RGBA_PREMULTIPLIED,
        ))?;
        Cf::owned(CGBitmapContextCreateImage(ctx.ptr()))
    }
}

/// The type identifiers ImageIO can write on this Mac.
pub fn writable_types() -> Vec<String> {
    // SAFETY: a Copy result owned by the guard; its items are borrowed.
    unsafe {
        let Some(array) = Cf::owned(CGImageDestinationCopyTypeIdentifiers()) else {
            return Vec::new();
        };
        (0..CFArrayGetCount(array.ptr()))
            .filter_map(|i| rust_string(CFArrayGetValueAtIndex(array.ptr(), i)))
            .collect()
    }
}

/// Encode frames (straight RGBA, all of `size`) with ImageIO as `uti`
/// (`com.compuserve.gif`, `public.png`, `public.heic`, `public.heics`, …),
/// each shown for its delay in seconds, looping for ever.
pub fn encode(uti: &str, size: [u32; 2], frames: &[(&[u8], f64)]) -> Option<Vec<u8>> {
    let kind = cf_string(uti)?;
    // SAFETY: all objects are owned guards or ImageIO's constants, alive
    // for each call; the destination is finalised before the data is read.
    unsafe {
        let data = Cf::owned(CFDataCreateMutable(std::ptr::null(), 0))?;
        let dest = Cf::owned(CGImageDestinationCreateWithData(
            data.ptr(),
            kind.ptr(),
            frames.len(),
            std::ptr::null(),
        ))?;
        let (dict_key, delay_key, loop_key) = match uti {
            "com.compuserve.gif" => (
                kCGImagePropertyGIFDictionary,
                kCGImagePropertyGIFDelayTime,
                kCGImagePropertyGIFLoopCount,
            ),
            "public.png" => (
                kCGImagePropertyPNGDictionary,
                kCGImagePropertyAPNGDelayTime,
                kCGImagePropertyAPNGLoopCount,
            ),
            "public.heics" => (
                kCGImagePropertyHEICSDictionary,
                kCGImagePropertyHEICSDelayTime,
                kCGImagePropertyHEICSLoopCount,
            ),
            _ => (std::ptr::null(), std::ptr::null(), std::ptr::null()),
        };
        if !dict_key.is_null() && frames.len() > 1 {
            let zero = number_i32(0)?;
            let inner = dictionary(&[(loop_key, zero.ptr())])?;
            let outer = dictionary(&[(dict_key, inner.ptr())])?;
            CGImageDestinationSetProperties(dest.ptr(), outer.ptr());
        }
        for (rgba, delay) in frames {
            let image = image_from_rgba(size, rgba)?;
            let props = if dict_key.is_null() {
                None
            } else {
                let d = number_f64(*delay)?;
                let inner = dictionary(&[(delay_key, d.ptr())])?;
                Some(dictionary(&[(dict_key, inner.ptr())])?)
            };
            CGImageDestinationAddImage(
                dest.ptr(),
                image.ptr(),
                props.as_ref().map_or(std::ptr::null(), Cf::ptr),
            );
        }
        if !CGImageDestinationFinalize(dest.ptr()) {
            return None;
        }
        drop(dest);
        Some(data_bytes(data.ptr()))
    }
}

/// A PDF that looks like a short report (for review renders): on each
/// page a title band in its accent colour, lines of grey "text", and a
/// figure; made by CoreGraphics.
pub fn make_document_pdf(pages: &[[f64; 3]]) -> Option<Vec<u8>> {
    let (w, h) = (612.0, 792.0);
    // SAFETY: as in `make_pdf`.
    unsafe {
        let data = Cf::owned(CFDataCreateMutable(std::ptr::null(), 0))?;
        let consumer = Cf::owned(CGDataConsumerCreateWithCFData(data.ptr()))?;
        let media = CGRect::new(0.0, 0.0, w, h);
        let ctx = Cf::owned(CGPDFContextCreate(consumer.ptr(), &media, std::ptr::null()))?;
        for (n, [r, g, b]) in pages.iter().enumerate() {
            CGContextBeginPage(ctx.ptr(), &media);
            let fill = |x: f64, y: f64, rw: f64, rh: f64, c: [f64; 3]| {
                CGContextSetRGBFillColor(ctx.ptr(), c[0], c[1], c[2], 1.0);
                CGContextFillRect(ctx.ptr(), CGRect::new(x, y, rw, rh));
            };
            fill(0.0, h - 120.0, w, 120.0, [*r, *g, *b]);
            fill(56.0, h - 78.0, 300.0, 22.0, [1.0, 1.0, 1.0]);
            fill(56.0, h - 100.0, 180.0, 10.0, [0.92, 0.94, 0.97]);
            let mut y = h - 170.0;
            for line in 0..30usize {
                if line == 9 {
                    // A figure with a caption.
                    fill(
                        56.0,
                        y - 180.0,
                        w - 112.0,
                        180.0,
                        [r * 0.35 + 0.62, g * 0.35 + 0.62, b * 0.35 + 0.62],
                    );
                    fill(90.0, y - 150.0, 120.0, 110.0, [*r, *g, *b]);
                    fill(240.0, y - 120.0, 140.0, 80.0, [r * 0.6, g * 0.6, b * 0.6]);
                    y -= 210.0;
                }
                if y < 70.0 {
                    break;
                }
                let len = 380.0 + ((line * 37 + n * 11) % 120) as f64;
                let len = if line % 7 == 6 { len * 0.45 } else { len };
                fill(56.0, y, len, 7.0, [0.55, 0.58, 0.63]);
                y -= 17.0;
            }
            fill(w / 2.0 - 8.0, 30.0, 16.0, 7.0, [0.7, 0.72, 0.76]);
            CGContextEndPage(ctx.ptr());
        }
        CGPDFContextClose(ctx.ptr());
        drop(ctx);
        drop(consumer);
        Some(data_bytes(data.ptr()))
    }
}

/// A PDF of pages of these sizes (points), each filled with its colour
/// (straight RGB, 0–1) inside a margin, made by CoreGraphics; with a
/// password, encrypted so it opens only with it.
pub fn make_pdf(pages: &[([f64; 2], [f64; 3])], password: Option<&str>) -> Option<Vec<u8>> {
    // SAFETY: owned guards throughout; the context is closed and released
    // before the data is read.
    unsafe {
        let data = Cf::owned(CFDataCreateMutable(std::ptr::null(), 0))?;
        let consumer = Cf::owned(CGDataConsumerCreateWithCFData(data.ptr()))?;
        let (pw, aux) = match password {
            Some(p) => {
                let s = cf_string(p)?;
                let aux = dictionary(&[
                    (kCGPDFContextUserPassword, s.ptr()),
                    (kCGPDFContextOwnerPassword, s.ptr()),
                ])?;
                (Some(s), Some(aux))
            }
            None => (None, None),
        };
        let first = pages.first().map_or([612.0, 792.0], |p| p.0);
        let media = CGRect::new(0.0, 0.0, first[0], first[1]);
        let ctx = Cf::owned(CGPDFContextCreate(
            consumer.ptr(),
            &media,
            aux.as_ref().map_or(std::ptr::null(), Cf::ptr),
        ))?;
        for ([w, h], [r, g, b]) in pages {
            let rect = CGRect::new(0.0, 0.0, *w, *h);
            CGContextBeginPage(ctx.ptr(), &rect);
            CGContextSetRGBFillColor(ctx.ptr(), *r, *g, *b, 1.0);
            CGContextFillRect(ctx.ptr(), CGRect::new(20.0, 20.0, w - 40.0, h - 40.0));
            CGContextEndPage(ctx.ptr());
        }
        CGPDFContextClose(ctx.ptr());
        drop(ctx);
        drop(consumer);
        drop((pw, aux));
        Some(data_bytes(data.ptr()))
    }
}
