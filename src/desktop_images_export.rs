//! Pictures in exported pages: local ones inline (as data up to 2 MiB,
//! else a `file://` address), remote ones as plain links that nothing
//! loads, other files as links, `![[note]]` embeds as marked references.
use super::*;
use pulldown_cmark::{CowStr, Event, LinkType, Tag, TagEnd};

/// Pictures up to this size are embedded; larger ones are linked.
pub(super) const EMBED_BYTES: u64 = 2 * 1024 * 1024;
/// Embedded bytes in one page, at most.
const EMBED_TOTAL: u64 = 48 * 1024 * 1024;

fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}
pub(super) fn base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = (u32::from(chunk[0]) << 16)
            | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
            | u32::from(*chunk.get(2).unwrap_or(&0));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(TABLE[(n >> (18 - 6 * i)) as usize & 63] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}
fn mime(path: &str) -> &'static str {
    match extension(path).as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "tif" | "tiff" => "image/tiff",
        "heic" | "heif" => "image/heic",
        _ => "application/octet-stream",
    }
}

/// What an exported page needs to find a note's pictures.
#[derive(Default)]
pub(in crate::desktop) struct ExportImages {
    root: Option<PathBuf>,
    note: Option<String>,
    index: Arc<FileIndex>,
    embedded: std::cell::Cell<u64>,
}
impl ExportImages {
    /// For the note at `note` (a relative path) in the open notebook.
    pub(in crate::desktop) fn for_note(ctx: &egui::Context, note: Option<&str>) -> Self {
        let shared = library(ctx);
        let lib = lock(&shared);
        Self {
            root: lib.root().map(Path::to_path_buf),
            note: note.map(str::to_owned),
            index: lib.index(),
            embedded: Default::default(),
        }
    }
    #[cfg(test)]
    pub(super) fn at(root: &Path, note: &str, index: FileIndex) -> Self {
        Self {
            root: Some(root.to_path_buf()),
            note: Some(note.to_owned()),
            index: Arc::new(index),
            embedded: Default::default(),
        }
    }
    /// Replace each image in the page's events with finished markup: local
    /// pictures inline (as data up to 2 MiB, else a `file://` address),
    /// remote pictures as plain links (never loaded), other files as links,
    /// and `![[note]]` embeds as marked note references.
    pub(in crate::desktop) fn events<'a, I>(
        &'a self,
        events: I,
    ) -> impl Iterator<Item = Event<'a>> + 'a
    where
        I: Iterator<Item = Event<'a>> + 'a,
    {
        ImagePass {
            inner: events,
            images: self,
        }
    }
    fn markup(&self, image: &ImageRef) -> String {
        let alt = html_escape(&image.alt);
        if image.is_remote() {
            return match image.web_address() {
                Some(url) => format!(
                    "<a class=\"image-link\" href=\"{}\">{}</a>",
                    html_escape(url),
                    html_escape(&image.label())
                ),
                None => format!("<span class=\"image-missing\">{alt}</span>"),
            };
        }
        if image.wiki && !is_embedded_file(&image.target) {
            return format!(
                "<a class=\"note\" title=\"{}\">{}</a>",
                html_escape(&image.target),
                html_escape(&image.target)
            );
        }
        let Some(root) = &self.root else {
            return format!("<span class=\"image-missing\">{alt}</span>");
        };
        let found = resolve(image, self.note.as_deref(), &self.index, &mut |p| {
            probe_disk(root, p)
        });
        let Found::File(rel) = found else {
            return format!(
                "<span class=\"image-missing\">{alt} (picture not found: {})</span>",
                html_escape(&image.target)
            );
        };
        let path = root.join(&rel);
        if !is_picture(&rel) {
            return format!(
                "<a href=\"{}\">{}</a>",
                html_escape(&file_url(&path)),
                html_escape(image.name())
            );
        }
        let width = image
            .width
            .map(|w| format!(" width=\"{w}\""))
            .unwrap_or_default();
        let size = std::fs::metadata(&path)
            .map(|m| m.len())
            .unwrap_or(u64::MAX);
        let room = EMBED_TOTAL.saturating_sub(self.embedded.get());
        let mut bytes = Vec::new();
        let inline = size <= EMBED_BYTES
            && size <= room
            && std::fs::File::open(&path)
                .and_then(|f| f.take(EMBED_BYTES + 1).read_to_end(&mut bytes))
                .is_ok()
            && bytes.len() as u64 <= EMBED_BYTES;
        let source = if inline {
            self.embedded.set(self.embedded.get() + bytes.len() as u64);
            format!("data:{};base64,{}", mime(&rel), base64(&bytes))
        } else {
            html_escape(&file_url(&path))
        };
        format!("<img src=\"{source}\" alt=\"{alt}\"{width}>")
    }
}
struct ImagePass<'i, I> {
    inner: I,
    images: &'i ExportImages,
}
impl<'a, I: Iterator<Item = Event<'a>>> Iterator for ImagePass<'_, I> {
    type Item = Event<'a>;
    fn next(&mut self) -> Option<Event<'a>> {
        let (link_type, dest_url) = match self.inner.next()? {
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                ..
            }) => (link_type, dest_url),
            other => return Some(other),
        };
        let wiki = matches!(link_type, LinkType::WikiLink { .. });
        let mut image = ImageRef::new(crate::graph::link_destination(link_type, &dest_url), wiki);
        let mut depth = 1usize;
        for event in self.inner.by_ref() {
            match event {
                Event::Start(Tag::Image { .. }) => depth += 1,
                Event::End(TagEnd::Image) => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                Event::Text(t) | Event::Code(t) => image.alt.push_str(&t),
                Event::SoftBreak | Event::HardBreak => image.alt.push(' '),
                _ => {}
            }
        }
        Some(Event::Html(CowStr::from(
            self.images.markup(&image.finish()),
        )))
    }
}
