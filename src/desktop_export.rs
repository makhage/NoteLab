//! Export a note as one standalone HTML page: readable typography, a
//! properties table for front matter, math as MathML, links to other notes
//! kept as marked text (they have no page to go to), and print styles, so
//! a browser's Print gives a clean PDF.
use super::*;
use pulldown_cmark::{html, CowStr, Event, LinkType, Options, Parser, Tag, TagEnd};

fn escape(text: &str) -> String {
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

const STYLE: &str = "
:root { color-scheme: light; }
body { font: 17px/1.6 -apple-system, BlinkMacSystemFont, 'Helvetica Neue', Arial, sans-serif;
  color: #1a2a3f; background: #fbfcfe; max-width: 42rem; margin: 3rem auto; padding: 0 1.25rem; }
h1, h2, h3, h4 { line-height: 1.25; margin: 1.6em 0 0.5em; }
h1 { font-size: 2em; margin-top: 0; }
a.note { color: #3355cc; text-decoration: none; border-bottom: 1px dotted #3355cc; }
a[href] { color: #3355cc; }
code { font: 0.9em Menlo, monospace; background: #eef1f6; padding: 0.1em 0.3em; border-radius: 4px; }
pre { background: #eef1f6; padding: 0.9em 1em; border-radius: 6px; overflow-x: auto; }
pre code { background: none; padding: 0; }
blockquote { margin: 1em 0; padding: 0.2em 1em; border-left: 3px solid #b8c2d3; color: #46566c; }
blockquote.markdown-alert-tip, blockquote.markdown-alert-important { border-color: #1a7f4b; background: #eef7f1; }
blockquote.markdown-alert-warning, blockquote.markdown-alert-caution { border-color: #a86200; background: #faf3e8; }
blockquote.markdown-alert-note { border-color: #3355cc; background: #eef1fb; }
table { border-collapse: collapse; margin: 1em 0; }
th, td { border: 1px solid #d5dbe5; padding: 0.35em 0.7em; text-align: left; }
table.properties { font-size: 0.9em; background: #eef1f6; border-radius: 6px; }
table.properties td, table.properties th { border: none; }
table.properties th { color: #5a6a80; font-weight: normal; }
math { font-family: 'STIX Two Math', 'Latin Modern Math', 'Cambria Math', math; font-size: 1.05em; }
math[display=\"block\"] { margin: 0.8em 0; overflow-x: auto; overflow-y: hidden; }
hr { border: none; border-top: 1px solid #d5dbe5; margin: 2em 0; }
img { max-width: 100%; height: auto; border-radius: 4px; }
.image-missing { color: #a3303a; font-size: 0.9em; }
footer { margin-top: 3em; font-size: 0.8em; color: #7a8698; }
@media print {
  body { background: white; margin: 0; max-width: none; }
  a.note { border: none; color: inherit; }
  pre, blockquote, table { break-inside: avoid; }
}
";

/// The note as a standalone HTML document, reading no files: pictures are
/// left as their descriptions.
#[cfg_attr(not(test), allow(dead_code))]
pub(super) fn note_html(title: &str, text: &str) -> String {
    note_html_with(title, text, &super::images::ExportImages::default())
}

/// The note as a page, its local pictures included (images slice).
pub(super) fn note_html_with(
    title: &str,
    text: &str,
    images: &super::images::ExportImages,
) -> String {
    let (properties, body) = match crate::tags::front_matter(text) {
        Some((yaml, end)) => (super::reader::properties(yaml), &text[end..]),
        None => (Vec::new(), text),
    };
    // Render slice: comments hidden, inline footnotes numbered.
    let body = super::render::export_source(body);
    // Toolbar slice: aligned paragraphs keep their Markdown.
    let body = super::html_style::export_aligned(&body);
    let body: &str = &body;
    let options = Options::ENABLE_WIKILINKS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_TABLES
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_MATH
        | Options::ENABLE_GFM;
    // Links to other notes have no page here: keep them as marked text.
    let mut in_note_link = 0usize;
    // Render slice: code coloured, diagrams as SVG, raw HTML made safe.
    let events =
        super::render::export_events(Parser::new_ext(body, options)).map(|event| match event {
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                ..
            }) if matches!(link_type, LinkType::WikiLink { .. })
                || !dest_url.contains("://") && !dest_url.starts_with("mailto:") =>
            {
                in_note_link += 1;
                Event::Html(CowStr::from(format!(
                    "<a class=\"note\" title=\"{}\">",
                    escape(&dest_url)
                )))
            }
            Event::End(TagEnd::Link) if in_note_link > 0 => {
                in_note_link -= 1;
                Event::Html(CowStr::from("</a>"))
            }
            // Math slice: MathML from the same tree the Read view typesets.
            Event::InlineMath(tex) => Event::Html(CowStr::from(super::math::mathml(&tex, false))),
            Event::DisplayMath(tex) => Event::Html(CowStr::from(super::math::mathml(&tex, true))),
            // Editing slice: highlights, coloured or not, as this exporter writes them.
            Event::InlineHtml(raw) if super::highlight::open_tag(&raw).is_some() => Event::Html(
                CowStr::from(match super::highlight::open_tag(&raw).flatten() {
                    Some(color) => format!("<mark class=\"hl-{}\">", color.name()),
                    // Toolbar slice: `<mark style="background: …">`.
                    None => super::html_style::raw_mark_ground(&raw).map_or_else(
                        || "<mark>".to_owned(),
                        |g| format!("<mark style=\"background: {}\">", super::html_style::hex(g)),
                    ),
                }),
            ),
            Event::InlineHtml(raw) if super::highlight::is_close(&raw) => {
                Event::Html(CowStr::from("</mark>"))
            }
            // Raw HTML from the note was made safe above (render slice).
            other => other,
        });
    // Pictures become finished markup; remote ones stay links (images slice).
    let events = images.events(events);
    let mut content = String::with_capacity(body.len() * 2);
    html::push_html(&mut content, events);
    let mut out = String::with_capacity(content.len() + STYLE.len() + 512);
    out.push_str("<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n");
    out.push_str("<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n");
    // Editing slice: the six highlight colours.
    let marks: String = super::highlight::COLORS
        .iter()
        .map(|c| format!("mark.hl-{} {{ background: {}; }}\n", c.name(), c.css()))
        .collect();
    out.push_str(&format!(
        "<title>{}</title>\n<style>{STYLE}mark {{ background: #ffeca8; padding: 0 0.1em; }}\n{marks}{}</style>\n</head>\n<body>\n",
        escape(title),
        super::syntax::CSS
    ));
    if !properties.is_empty() {
        out.push_str("<table class=\"properties\">\n");
        for (key, value) in &properties {
            out.push_str(&format!(
                "<tr><th>{}</th><td>{}</td></tr>\n",
                escape(key),
                escape(value)
            ));
        }
        out.push_str("</table>\n");
    }
    out.push_str(&content);
    out.push_str("<footer>Exported from Note Lab.</footer>\n</body>\n</html>\n");
    out
}

impl NoteLabApp {
    /// Ask where to save, then write the current note as HTML. With
    /// `print`, open the page afterwards so the browser can print a PDF.
    pub(super) fn export_note(&mut self, ctx: &egui::Context, print: bool) {
        let Some(b) = self.current.as_ref().and_then(|id| self.buffers.get(id)) else {
            return;
        };
        let (title, text) = (b.title.clone(), b.text.clone());
        let name: String = title
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':') {
                    '-'
                } else {
                    c
                }
            })
            .collect();
        let Some(path) = rfd::FileDialog::new()
            .set_title(if print {
                "Export for printing"
            } else {
                "Export as HTML"
            })
            .set_file_name(format!("{name}.html"))
            .add_filter("Web page", &["html"])
            .save_file()
        else {
            return;
        };
        self.write_export(ctx, &path, &title, &text, print);
    }

    pub(super) fn write_export(
        &mut self,
        ctx: &egui::Context,
        path: &std::path::Path,
        title: &str,
        text: &str,
        print: bool,
    ) {
        let note = self.current.as_ref().and_then(|id| self.buffers.get(id));
        let images = super::images::ExportImages::for_note(ctx, note.map(|b| b.path.as_str()));
        match std::fs::write(path, note_html_with(title, text, &images)) {
            Ok(()) => {
                self.notice = Some(format!(
                    "Exported to {}.{}",
                    path.display(),
                    if print {
                        " Use Print in the browser to save a PDF."
                    } else {
                        ""
                    }
                ));
                if print {
                    ctx.open_url(egui::OpenUrl::new_tab(format!("file://{}", path.display())));
                }
            }
            Err(e) => self.notice = Some(format!("Could not export: {e}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::note_html;

    #[test]
    fn coloured_highlights_export_as_marks_and_other_html_stays_text() {
        // Render slice: `<b>` is in the safe subset; tags outside it stay text.
        let html = note_html(
            "t",
            "Say <mark class=\"red\">hot</mark>, <mark>plain</mark>, <b>bold</b> and <blink>no</blink>.\n",
        );
        assert!(html.contains("<mark class=\"hl-red\">hot</mark>"), "{html}");
        assert!(html.contains("<mark>plain</mark>"));
        assert!(html.contains("<b>bold</b>"), "{html}");
        assert!(html.contains("&lt;blink&gt;"), "{html}");
        assert!(html.contains("mark.hl-red { background: #ffc4c4; }"));
        assert!(html.contains("mark.hl-purple"));
    }

    #[test]
    fn export_is_a_standalone_page_with_safe_text() {
        let text = "---\nstatus: <draft>\n---\n# Plan & <goals>\n\nSee [[Other note|the other]] and [site](https://example.org).\n\nMath $x^2$ here.\n\n- [x] done\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        let html = note_html("Plan & <goals>", text);
        assert!(html.starts_with("<!doctype html>"));
        assert!(html.contains("<title>Plan &amp; &lt;goals&gt;</title>"));
        assert!(html.contains("<th>status</th><td>&lt;draft&gt;</td>"));
        assert!(html.contains("<h1>Plan &amp; &lt;goals&gt;</h1>"));
        assert!(html.contains("<a class=\"note\" title=\"Other note\">the other</a>"));
        assert!(html.contains("<a href=\"https://example.org\">site</a>"));
        assert!(html.contains("<math xmlns=\"http://www.w3.org/1998/Math/MathML\"><semantics><mrow><msup><mi>x</mi><mn>2</mn></msup></mrow><annotation encoding=\"application/x-tex\">x^2</annotation></semantics></math>"));
        assert!(html.contains("<table>") && html.contains("checkbox"));
        // Front matter is not repeated as Markdown; raw HTML is text.
        assert!(!html.contains("<hr"));
        let raw = note_html(
            "x",
            "Hi <script>alert(1)</script>\n\n<div onclick=x>block</div>\n",
        );
        assert!(!raw.contains("<script>") && !raw.contains("<div onclick"));
        assert!(raw.contains("&lt;script&gt;"));
    }
}
