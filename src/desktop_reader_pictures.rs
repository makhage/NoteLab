//! Pictures in the Read view: the span a picture becomes when parsed, and
//! paragraphs that mix text and pictures (images slice).
use super::*;
use crate::desktop::images::{self, ImageRef};

/// A picture's span: drawn in place, read as `[Image: alt]` in previews. A
/// remote picture is only a link to it, never fetched.
pub(super) fn picture_span(image: ImageRef, link: Option<ReadLink>) -> Inline {
    let text = image.label();
    if image.is_remote() {
        let link = link.or_else(|| {
            image.web_address().map(|url| ReadLink {
                destination: url.to_owned(),
                wiki: false,
            })
        });
        return Inline {
            text,
            link,
            ..Inline::default()
        };
    }
    Inline {
        text,
        link,
        image: Some(Box::new(image)),
        ..Inline::default()
    }
}

/// A paragraph with pictures: each run of text as usual, each picture on
/// its own line at its size; a linked picture follows its link.
pub(super) fn draw_pictures(
    ui: &mut egui::Ui,
    spans: &[Inline],
    size: f32,
    bold: bool,
    align: egui::Align,
    math: bool,
) -> Option<ReadLink> {
    let mut clicked = None;
    let run = |ui: &mut egui::Ui, text: &[Inline], clicked: &mut Option<ReadLink>| {
        if text.iter().any(|s| !s.text.trim().is_empty()) {
            if let Some(link) = draw_inlines(ui, text, size, bold, align, math) {
                *clicked = Some(link);
            }
        }
    };
    let mut start = 0;
    for (i, span) in spans.iter().enumerate() {
        let Some(image) = &span.image else {
            continue;
        };
        run(ui, &spans[start..i], &mut clicked);
        start = i + 1;
        let response = images::show(ui, image);
        if let Some(link) = span.link.as_ref().filter(|_| response.clicked()) {
            if link.is_external() {
                ui.ctx().open_url(egui::OpenUrl::new_tab(&link.destination));
            } else {
                clicked = Some(link.clone());
            }
        }
    }
    run(ui, &spans[start..], &mut clicked);
    clicked
}
