//! Canvas boards in the open JSON Canvas format (`.canvas` files): cards
//! (text, a note, a web link, or a group) placed on an infinite plane, and
//! edges between them. Fields this app does not use are kept as they were,
//! so boards made elsewhere survive being edited here.
use crate::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

pub const MAX_NODES: usize = 2_000;
pub const MAX_EDGES: usize = 4_000;
pub const MAX_BYTES: usize = 4 * 1024 * 1024;
const MAX_TEXT: usize = 200_000;
const MAX_COORD: i64 = 10_000_000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Canvas {
    #[serde(default)]
    pub nodes: Vec<Node>,
    #[serde(default)]
    pub edges: Vec<Edge>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    /// "text", "file", "link" or "group".
    #[serde(rename = "type")]
    pub kind: String,
    pub x: i64,
    pub y: i64,
    pub width: i64,
    pub height: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// For "file": a path in the notebook (a note, usually).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// A preset ("1" to "6") or "#rrggbb".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Edge {
    pub id: String,
    #[serde(rename = "fromNode")]
    pub from_node: String,
    #[serde(rename = "fromSide", default, skip_serializing_if = "Option::is_none")]
    pub from_side: Option<String>,
    #[serde(rename = "toNode")]
    pub to_node: String,
    #[serde(rename = "toSide", default, skip_serializing_if = "Option::is_none")]
    pub to_side: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Canvas {
    pub fn parse(text: &str) -> Result<Self> {
        if text.len() > MAX_BYTES {
            return Err(Error::Invalid("This canvas is larger than 4 MiB".into()));
        }
        // An empty file is an empty board.
        let canvas: Canvas = if text.trim().is_empty() {
            Canvas::default()
        } else {
            serde_json::from_str(text)?
        };
        canvas.validate()?;
        Ok(canvas)
    }

    pub fn to_text(&self) -> Result<String> {
        self.validate()?;
        let text = serde_json::to_string_pretty(self)? + "\n";
        if text.len() > MAX_BYTES {
            return Err(Error::Invalid(
                "This canvas would be larger than 4 MiB".into(),
            ));
        }
        Ok(text)
    }

    pub fn validate(&self) -> Result<()> {
        if self.nodes.len() > MAX_NODES || self.edges.len() > MAX_EDGES {
            return Err(Error::Invalid(format!(
                "A canvas holds at most {MAX_NODES} cards and {MAX_EDGES} connections"
            )));
        }
        let mut ids = HashSet::new();
        for n in &self.nodes {
            let sized = n.width > 0
                && n.height > 0
                && [n.x, n.y, n.width, n.height]
                    .iter()
                    .all(|v| v.abs() <= MAX_COORD);
            let text_ok = n.text.as_ref().is_none_or(|t| t.len() <= MAX_TEXT);
            if n.id.is_empty() || !ids.insert(n.id.as_str()) || !sized || !text_ok {
                return Err(Error::Invalid(
                    "Canvas cards need unique ids, positive sizes and bounded text".into(),
                ));
            }
        }
        let mut edge_ids = HashSet::new();
        for e in &self.edges {
            if e.id.is_empty()
                || !edge_ids.insert(e.id.as_str())
                || !ids.contains(e.from_node.as_str())
                || !ids.contains(e.to_node.as_str())
            {
                return Err(Error::Invalid(
                    "Canvas connections need unique ids and must join existing cards".into(),
                ));
            }
        }
        Ok(())
    }

    /// A new id not used by any card or connection.
    pub fn fresh_id(&self) -> String {
        loop {
            let id: String = uuid::Uuid::new_v4().simple().to_string()[..16].to_owned();
            if !self.nodes.iter().any(|n| n.id == id) && !self.edges.iter().any(|e| e.id == id) {
                return id;
            }
        }
    }

    /// Remove a card and the connections that touch it.
    pub fn remove_node(&mut self, id: &str) {
        self.nodes.retain(|n| n.id != id);
        self.edges.retain(|e| e.from_node != id && e.to_node != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canvases_round_trip_and_keep_fields_they_do_not_use() {
        let text = r##"{
          "nodes": [
            {"id":"a","type":"text","x":0,"y":0,"width":250,"height":60,"text":"Idea","color":"4","styleAttributes":{"shape":"pill"}},
            {"id":"b","type":"file","x":300,"y":0,"width":400,"height":400,"file":"Notes/Plan.md","subpath":"#Goals"},
            {"id":"g","type":"group","x":-20,"y":-20,"width":800,"height":500,"label":"Week"}
          ],
          "edges": [
            {"id":"e","fromNode":"a","fromSide":"right","toNode":"b","toSide":"left","toEnd":"arrow","label":"leads to"}
          ],
          "metadata": {"version":"1.0"}
        }"##;
        let canvas = Canvas::parse(text).unwrap();
        assert_eq!(canvas.nodes.len(), 3);
        assert_eq!(canvas.nodes[1].file.as_deref(), Some("Notes/Plan.md"));
        assert_eq!(canvas.edges[0].from_side.as_deref(), Some("right"));
        let again = Canvas::parse(&canvas.to_text().unwrap()).unwrap();
        assert_eq!(again, canvas);
        let written = canvas.to_text().unwrap();
        for kept in ["styleAttributes", "subpath", "toEnd", "metadata"] {
            assert!(written.contains(kept), "{kept}");
        }
        assert_eq!(Canvas::parse("").unwrap(), Canvas::default());
    }

    #[test]
    fn invalid_canvases_are_refused_and_removing_a_card_drops_its_edges() {
        let dup = r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":10,"height":10},{"id":"a","type":"text","x":0,"y":0,"width":10,"height":10}]}"#;
        assert!(Canvas::parse(dup).is_err());
        let dangling = r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":10,"height":10}],"edges":[{"id":"e","fromNode":"a","toNode":"zz"}]}"#;
        assert!(Canvas::parse(dangling).is_err());
        let flat = r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":0,"height":10}]}"#;
        assert!(Canvas::parse(flat).is_err());
        let ok = r#"{"nodes":[{"id":"a","type":"text","x":0,"y":0,"width":10,"height":10},{"id":"b","type":"text","x":0,"y":0,"width":10,"height":10}],"edges":[{"id":"e","fromNode":"a","toNode":"b"}]}"#;
        let mut c = Canvas::parse(ok).unwrap();
        c.remove_node("a");
        assert!(c.edges.is_empty() && c.nodes.len() == 1);
        let id = c.fresh_id();
        assert_eq!(id.len(), 16);
    }
}
