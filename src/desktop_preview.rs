//! Page preview: resting the pointer on a note link in Read view shows the
//! linked note's title, path and opening text (or the linked section) in a
//! card beside the link, after a short delay. Read-only: nothing is opened.
use super::*;

/// How long the pointer rests on a link before its preview shows.
const DELAY: f64 = 0.35;
const EXCERPT_CHARS: usize = 560;

#[derive(Clone)]
struct Hover {
    link: reader::ReadLink,
    rect: egui::Rect,
    pass: u64,
    since: f64,
}

fn key() -> egui::Id {
    egui::Id::new("read_link_hover")
}

/// Record that the pointer is on `link` (called while drawing the link).
pub(super) fn note_hover(response: &egui::Response, link: &reader::ReadLink) {
    if !response.hovered() {
        return;
    }
    record(&response.ctx, link, response.rect);
}

/// In the Write view, with Command held over a saved link: record it for
/// its preview. The link is found through the note's own link spans, so it
/// is exactly what the graph resolves.
pub(super) fn editor_hover(
    ctx: &egui::Context,
    snapshot: &Snapshot,
    note: &str,
    clean: bool,
    out: &egui::text_edit::TextEditOutput,
) {
    if !clean || !out.response.hovered() || !ctx.input(|i| i.modifiers.command) {
        return;
    }
    let Some(pointer) = ctx.pointer_hover_pos() else {
        return;
    };
    let cursor = out.galley.cursor_from_pos(pointer - out.galley_pos);
    let text = out.galley.job.text.as_str();
    let byte = text
        .char_indices()
        .nth(cursor.ccursor.index)
        .map_or(text.len(), |(b, _)| b);
    let Some(link) = snapshot.neighbors(note, false).ok().and_then(|links| {
        links
            .into_iter()
            .find(|c| c.byte_start <= byte && byte < c.byte_end)
            .cloned()
    }) else {
        return;
    };
    let read = reader::ReadLink {
        destination: link.target_text.replace('%', "%25"),
        wiki: link.provenance == "explicit_wikilink",
    };
    let at = egui::Rect::from_center_size(pointer, Vec2::new(2.0, 20.0));
    record(ctx, &read, at);
}

fn record(ctx: &egui::Context, link: &reader::ReadLink, rect: egui::Rect) {
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    let prior: Option<Hover> = ctx.data(|d| d.get_temp(key()));
    let since = prior
        .filter(|h| h.link == *link && h.pass + 1 >= pass)
        .map_or(now, |h| h.since);
    ctx.data_mut(|d| {
        d.insert_temp(
            key(),
            Hover {
                link: link.clone(),
                rect,
                pass,
                since,
            },
        )
    });
}

/// Panes slice: the link hovered on this pass inside `area` (a preview
/// card's link), taken so the Read view's own card does not show it.
pub(super) fn take_hover_in(
    ctx: &egui::Context,
    area: egui::Rect,
) -> Option<(reader::ReadLink, egui::Rect)> {
    let hover: Hover = ctx.data(|d| d.get_temp(key()))?;
    if hover.pass != ctx.cumulative_pass_nr() || !area.contains(hover.rect.center()) {
        return None;
    }
    ctx.data_mut(|d| d.remove::<Hover>(key()));
    Some((hover.link, hover.rect))
}

/// The preview text of a note: from the linked heading when there is one,
/// else after its title heading; Markdown markers at line starts removed.
#[cfg(test)]
pub(super) fn excerpt(text: &str, fragment: Option<&str>) -> String {
    excerpt_of(text, fragment, EXCERPT_CHARS)
}

/// `excerpt` with a length limit (embeds show more than hover previews).
pub(super) fn excerpt_of(text: &str, fragment: Option<&str>, max_chars: usize) -> String {
    // Links slice: a block shows only itself.
    if let Some(id) = fragment.and_then(|f| f.strip_prefix('^')) {
        return match crate::block_refs::block_text(text, id) {
            Some(block) => reader::preview_text(block, max_chars),
            None => "This block is not in the note any more.".to_owned(),
        };
    }
    let lines: Vec<&str> = text.lines().collect();
    let slug = |s: &str| {
        s.trim_start_matches('#')
            .trim()
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                c if c.is_alphanumeric() => Some(c),
                ' ' | '-' => Some('-'),
                _ => None,
            })
            .collect::<String>()
    };
    let start = fragment
        .filter(|f| !f.is_empty())
        .and_then(|f| {
            let want = slug(f);
            lines
                .iter()
                .position(|l| l.starts_with('#') && slug(l) == want)
        })
        .or_else(|| {
            lines
                .iter()
                .position(|l| l.starts_with("# "))
                .map(|i| i + 1)
        })
        .unwrap_or(0);
    // Start at a line boundary and let the reader turn Markdown into prose.
    let offset: usize = lines[..start.min(lines.len())]
        .iter()
        .map(|l| l.len() + 1)
        .sum::<usize>()
        .min(text.len());
    let mut offset = offset;
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    reader::preview_text(&text[offset..], max_chars)
}

/// What a click in an embed opens.
pub(super) enum EmbedOpen {
    /// The embed's own link (its title).
    Link(reader::ReadLink),
    /// A note linked from inside the embedded note.
    Note(String),
}

/// The part of `text` an embed shows: the section under the heading whose
/// anchor is `fragment` (up to the next heading at its level or above),
/// or the whole note.
pub(super) fn embed_section<'a>(text: &'a str, fragment: Option<&str>) -> &'a str {
    let Some(fragment) = fragment else {
        return text;
    };
    // Links slice: `#^name` embeds only that block (nothing when it is gone).
    if let Some(id) = fragment.strip_prefix('^') {
        return crate::block_refs::block_text(text, id).unwrap_or("");
    }
    let slug = |s: &str| -> String {
        s.trim_start_matches('#')
            .trim()
            .to_lowercase()
            .chars()
            .filter_map(|c| match c {
                c if c.is_alphanumeric() => Some(c),
                ' ' | '-' => Some('-'),
                _ => None,
            })
            .collect()
    };
    let want = slug(fragment);
    let level = |l: &str| l.bytes().take_while(|b| *b == b'#').count();
    let mut at = 0;
    let mut start: Option<(usize, usize)> = None;
    for line in text.split_inclusive('\n') {
        let heading = level(line);
        let is_heading = (1..=6).contains(&heading) && line.as_bytes().get(heading) == Some(&b' ');
        match start {
            None if is_heading && slug(line) == want => start = Some((at, heading)),
            Some((s, l)) if is_heading && heading <= l => return &text[s..at],
            _ => {}
        }
        at += line.len();
    }
    start.map_or(text, |(s, _)| &text[s..])
}

impl NoteLabApp {
    /// What a link from the current note shows: (title, path › section,
    /// opening prose up to `max_chars`). Unresolved and ambiguous links
    /// explain themselves instead.
    pub(super) fn linked_text(
        &self,
        link: &reader::ReadLink,
        max_chars: usize,
    ) -> (String, String, String) {
        let (Some(s), Some(current)) = (self.snapshot.as_ref(), self.current.as_deref()) else {
            return Default::default();
        };
        let target = crate::graph::decode_destination(&link.destination);
        let connection = target.as_ref().and_then(|target| {
            s.neighbors(current, false)
                .ok()?
                .into_iter()
                .find(|c| c.target_text == *target && c.provenance == link.provenance())
        });
        // mm-polish: a diagram's `internal-link` node names a note without
        // being a link in the note's text.
        if connection.is_none() && link.wiki {
            if let Some(note) = self
                .note_named(&link.destination)
                .and_then(|id| s.note(&id).ok())
            {
                let text = self
                    .buffers
                    .get(&note.id)
                    .map_or(note.text.as_str(), |b| b.text.as_str());
                return (
                    note.title.clone(),
                    note.path.clone(),
                    excerpt_of(text, None, max_chars),
                );
            }
        }
        match connection
            .filter(|c| c.resolution == "resolved")
            .and_then(|c| Some((c, s.note(c.target_id.as_deref()?).ok()?)))
        {
            Some((c, note)) => {
                // An open note shows its current writing.
                let text = self
                    .buffers
                    .get(&note.id)
                    .map_or(note.text.as_str(), |b| b.text.as_str());
                (
                    note.title.clone(),
                    match &c.fragment {
                        Some(f) if !f.is_empty() => format!("{} › {f}", note.path),
                        _ => note.path.clone(),
                    },
                    excerpt_of(text, c.fragment.as_deref(), max_chars),
                )
            }
            None => (
                target.unwrap_or_default(),
                String::new(),
                if connection.is_some_and(|c| c.resolution == "ambiguous") {
                    "More than one note matches this link.".to_owned()
                } else {
                    "No note matches this link yet.".to_owned()
                },
            ),
        }
    }

    /// The note a link from `current` reaches, with its fragment.
    fn link_target(
        &self,
        link: &reader::ReadLink,
        current: &str,
    ) -> Option<(Note, Option<String>)> {
        let s = self.snapshot.as_ref()?;
        let target = crate::graph::decode_destination(&link.destination)?;
        let c = s.neighbors(current, false).ok()?.into_iter().find(|c| {
            c.target_text == target
                && c.provenance == link.provenance()
                && c.resolution == "resolved"
        })?;
        let note = s.note(c.target_id.as_deref()?).ok()?.clone();
        Some((note, c.fragment.clone().filter(|f| !f.is_empty())))
    }

    /// An embedded note (`![[note]]` alone in a paragraph) drawn in place:
    /// its own headings, lists, quotes and callouts (or just the linked
    /// section), in a card whose title opens it. Links inside it are
    /// followed from the embedded note. Embeds inside it stay links.
    pub(super) fn embed_card(
        &self,
        ui: &mut egui::Ui,
        link: &reader::ReadLink,
    ) -> Option<EmbedOpen> {
        let current = self.current.clone().unwrap_or_default();
        self.embed_card_in(ui, link, &current)
    }

    /// Preview slice: `embed_card` for a link written in note `from` (the
    /// Write view's widgets, in any pane).
    pub(super) fn embed_card_in(
        &self,
        ui: &mut egui::Ui,
        link: &reader::ReadLink,
        from: &str,
    ) -> Option<EmbedOpen> {
        const MAX_BLOCKS: usize = 40;
        let Some((note, fragment)) = self.link_target(link, from) else {
            let (title, _, body) = self.linked_text(link, 200);
            ui.label(
                RichText::new(format!("{title}: {body}"))
                    .size(14.0)
                    .color(muted()),
            );
            ui.add_space(8.0);
            return None;
        };
        let text = self
            .buffers
            .get(&note.id)
            .map_or(note.text.to_string(), |b| b.text.to_string());
        let section = embed_section(&text, fragment.as_deref());
        // Render slice: where the section starts, for its task boxes.
        let base = (section.as_ptr() as usize)
            .checked_sub(text.as_ptr() as usize)
            .filter(|&o| o + section.len() <= text.len())
            .unwrap_or(0);
        let hash = crate::revision(section);
        let cache = egui::Id::new(("embed_blocks", &note.id, &fragment));
        type Cached = (String, std::sync::Arc<Vec<reader::ReadBlock>>);
        let blocks = match ui.ctx().data(|d| d.get_temp::<Cached>(cache)) {
            Some((h, b)) if h == hash => b,
            _ => {
                let b = std::sync::Arc::new(reader::read_blocks(section));
                ui.ctx()
                    .data_mut(|d| d.insert_temp(cache, (hash, b.clone())));
                b
            }
        };
        let mut open = None;
        let response = egui::Frame::NONE
            .fill(theme::surface())
            .stroke(egui::Stroke::new(1.0, theme::rule()))
            .corner_radius(8)
            .inner_margin(egui::Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width().max(1.0));
                ui.horizontal(|ui| {
                    let title =
                        ui.link(RichText::new(&note.title).size(15.5).strong().color(blue()));
                    note_hover(&title, link);
                    if title.clicked() {
                        open = Some(EmbedOpen::Link(link.clone()));
                    }
                    let path = match &fragment {
                        Some(f) => format!("{} › {f}", note.path),
                        None => note.path.clone(),
                    };
                    ui.add(
                        egui::Label::new(RichText::new(path).size(11.5).color(muted())).truncate(),
                    );
                });
                ui.add_space(4.0);
                let mut navigation = reader::ReadNavigation::default();
                // Pictures resolve from the embedded note's folder (images slice).
                let _pictures = super::images::NoteScope::enter(&note.path);
                // Render slice: task boxes here switch in the embedded note.
                let _tasks = super::render::TaskScope::enter(&note.id, base);
                let skip_title = fragment.is_none() && blocks.first().is_some_and(|b| b.is_title());
                let shown = blocks.iter().skip(usize::from(skip_title)).take(MAX_BLOCKS);
                for (i, block) in shown.enumerate() {
                    let clicked = ui
                        .push_id(("embed_block", &note.id, i), |ui| {
                            reader::draw_read_block(ui, block, &mut navigation)
                        })
                        .inner;
                    if let Some(inner) = clicked {
                        // A link in the embedded note, resolved from that note.
                        let target = crate::graph::decode_destination(&inner.destination);
                        let found = target.and_then(|t| {
                            self.snapshot
                                .as_ref()?
                                .neighbors(&note.id, false)
                                .ok()?
                                .into_iter()
                                .find(|c| {
                                    c.target_text == t
                                        && c.provenance == inner.provenance()
                                        && c.resolution == "resolved"
                                })
                        });
                        if let Some(id) = found.and_then(|c| c.target_id.clone()) {
                            open = Some(EmbedOpen::Note(id));
                        }
                    }
                }
                if blocks.len() > MAX_BLOCKS + usize::from(skip_title) {
                    chrome::note(ui, "More in the note.");
                }
                // Links slice: a block link whose block is gone.
                if blocks.is_empty() && fragment.as_deref().is_some_and(|f| f.starts_with('^')) {
                    chrome::note(ui, "This block is not in the note any more.");
                }
            })
            .response;
        ui.painter().line_segment(
            [
                response.rect.left_top() + Vec2::new(1.5, 6.0),
                response.rect.left_bottom() + Vec2::new(1.5, -6.0),
            ],
            egui::Stroke::new(3.0, theme::rule_strong()),
        );
        ui.add_space(12.0);
        open
    }

    /// Draw the preview for the link the pointer rests on, if any.
    pub(super) fn link_preview(&mut self, ctx: &egui::Context) {
        let Some(hover) = ctx.data(|d| d.get_temp::<Hover>(key())) else {
            return;
        };
        // Shell slice: page preview is an optional feature.
        if !super::shell_view::feature(ctx, "page_preview") {
            return;
        }
        // Only a link hovered on this very pass is still under the pointer.
        if hover.pass + 1 < ctx.cumulative_pass_nr() || self.mode == Mode::Map {
            ctx.data_mut(|d| d.remove::<Hover>(key()));
            return;
        }
        let waited = ctx.input(|i| i.time) - hover.since;
        if waited < DELAY {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(DELAY - waited));
            return;
        }
        if self.snapshot.is_none() || self.current.is_none() {
            return;
        }
        let (title, path, body) = self.linked_text(&hover.link, EXCERPT_CHARS);
        let width = 340.0_f32.min(ctx.screen_rect().width() - 32.0);
        let mut at = hover.rect.left_bottom() + Vec2::new(0.0, 6.0);
        at.x = at.x.min(ctx.screen_rect().right() - width - 16.0).max(16.0);
        if at.y + 220.0 > ctx.screen_rect().bottom() {
            at.y = hover.rect.top() - 226.0;
        }
        egui::Area::new(egui::Id::new("link_preview_card"))
            .order(egui::Order::Tooltip)
            .fixed_pos(at)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style())
                    .fill(theme::surface())
                    .stroke(egui::Stroke::new(1.0, theme::popup_border()))
                    .corner_radius(10)
                    .inner_margin(egui::Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(width - 28.0);
                        ui.label(RichText::new(&title).size(15.0).strong().color(ink()));
                        if !path.is_empty() {
                            ui.label(RichText::new(&path).size(11.5).color(muted()));
                        }
                        ui.add_space(6.0);
                        ui.add(
                            egui::Label::new(RichText::new(&body).size(13.0).color(ink())).wrap(),
                        );
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::excerpt;

    #[test]
    fn embedded_sections_end_at_the_next_heading_at_their_level() {
        let text =
            "# T\n\nIntro.\n\n## Plan\n\nSteps.\n\n### Detail\n\nMore.\n\n## Later\n\nNot this.\n";
        assert_eq!(
            super::embed_section(text, Some("plan")),
            "## Plan\n\nSteps.\n\n### Detail\n\nMore.\n\n"
        );
        assert_eq!(super::embed_section(text, Some("missing")), text);
        assert_eq!(super::embed_section(text, None), text);
        // Links slice: a block embed is only that block.
        let blocks = "# T\n\nFirst.\n\n- one ^item\n- two\n\nLast ^end\n";
        assert_eq!(super::embed_section(blocks, Some("^item")), "- one ^item");
        assert_eq!(super::embed_section(blocks, Some("^end")), "Last ^end");
        assert_eq!(super::embed_section(blocks, Some("^gone")), "");
        assert_eq!(super::excerpt_of(blocks, Some("^item"), 100), "• one");
    }

    #[test]
    fn excerpts_are_prose_without_the_title_code_or_link_syntax() {
        let text = "# Title\n\nFirst line with [a link](Other.md) and #tag.\n- item\n- [x] done\n\n## Part two\n\n> quoted\n```\ncode\n```\nend";
        assert_eq!(
            excerpt(text, None),
            "First line with a link and #tag.\n\n• item\n\n☑ done\n\nPart two\n\nquoted\n\nend"
        );
        assert_eq!(excerpt(text, Some("part-two")), "Part two\n\nquoted\n\nend");
        assert_eq!(excerpt("No heading here.", None), "No heading here.");
        let long = format!("# T\n\n{}", "word ".repeat(400));
        assert!(excerpt(&long, None).ends_with('…'));
    }
}
