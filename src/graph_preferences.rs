//! Notebook-local view choices. These never change source links or retrieval policy.
//!
//! Format versions: version 1 holds the original choices. Version 2 adds the
//! search filter, attachments, unresolved links, groups, the label zoom,
//! sizing by links, and the center and link forces. A file is written as version 1 whenever every version 2
//! choice is at its default, byte for byte as before, so earlier builds keep
//! reading it; otherwise as version 2, which earlier builds refuse without
//! changing it. Both versions load here.
//!
//! Version 3 (panes slice) adds the local graph's link directions (incoming,
//! outgoing, links between neighbours), tags as nodes, and depths up to 5.
//! It is written only when one of those differs from its default; earlier
//! builds refuse it without changing it, as they do version 2.
//!
//! Version 4 (graph navigation slice) adds reading large graphs: the folder
//! pull, what colours notes (folder, tag or group), dimming or hiding links
//! to hubs and the hub threshold, hiding links between clusters, the focus
//! depth, whether large notebooks open in cluster view, and the minimap. It
//! is written only when one of those differs from its default; earlier
//! builds refuse it without changing it.
//!
//! Version 5 (graph labels slice) adds the labels' text size and density.
//! It is written only when one of those differs from its default; earlier
//! builds refuse it without changing it.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};

/// The format written when only version 1 choices differ from the defaults.
pub const VERSION_1: u32 = 1;
/// The format with filters, groups and display choices.
pub const VERSION_2: u32 = 2;
/// Panes slice: link directions, tag nodes and deeper local graphs.
pub const VERSION_3: u32 = 3;
/// Graph navigation slice: clusters, colours, hub links, focus, minimap.
pub const VERSION_4: u32 = 4;
/// Graph labels slice: label text size and density.
pub const VERSION_5: u32 = 5;
/// Deepest local graph (versions 1 and 2 stop at 3).
pub const MAX_DEPTH: usize = 5;
/// Groups kept, at most.
pub const MAX_GROUPS: usize = 12;
/// Longest search filter, in bytes.
pub const MAX_FILTER_BYTES: usize = 1000;
/// Longest group query, in bytes.
pub const MAX_GROUP_QUERY_BYTES: usize = 400;
/// Labels show from this zoom by default (as before version 2).
pub const DEFAULT_LABEL_ZOOM: f32 = 0.22;
/// The layout's pull to the middle, 0–1.
pub const DEFAULT_CENTER_FORCE: f32 = 0.4;
/// How firmly links hold their distance, 0–1.
pub const DEFAULT_LINK_FORCE: f32 = 0.7;
/// Graph navigation slice: how strongly notes gather by folder, 0–1.
pub const DEFAULT_CLUSTER_FORCE: f32 = 0.5;
/// Hubs are the notes in this top percentage of link counts by default.
pub const DEFAULT_HUB_PERCENT: f32 = 3.0;
/// Notes a notebook needs before it opens in cluster view.
pub const CLUSTER_VIEW_NOTES: usize = 300;
/// Graph labels slice: label text size (a factor) and density (fewer 0 …
/// more 1) by default.
pub const DEFAULT_LABEL_SIZE: f32 = 1.0;
pub const DEFAULT_LABEL_DENSITY: f32 = 0.5;

/// What colours the notes. `Auto` is the earlier behaviour: groups when any
/// are set, else folders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ColorBy {
    #[default]
    Auto,
    Folder,
    Tag,
    Group,
}
/// Which notes are labelled. `All` is also written as `always_labels`, so
/// earlier builds keep reading it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LabelMode {
    /// The most important notes at overview, every note in a locked or
    /// hovered neighbourhood, and more as the graph is zoomed in.
    #[default]
    Auto,
    All,
    None,
}
/// How links to hubs are drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HubLinks {
    #[default]
    Show,
    Dim,
    Hide,
}

/// A preset group colour. The app picks the exact tone for light and dark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupColor {
    Red,
    Orange,
    Yellow,
    Green,
    Teal,
    Blue,
    Purple,
    Pink,
}
impl GroupColor {
    pub const ALL: [GroupColor; 8] = [
        GroupColor::Red,
        GroupColor::Orange,
        GroupColor::Yellow,
        GroupColor::Green,
        GroupColor::Teal,
        GroupColor::Blue,
        GroupColor::Purple,
        GroupColor::Pink,
    ];
    pub fn name(self) -> &'static str {
        match self {
            GroupColor::Red => "Red",
            GroupColor::Orange => "Orange",
            GroupColor::Yellow => "Yellow",
            GroupColor::Green => "Green",
            GroupColor::Teal => "Teal",
            GroupColor::Blue => "Blue",
            GroupColor::Purple => "Purple",
            GroupColor::Pink => "Pink",
        }
    }
    /// A colour not yet used by `groups`, in preset order (cycling).
    pub fn next(groups: &[GraphGroup]) -> Self {
        Self::ALL
            .into_iter()
            .find(|c| groups.iter().all(|g| g.color != *c))
            .unwrap_or(Self::ALL[groups.len() % Self::ALL.len()])
    }
}

/// Notes matching `query` take `color`; the first matching group wins.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphGroup {
    pub query: String,
    pub color: GroupColor,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphPreferences {
    pub local: bool,
    pub depth: usize,
    pub controls: bool,
    pub hide_orphans: bool,
    pub always_labels: bool,
    pub arrows: bool,
    pub folder_colors: bool,
    pub node_scale: f32,
    pub edge_scale: f32,
    pub spacing: f32,
    pub repulsion: f32,
    /// Version 2: a search in the query language; empty shows every note.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub search: String,
    /// Version 2: files linked from notes (pictures, PDFs) as nodes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub attachments: bool,
    /// Version 2: links to notes that do not exist yet, as ghost nodes.
    #[serde(default, skip_serializing_if = "is_false")]
    pub unresolved: bool,
    /// Version 2: colour rules in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<GraphGroup>,
    /// Version 2: labels show above this zoom (unless `always_labels`).
    #[serde(
        default = "default_label_zoom",
        skip_serializing_if = "is_default_label_zoom"
    )]
    pub label_zoom: f32,
    /// Version 2: nodes grow with their link count (version 1 always did).
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub size_by_links: bool,
    /// Version 2: the layout's pull to the middle (`spacing` is the link
    /// distance and `repulsion` the repel force, as in version 1).
    #[serde(
        default = "default_center_force",
        skip_serializing_if = "is_default_center_force"
    )]
    pub center_force: f32,
    /// Version 2: how firmly links hold their distance.
    #[serde(
        default = "default_link_force",
        skip_serializing_if = "is_default_link_force"
    )]
    pub link_force: f32,
    /// Version 3: the local graph follows links into its note.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub incoming: bool,
    /// Version 3: the local graph follows links out of its note.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub outgoing: bool,
    /// Version 3: the local graph shows links between its note's neighbours.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub neighbor_links: bool,
    /// Version 3: tags as nodes, linked to the notes that carry them.
    #[serde(default, skip_serializing_if = "is_false")]
    pub tag_nodes: bool,
    /// Version 4: how strongly notes gather by folder (or group), 0–1.
    #[serde(
        default = "default_cluster_force",
        skip_serializing_if = "is_default_cluster_force"
    )]
    pub cluster_force: f32,
    /// Version 4: what colours the notes.
    #[serde(default, skip_serializing_if = "is_default")]
    pub color_by: ColorBy,
    /// Version 4: links to hubs drawn as usual, dimmed or hidden.
    #[serde(default, skip_serializing_if = "is_default")]
    pub hub_links: HubLinks,
    /// Version 4: hubs are the notes in this top percentage of link counts.
    #[serde(
        default = "default_hub_percent",
        skip_serializing_if = "is_default_hub_percent"
    )]
    pub hub_percent: f32,
    /// Version 4: links between notes in different clusters are hidden
    /// (otherwise drawn fainter).
    #[serde(default, skip_serializing_if = "is_false")]
    pub hide_cross_links: bool,
    /// Version 4: links lit around a focused note, 1 or 2.
    #[serde(default = "one", skip_serializing_if = "is_one")]
    pub focus_hops: usize,
    /// Version 4: notebooks with more than `CLUSTER_VIEW_NOTES` notes open
    /// in cluster view.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub cluster_view: bool,
    /// Version 4: the minimap in the corner.
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub minimap: bool,
    /// Version 4: no labels (automatic and all labels are written as
    /// `always_labels`, as before).
    #[serde(default, skip_serializing_if = "is_default")]
    pub labels: LabelMode,
    /// Version 5: label text size, a factor of the usual size (0.8–1.5).
    #[serde(
        default = "default_label_size",
        skip_serializing_if = "is_default_label_size"
    )]
    pub label_size: f32,
    /// Version 5: how many labels show at each zoom, fewer (0) to more (1).
    #[serde(
        default = "default_label_density",
        skip_serializing_if = "is_default_label_density"
    )]
    pub label_density: f32,
}
fn default_label_size() -> f32 {
    DEFAULT_LABEL_SIZE
}
fn is_default_label_size(value: &f32) -> bool {
    *value == DEFAULT_LABEL_SIZE
}
fn default_label_density() -> f32 {
    DEFAULT_LABEL_DENSITY
}
fn is_default_label_density(value: &f32) -> bool {
    *value == DEFAULT_LABEL_DENSITY
}
fn is_false(value: &bool) -> bool {
    !*value
}
fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}
fn one() -> usize {
    1
}
fn is_one(value: &usize) -> bool {
    *value == 1
}
fn default_cluster_force() -> f32 {
    DEFAULT_CLUSTER_FORCE
}
fn is_default_cluster_force(value: &f32) -> bool {
    *value == DEFAULT_CLUSTER_FORCE
}
fn default_hub_percent() -> f32 {
    DEFAULT_HUB_PERCENT
}
fn is_default_hub_percent(value: &f32) -> bool {
    *value == DEFAULT_HUB_PERCENT
}
fn is_true(value: &bool) -> bool {
    *value
}
fn yes() -> bool {
    true
}
fn default_label_zoom() -> f32 {
    DEFAULT_LABEL_ZOOM
}
fn is_default_label_zoom(value: &f32) -> bool {
    *value == DEFAULT_LABEL_ZOOM
}
fn default_center_force() -> f32 {
    DEFAULT_CENTER_FORCE
}
fn is_default_center_force(value: &f32) -> bool {
    *value == DEFAULT_CENTER_FORCE
}
fn default_link_force() -> f32 {
    DEFAULT_LINK_FORCE
}
fn is_default_link_force(value: &f32) -> bool {
    *value == DEFAULT_LINK_FORCE
}
impl Default for GraphPreferences {
    fn default() -> Self {
        Self {
            local: false,
            depth: 1,
            controls: false,
            hide_orphans: false,
            always_labels: false,
            arrows: false,
            folder_colors: true,
            node_scale: 1.0,
            edge_scale: 1.0,
            spacing: 135.0,
            repulsion: 1.0,
            search: String::new(),
            attachments: false,
            unresolved: false,
            groups: Vec::new(),
            label_zoom: DEFAULT_LABEL_ZOOM,
            size_by_links: true,
            center_force: DEFAULT_CENTER_FORCE,
            link_force: DEFAULT_LINK_FORCE,
            incoming: true,
            outgoing: true,
            neighbor_links: true,
            tag_nodes: false,
            cluster_force: DEFAULT_CLUSTER_FORCE,
            color_by: ColorBy::Auto,
            hub_links: HubLinks::Show,
            hub_percent: DEFAULT_HUB_PERCENT,
            hide_cross_links: false,
            focus_hops: 1,
            cluster_view: true,
            minimap: true,
            labels: LabelMode::Auto,
            label_size: DEFAULT_LABEL_SIZE,
            label_density: DEFAULT_LABEL_DENSITY,
        }
    }
}
impl GraphPreferences {
    pub fn validate(&self) -> Result<()> {
        if !(1..=MAX_DEPTH).contains(&self.depth)
            || !(0.6..=2.0).contains(&self.node_scale)
            || !(0.4..=2.0).contains(&self.edge_scale)
            || !(60.0..=240.0).contains(&self.spacing)
            || !(0.2..=3.0).contains(&self.repulsion)
            || !(0.05..=2.0).contains(&self.label_zoom)
            || !(0.0..=1.0).contains(&self.center_force)
            || !(0.0..=1.0).contains(&self.link_force)
            || !(0.0..=1.0).contains(&self.cluster_force)
            || !(0.5..=20.0).contains(&self.hub_percent)
            || !(1..=2).contains(&self.focus_hops)
            || !(0.8..=1.5).contains(&self.label_size)
            || !(0.0..=1.0).contains(&self.label_density)
        {
            return Err(Error::Invalid(
                "Graph settings are outside the supported ranges".into(),
            ));
        }
        let clean =
            |text: &str, limit: usize| text.len() <= limit && !text.contains(char::is_control);
        if !clean(&self.search, MAX_FILTER_BYTES)
            || self.groups.len() > MAX_GROUPS
            || !self
                .groups
                .iter()
                .all(|g| clean(&g.query, MAX_GROUP_QUERY_BYTES))
        {
            return Err(Error::Invalid(format!(
                "Graph filters and groups are limited to {MAX_FILTER_BYTES} bytes, {MAX_GROUPS} groups of {MAX_GROUP_QUERY_BYTES} bytes, and one line each"
            )));
        }
        Ok(())
    }
    /// The oldest format that holds these choices.
    pub fn version(&self) -> u32 {
        let base = Self::default();
        if !is_default_label_size(&self.label_size)
            || !is_default_label_density(&self.label_density)
        {
            return VERSION_5;
        }
        if !is_default_cluster_force(&self.cluster_force)
            || self.color_by != base.color_by
            || self.hub_links != base.hub_links
            || !is_default_hub_percent(&self.hub_percent)
            || self.hide_cross_links != base.hide_cross_links
            || self.focus_hops != base.focus_hops
            || self.cluster_view != base.cluster_view
            || self.minimap != base.minimap
            || self.labels != base.labels
        {
            return VERSION_4;
        }
        if self.depth > 3
            || self.incoming != base.incoming
            || self.outgoing != base.outgoing
            || self.neighbor_links != base.neighbor_links
            || self.tag_nodes != base.tag_nodes
        {
            return VERSION_3;
        }
        if self.search.is_empty()
            && self.attachments == base.attachments
            && self.unresolved == base.unresolved
            && self.groups.is_empty()
            && is_default_label_zoom(&self.label_zoom)
            && self.size_by_links == base.size_by_links
            && is_default_center_force(&self.center_force)
            && is_default_link_force(&self.link_force)
        {
            VERSION_1
        } else {
            VERSION_2
        }
    }
    /// Bring text choices within the stored limits: control characters
    /// become spaces, long text is cut at a character boundary, extra groups
    /// are dropped.
    pub fn bounded(mut self) -> Self {
        fn fit(text: &mut String, limit: usize) {
            if text.contains(char::is_control) {
                *text = text
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
            }
            if text.len() > limit {
                let mut end = limit;
                while !text.is_char_boundary(end) {
                    end -= 1;
                }
                text.truncate(end);
            }
        }
        fit(&mut self.search, MAX_FILTER_BYTES);
        self.groups.truncate(MAX_GROUPS);
        for group in &mut self.groups {
            fit(&mut group.query, MAX_GROUP_QUERY_BYTES);
        }
        self
    }
}

#[derive(Clone, Debug, Default)]
pub struct SavedGraphPreferences {
    pub settings: GraphPreferences,
    /// None means the file was absent, not permission to replace an existing file.
    pub revision: Option<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Document {
    pub version: u32,
    pub graph: GraphPreferences,
}
impl Document {
    /// Check a document read from disk: a known version whose choices it can hold.
    pub(crate) fn check(&self) -> Result<()> {
        match self.version {
            VERSION_1 if self.graph.version() != VERSION_1 => Err(Error::Invalid(
                "Graph settings version 1 cannot hold filters, groups or display choices".into(),
            )),
            VERSION_2 if self.graph.version() > VERSION_2 => Err(Error::Invalid(
                "Graph settings version 2 cannot hold link directions, tag nodes or deeper graphs"
                    .into(),
            )),
            VERSION_3 if self.graph.version() > VERSION_3 => Err(Error::Invalid(
                "Graph settings version 3 cannot hold clusters, colours, hub links, focus or the minimap"
                    .into(),
            )),
            VERSION_4 if self.graph.version() > VERSION_4 => Err(Error::Invalid(
                "Graph settings version 4 cannot hold label text size or density".into(),
            )),
            VERSION_1 | VERSION_2 | VERSION_3 | VERSION_4 | VERSION_5 => self.graph.validate(),
            _ => Err(Error::Invalid("Unsupported graph settings version".into())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The version 1 reader, exactly as earlier builds have it.
    #[derive(Debug, PartialEq, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct OldPreferences {
        local: bool,
        depth: usize,
        controls: bool,
        hide_orphans: bool,
        always_labels: bool,
        arrows: bool,
        folder_colors: bool,
        node_scale: f32,
        edge_scale: f32,
        spacing: f32,
        repulsion: f32,
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct OldDocument {
        version: u32,
        graph: OldPreferences,
    }
    fn old_reader(text: &str) -> std::result::Result<OldPreferences, String> {
        let d: OldDocument = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if d.version != 1 {
            return Err("Unsupported graph settings version".into());
        }
        Ok(d.graph)
    }
    fn write(settings: &GraphPreferences) -> String {
        serde_json::to_string_pretty(&Document {
            version: settings.version(),
            graph: settings.clone(),
        })
        .unwrap()
    }

    #[test]
    fn version_one_files_load_and_unchanged_choices_save_as_version_one() {
        // A file written by an earlier build.
        let earlier = r#"{"version":1,"graph":{"local":true,"depth":2,"controls":true,"hide_orphans":false,"always_labels":false,"arrows":true,"folder_colors":false,"node_scale":1.5,"edge_scale":0.8,"spacing":150.0,"repulsion":1.2}}"#;
        let document: Document = serde_json::from_str(earlier).unwrap();
        document.check().unwrap();
        let loaded = document.graph;
        assert_eq!(loaded.search, "");
        assert!(!loaded.attachments && !loaded.unresolved && loaded.groups.is_empty());
        assert!(
            loaded.size_by_links,
            "version 1 always sized nodes by links"
        );
        assert_eq!(loaded.label_zoom, DEFAULT_LABEL_ZOOM);
        // Saving it again writes version 1 that the earlier reader accepts.
        let text = write(&loaded);
        assert!(text.contains("\"version\": 1"));
        let old = old_reader(&text).unwrap();
        assert!(old.local && old.arrows && !old.folder_colors && old.depth == 2);
        // The default file is the same bytes as before version 2 existed.
        let default = write(&GraphPreferences::default());
        assert_eq!(
            default,
            "{\n  \"version\": 1,\n  \"graph\": {\n    \"local\": false,\n    \"depth\": 1,\n    \"controls\": false,\n    \"hide_orphans\": false,\n    \"always_labels\": false,\n    \"arrows\": false,\n    \"folder_colors\": true,\n    \"node_scale\": 1.0,\n    \"edge_scale\": 1.0,\n    \"spacing\": 135.0,\n    \"repulsion\": 1.0\n  }\n}"
        );
    }

    #[test]
    fn filters_and_groups_save_as_version_two_and_round_trip() {
        for changed in [
            GraphPreferences {
                search: "tag:#work".into(),
                ..GraphPreferences::default()
            },
            GraphPreferences {
                attachments: true,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                unresolved: true,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                groups: vec![GraphGroup {
                    query: "path:Home".into(),
                    color: GroupColor::Teal,
                }],
                ..GraphPreferences::default()
            },
            GraphPreferences {
                label_zoom: 0.6,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                size_by_links: false,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                center_force: 0.9,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                link_force: 0.2,
                ..GraphPreferences::default()
            },
        ] {
            assert_eq!(changed.version(), VERSION_2);
            let text = write(&changed);
            assert!(text.contains("\"version\": 2"), "{text}");
            let document: Document = serde_json::from_str(&text).unwrap();
            document.check().unwrap();
            assert_eq!(document.graph, changed);
            // Earlier builds refuse it rather than misreading it.
            assert!(old_reader(&text).is_err());
        }
        let text = write(&GraphPreferences {
            groups: vec![GraphGroup {
                query: "tag:#a".into(),
                color: GroupColor::Purple,
            }],
            ..GraphPreferences::default()
        });
        assert!(text.contains("\"color\": \"purple\""), "{text}");
    }

    #[test]
    fn unknown_versions_colours_fields_and_mislabelled_files_are_refused() {
        let v2 = serde_json::json!({"version":2,"graph":GraphPreferences {
            groups: vec![GraphGroup { query: "a".into(), color: GroupColor::Red }],
            ..GraphPreferences::default()
        }});
        let mut future = v2.clone();
        // Graph labels slice: version 5 exists now; 6 is the future.
        future["version"] = 6.into();
        let mut colour = v2.clone();
        colour["graph"]["groups"][0]["color"] = "chartreuse".into();
        let mut extra = v2.clone();
        extra["graph"]["groups"][0]["weight"] = 2.into();
        let mut mislabelled = v2.clone();
        mislabelled["version"] = 1.into();
        let mut zoom = v2.clone();
        zoom["graph"]["label_zoom"] = 9.into();
        let mut many = v2.clone();
        many["graph"]["groups"] = serde_json::Value::Array(
            (0..=MAX_GROUPS)
                .map(|_| serde_json::json!({"query":"x","color":"red"}))
                .collect(),
        );
        let mut control = v2.clone();
        control["graph"]["search"] = "a\nb".into();
        let mut center = v2.clone();
        center["graph"]["center_force"] = 1.5.into();
        for bad in [
            future,
            colour,
            extra,
            mislabelled,
            zoom,
            many,
            control,
            center,
        ] {
            let parsed = serde_json::from_value::<Document>(bad.clone());
            assert!(parsed.is_err() || parsed.unwrap().check().is_err(), "{bad}");
        }
        let ok: Document = serde_json::from_value(v2).unwrap();
        ok.check().unwrap();
    }

    #[test]
    fn link_directions_tag_nodes_and_depth_save_as_version_three() {
        for changed in [
            GraphPreferences {
                incoming: false,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                outgoing: false,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                neighbor_links: false,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                tag_nodes: true,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                depth: 5,
                local: true,
                ..GraphPreferences::default()
            },
        ] {
            assert_eq!(changed.version(), VERSION_3);
            changed.validate().unwrap();
            let text = write(&changed);
            assert!(text.contains("\"version\": 3"), "{text}");
            let document: Document = serde_json::from_str(&text).unwrap();
            document.check().unwrap();
            assert_eq!(document.graph, changed);
            // Earlier builds refuse it rather than misreading it.
            assert!(old_reader(&text).is_err());
            let mut as_two: serde_json::Value = serde_json::from_str(&text).unwrap();
            as_two["version"] = 2.into();
            let parsed: Document = serde_json::from_value(as_two).unwrap();
            assert!(parsed.check().is_err(), "a mislabelled version 2 file");
        }
        // Defaults stay version 1, byte for byte; version 2 choices stay 2.
        assert_eq!(GraphPreferences::default().version(), VERSION_1);
        assert_eq!(
            GraphPreferences {
                depth: 3,
                attachments: true,
                ..GraphPreferences::default()
            }
            .version(),
            VERSION_2
        );
        assert!(GraphPreferences {
            depth: 6,
            ..GraphPreferences::default()
        }
        .validate()
        .is_err());
    }

    /// The version 3 reader, as builds before version 4 have it: every
    /// version 1-3 field, unknown fields refused, versions 1 to 3 only.
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct V3Preferences {
        local: bool,
        depth: usize,
        controls: bool,
        hide_orphans: bool,
        always_labels: bool,
        arrows: bool,
        folder_colors: bool,
        node_scale: f32,
        edge_scale: f32,
        spacing: f32,
        repulsion: f32,
        #[serde(default)]
        search: String,
        #[serde(default)]
        attachments: bool,
        #[serde(default)]
        unresolved: bool,
        #[serde(default)]
        groups: Vec<GraphGroup>,
        #[serde(default)]
        label_zoom: Option<f32>,
        #[serde(default)]
        size_by_links: Option<bool>,
        #[serde(default)]
        center_force: Option<f32>,
        #[serde(default)]
        link_force: Option<f32>,
        #[serde(default)]
        incoming: Option<bool>,
        #[serde(default)]
        outgoing: Option<bool>,
        #[serde(default)]
        neighbor_links: Option<bool>,
        #[serde(default)]
        tag_nodes: bool,
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct V3Document {
        version: u32,
        graph: V3Preferences,
    }
    fn v3_reader(text: &str) -> std::result::Result<V3Preferences, String> {
        let d: V3Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if !(1..=3).contains(&d.version) {
            return Err("Unsupported graph settings version".into());
        }
        Ok(d.graph)
    }

    #[test]
    fn navigation_choices_save_as_version_four_and_older_builds_refuse_them() {
        for changed in [
            GraphPreferences {
                cluster_force: 0.0,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                color_by: ColorBy::Tag,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                hub_links: HubLinks::Dim,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                hub_percent: 10.0,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                hide_cross_links: true,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                focus_hops: 2,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                cluster_view: false,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                labels: LabelMode::None,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                minimap: false,
                // A version 3 choice alongside: version 4 holds both.
                tag_nodes: true,
                ..GraphPreferences::default()
            },
        ] {
            assert_eq!(changed.version(), VERSION_4);
            changed.validate().unwrap();
            let text = write(&changed);
            assert!(text.contains("\"version\": 4"), "{text}");
            let document: Document = serde_json::from_str(&text).unwrap();
            document.check().unwrap();
            assert_eq!(document.graph, changed);
            // Builds before version 4 (and version 1) refuse it.
            assert!(v3_reader(&text).is_err(), "{text}");
            assert!(old_reader(&text).is_err());
            // A file claiming an older version cannot carry these choices.
            for older in [1, 2, 3] {
                let mut relabelled: serde_json::Value = serde_json::from_str(&text).unwrap();
                relabelled["version"] = older.into();
                let parsed: Document = serde_json::from_value(relabelled).unwrap();
                assert!(parsed.check().is_err(), "mislabelled as version {older}");
            }
        }
        // Version 3 files still load here, and the v3 reader still reads
        // what this build writes without version 4 choices.
        let v3 = GraphPreferences {
            incoming: false,
            depth: 4,
            ..GraphPreferences::default()
        };
        let text = write(&v3);
        assert!(text.contains("\"version\": 3"));
        assert!(v3_reader(&text).is_ok());
        let document: Document = serde_json::from_str(&text).unwrap();
        document.check().unwrap();
        assert_eq!(document.graph.cluster_force, DEFAULT_CLUSTER_FORCE);
        assert!(document.graph.minimap && document.graph.cluster_view);
        assert_eq!(document.graph.focus_hops, 1);
        // Defaults stay version 1 (the bytes are checked above).
        assert!(v3_reader(&write(&GraphPreferences::default())).is_ok());
        // Out of range values are refused.
        for bad in [
            GraphPreferences {
                focus_hops: 3,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                hub_percent: 0.0,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                cluster_force: 1.5,
                ..GraphPreferences::default()
            },
        ] {
            assert!(bad.validate().is_err());
        }
        let mut colour = serde_json::json!({"version": 4, "graph": GraphPreferences {
            color_by: ColorBy::Group,
            ..GraphPreferences::default()
        }});
        assert_eq!(colour["graph"]["color_by"], "group");
        colour["graph"]["color_by"] = "rainbow".into();
        assert!(serde_json::from_value::<Document>(colour).is_err());
    }

    /// The version 4 reader, as builds before version 5 have it: every
    /// version 1-4 field, unknown fields refused, versions 1 to 4 only.
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    #[allow(dead_code)]
    struct V4Preferences {
        local: bool,
        depth: usize,
        controls: bool,
        hide_orphans: bool,
        always_labels: bool,
        arrows: bool,
        folder_colors: bool,
        node_scale: f32,
        edge_scale: f32,
        spacing: f32,
        repulsion: f32,
        #[serde(default)]
        search: String,
        #[serde(default)]
        attachments: bool,
        #[serde(default)]
        unresolved: bool,
        #[serde(default)]
        groups: Vec<GraphGroup>,
        #[serde(default)]
        label_zoom: Option<f32>,
        #[serde(default)]
        size_by_links: Option<bool>,
        #[serde(default)]
        center_force: Option<f32>,
        #[serde(default)]
        link_force: Option<f32>,
        #[serde(default)]
        incoming: Option<bool>,
        #[serde(default)]
        outgoing: Option<bool>,
        #[serde(default)]
        neighbor_links: Option<bool>,
        #[serde(default)]
        tag_nodes: bool,
        #[serde(default)]
        cluster_force: Option<f32>,
        #[serde(default)]
        color_by: Option<ColorBy>,
        #[serde(default)]
        hub_links: Option<HubLinks>,
        #[serde(default)]
        hub_percent: Option<f32>,
        #[serde(default)]
        hide_cross_links: bool,
        #[serde(default)]
        focus_hops: Option<usize>,
        #[serde(default)]
        cluster_view: Option<bool>,
        #[serde(default)]
        minimap: Option<bool>,
        #[serde(default)]
        labels: Option<LabelMode>,
    }
    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct V4Document {
        version: u32,
        graph: V4Preferences,
    }
    fn v4_reader(text: &str) -> std::result::Result<V4Preferences, String> {
        let d: V4Document = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if !(1..=4).contains(&d.version) {
            return Err("Unsupported graph settings version".into());
        }
        Ok(d.graph)
    }

    #[test]
    fn label_text_size_and_density_save_as_version_five_and_older_builds_refuse_them() {
        for changed in [
            GraphPreferences {
                label_size: 1.3,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                label_density: 0.0,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                label_density: 1.0,
                // Version 4 and 3 choices alongside: version 5 holds them.
                minimap: false,
                tag_nodes: true,
                ..GraphPreferences::default()
            },
        ] {
            assert_eq!(changed.version(), VERSION_5);
            changed.validate().unwrap();
            let text = write(&changed);
            assert!(text.contains("\"version\": 5"), "{text}");
            let document: Document = serde_json::from_str(&text).unwrap();
            document.check().unwrap();
            assert_eq!(document.graph, changed);
            // Builds before version 5 refuse it rather than misreading it.
            assert!(v4_reader(&text).is_err(), "{text}");
            assert!(v3_reader(&text).is_err());
            assert!(old_reader(&text).is_err());
            // A file claiming an older version cannot carry these choices.
            for older in [1, 2, 3, 4] {
                let mut relabelled: serde_json::Value = serde_json::from_str(&text).unwrap();
                relabelled["version"] = older.into();
                let parsed: Document = serde_json::from_value(relabelled).unwrap();
                assert!(parsed.check().is_err(), "mislabelled as version {older}");
            }
        }
        // Version 4 files still load here and the version 4 reader still
        // reads what this build writes without version 5 choices.
        let v4 = GraphPreferences {
            hub_links: HubLinks::Hide,
            ..GraphPreferences::default()
        };
        let text = write(&v4);
        assert!(text.contains("\"version\": 4"));
        assert!(!text.contains("label_size") && !text.contains("label_density"));
        assert!(v4_reader(&text).is_ok());
        let document: Document = serde_json::from_str(&text).unwrap();
        document.check().unwrap();
        assert_eq!(document.graph.label_size, DEFAULT_LABEL_SIZE);
        assert_eq!(document.graph.label_density, DEFAULT_LABEL_DENSITY);
        // Defaults stay version 1 (the exact bytes are checked above).
        assert_eq!(GraphPreferences::default().version(), VERSION_1);
        assert!(v4_reader(&write(&GraphPreferences::default())).is_ok());
        // Out of range values are refused.
        for bad in [
            GraphPreferences {
                label_size: 0.5,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                label_size: 2.0,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                label_density: 1.5,
                ..GraphPreferences::default()
            },
            GraphPreferences {
                label_density: -0.1,
                ..GraphPreferences::default()
            },
        ] {
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn bounded_choices_always_validate_and_fit_the_file_limit() {
        let wide = "\"é\\".repeat(MAX_FILTER_BYTES);
        let settings = GraphPreferences {
            search: format!("{wide}\tline\n"),
            groups: (0..MAX_GROUPS + 3)
                .map(|i| GraphGroup {
                    query: wide.clone(),
                    color: GroupColor::ALL[i % 8],
                })
                .collect(),
            label_zoom: 2.0,
            ..GraphPreferences::default()
        }
        .bounded();
        settings.validate().unwrap();
        assert_eq!(settings.groups.len(), MAX_GROUPS);
        assert!(settings.search.len() <= MAX_FILTER_BYTES);
        // Pretty JSON doubles quotes and backslashes; it still fits 16 KiB.
        assert!(write(&settings).len() + 1 < 16 * 1024);
        assert_eq!(GroupColor::next(&[]), GroupColor::Red);
        assert_eq!(
            GroupColor::next(&settings.groups[..2]),
            GroupColor::Yellow,
            "the next unused preset"
        );
    }
}
