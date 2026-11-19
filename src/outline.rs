//! On-demand structural navigation for long notes. No inferred headings or summaries.
use crate::{revision, Error, Note, Result};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use serde::Serialize;
use std::{collections::BTreeMap, ops::Range};

const MAX_HEADINGS: usize = 4096;

#[derive(Clone, Debug, Serialize)]
pub struct SourceRange {
    pub byte_start: usize,
    pub byte_end: usize,
    pub line_start: usize,
    pub line_end: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct Section {
    pub id: String,
    pub title: String,
    pub level: u8,
    pub parent_id: Option<String>,
    pub child_count: usize,
    /// Includes the heading and descendant sections, ending before the next peer/ancestor.
    pub range: SourceRange,
    pub heading_end: usize,
    /// Reading without children ends before the first child heading.
    pub own_byte_end: usize,
    pub source_words: usize,
}

#[derive(Clone, Debug, Serialize)]
pub struct NoteOutline {
    pub schema_version: u32,
    pub document: Section,
    pub sections: Vec<Section>,
}
impl NoteOutline {
    pub fn section(&self, id: &str) -> Result<&Section> {
        if self.document.id == id {
            return Ok(&self.document);
        }
        self.sections
            .iter()
            .find(|s| s.id == id)
            .ok_or_else(|| Error::Missing("Section does not exist in this note".into()))
    }
}

#[derive(Clone, Debug)]
pub struct SectionReadOptions {
    /// UTF-8 byte offset relative to this section; use next_offset from the previous page.
    pub offset: usize,
    pub include_children: bool,
    pub max_words: usize,
    pub max_text_bytes: usize,
}
impl Default for SectionReadOptions {
    fn default() -> Self {
        Self {
            offset: 0,
            include_children: true,
            max_words: 600,
            max_text_bytes: 12000,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct SectionPage {
    pub section: Section,
    pub include_children: bool,
    pub range: SourceRange,
    pub text: String,
    pub source_words: usize,
    pub source_bytes: usize,
    pub offset: usize,
    pub next_offset: Option<usize>,
}

struct Heading {
    level: u8,
    title: String,
    span: Range<usize>,
}

fn source_range(text: &str, newlines: &[usize], start: usize, end: usize) -> SourceRange {
    let content_end = start + text[start..end].trim_end_matches(['\r', '\n']).len();
    SourceRange {
        byte_start: start,
        byte_end: end,
        line_start: newlines.partition_point(|p| *p < start) + 1,
        line_end: newlines.partition_point(|p| *p < content_end) + 1,
    }
}

impl Note {
    pub fn outline(&self) -> Result<NoteOutline> {
        let mut headings = Vec::new();
        let mut current: Option<Heading> = None;
        let mut title_chars = 0;
        let body = crate::graph::body_start(&self.text);
        for (event, span) in
            Parser::new_ext(&self.text[body..], Options::ENABLE_WIKILINKS).into_offset_iter()
        {
            let span = span.start + body..span.end + body;
            match event {
                Event::Start(Tag::Heading { level, .. }) => {
                    if headings.len() >= MAX_HEADINGS {
                        return Err(Error::Invalid(format!("Note outline exceeds {MAX_HEADINGS} headings; use paginated fetch instead")));
                    }
                    let level = match level {
                        HeadingLevel::H1 => 1,
                        HeadingLevel::H2 => 2,
                        HeadingLevel::H3 => 3,
                        HeadingLevel::H4 => 4,
                        HeadingLevel::H5 => 5,
                        HeadingLevel::H6 => 6,
                    };
                    current = Some(Heading {
                        level,
                        title: String::new(),
                        span,
                    });
                    title_chars = 0;
                }
                Event::Text(t) | Event::Code(t) => {
                    if let Some(h) = &mut current {
                        for ch in t.chars().take(160usize.saturating_sub(title_chars)) {
                            h.title.push(ch);
                            title_chars += 1;
                        }
                    }
                }
                Event::SoftBreak | Event::HardBreak if title_chars < 160 => {
                    if let Some(h) = &mut current {
                        h.title.push(' ');
                        title_chars += 1;
                    }
                }
                Event::End(TagEnd::Heading(_)) => {
                    if let Some(mut h) = current.take() {
                        h.title = h.title.trim().to_owned();
                        headings.push(h);
                    }
                }
                _ => {}
            }
        }
        let newlines: Vec<_> = self.text.match_indices('\n').map(|(i, _)| i).collect();
        let end = self.text.len();
        let mut document = Section {
            id: format!("{}:document-v1", self.id),
            title: self.title.clone(),
            level: 0,
            parent_id: None,
            child_count: 0,
            range: source_range(&self.text, &newlines, 0, end),
            heading_end: 0,
            own_byte_end: end,
            source_words: self.text.split_whitespace().count(),
        };
        let mut sections: Vec<Section> = Vec::with_capacity(headings.len());
        let mut stack: Vec<usize> = Vec::new();
        let mut occurrences = BTreeMap::<String, usize>::new();
        for h in headings {
            while stack.last().is_some_and(|i| sections[*i].level >= h.level) {
                let i = stack.pop().unwrap();
                sections[i].range.byte_end = h.span.start;
                sections[i].own_byte_end = sections[i].own_byte_end.min(h.span.start);
            }
            let parent = if let Some(&i) = stack.last() {
                &mut sections[i]
            } else {
                &mut document
            };
            if parent.child_count == 0 {
                parent.own_byte_end = h.span.start;
            }
            parent.child_count += 1;
            let parent_id = parent.id.clone();
            let digest = revision(&self.text[h.span.clone()]);
            let count = occurrences.entry(digest.clone()).or_default();
            *count += 1;
            let id = format!("{}:section-v1:{}:{}", self.id, &digest[..24], count);
            let index = sections.len();
            sections.push(Section {
                id,
                title: h.title,
                level: h.level,
                parent_id: Some(parent_id),
                child_count: 0,
                // Finalize the line range after section ends are known. Avoid
                // scanning a long trailing whitespace suffix for every heading.
                range: SourceRange {
                    byte_end: end,
                    ..source_range(&self.text, &newlines, h.span.start, h.span.end)
                },
                heading_end: h.span.end,
                own_byte_end: end,
                source_words: 0,
            });
            stack.push(index);
        }
        for s in &mut sections {
            s.range = source_range(&self.text, &newlines, s.range.byte_start, s.range.byte_end);
            s.source_words = self.text[s.range.byte_start..s.range.byte_end]
                .split_whitespace()
                .count();
        }
        Ok(NoteOutline {
            schema_version: 1,
            document,
            sections,
        })
    }

    pub fn read_section(
        &self,
        section_id: &str,
        options: SectionReadOptions,
    ) -> Result<SectionPage> {
        if !(1..=6000).contains(&options.max_words)
            || !(4..=64000).contains(&options.max_text_bytes)
        {
            return Err(Error::Invalid(
                "Section limits must be 1–6000 source words and 4–64000 source bytes".into(),
            ));
        }
        let outline = self.outline()?;
        let section = outline.section(section_id)?.clone();
        let section_end = if options.include_children {
            section.range.byte_end
        } else {
            section.own_byte_end
        };
        let length = section_end - section.range.byte_start;
        if options.offset > length {
            return Err(Error::Invalid(
                "Section offset exceeds the selected source range".into(),
            ));
        }
        let start = section.range.byte_start + options.offset;
        if !self.text.is_char_boundary(start) {
            return Err(Error::Invalid(
                "Section offset must be a UTF-8 boundary; use next_offset".into(),
            ));
        }
        let mut end = start;
        let mut words = 0;
        let mut in_word = false;
        for (offset, ch) in self.text[start..section_end].char_indices() {
            if offset + ch.len_utf8() > options.max_text_bytes {
                break;
            }
            if !ch.is_whitespace() && !in_word {
                if words == options.max_words {
                    break;
                }
                words += 1;
            }
            in_word = !ch.is_whitespace();
            end = start + offset + ch.len_utf8();
        }
        let text = self.text[start..end].to_owned();
        let newlines: Vec<_> = self.text.match_indices('\n').map(|(i, _)| i).collect();
        let range = source_range(&self.text, &newlines, start, end);
        let next_offset = (end < section_end).then_some(end - section.range.byte_start);
        Ok(SectionPage {
            section,
            include_children: options.include_children,
            range,
            source_bytes: text.len(),
            source_words: text.split_whitespace().count(),
            text,
            offset: options.offset,
            next_offset,
        })
    }
}
