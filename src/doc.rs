//! YAML document model. Everything is kept as `serde_yaml::Value` so unknown
//! fields survive a round-trip; the editor only rewrites what it understands.

use serde_yaml::{Mapping, Number, Value};
use std::path::PathBuf;

/// Which widget list of a page is meant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetKind {
    Display,
    Touch,
}

impl WidgetKind {
    pub fn key(self) -> &'static str {
        match self {
            WidgetKind::Display => "display",
            WidgetKind::Touch => "touch",
        }
    }
}

/// A widget address inside the document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    pub page: usize,
    pub kind: WidgetKind,
    pub index: usize,
}

/// A loaded project file.
pub struct Document {
    pub path: PathBuf,
    pub root: Value,
}

impl Document {
    pub fn load(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_str(path, &text)
    }

    pub fn from_str(path: impl Into<PathBuf>, text: &str) -> Result<Self, String> {
        let root: Value = serde_yaml::from_str(text).map_err(|e| e.to_string())?;
        if !root.is_mapping() {
            return Err("project root must be a YAML mapping".into());
        }
        if let Some(pages) = root.get("pages") {
            let pages = pages.as_sequence().ok_or("pages must be a YAML sequence")?;
            if pages.iter().any(|page| !page.is_mapping()) {
                return Err("every page must be a YAML mapping".into());
            }
        }
        Ok(Document {
            path: path.into(),
            root,
        })
    }

    pub fn yaml(&self) -> Result<String, String> {
        serde_yaml::to_string(&self.root).map_err(|e| e.to_string())
    }

    /// Saves canonical YAML. Comments and formatting of the original file are lost.
    pub fn save(&self) -> Result<(), String> {
        let text = self.yaml()?;
        std::fs::write(&self.path, text).map_err(|e| format!("{}: {e}", self.path.display()))
    }

    fn map(&self) -> &Mapping {
        self.root.as_mapping().expect("checked on load")
    }

    fn pages_mut(&mut self) -> &mut Vec<Value> {
        let map = self.root.as_mapping_mut().expect("checked on load");
        if !map.contains_key("pages") {
            map.insert(Value::String("pages".into()), Value::Sequence(Vec::new()));
        }
        map.get_mut("pages")
            .and_then(Value::as_sequence_mut)
            .expect("pages is a sequence")
    }

    pub fn pages(&self) -> &[Value] {
        self.map()
            .get("pages")
            .and_then(Value::as_sequence)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn page(&self, index: usize) -> Option<&Value> {
        self.pages().get(index)
    }

    pub fn page_id(&self, index: usize) -> u16 {
        self.page(index)
            .and_then(|p| p.get("id"))
            .and_then(number)
            .map(|n| n.clamp(0.0, 255.0) as u16)
            .unwrap_or(0)
    }

    pub fn next_page_id(&self) -> u16 {
        let max = self
            .pages()
            .iter()
            .filter_map(|p| p.get("id"))
            .filter_map(number)
            .fold(-1.0f64, f64::max);
        ((max + 1.0) as u16).min(255)
    }

    fn project_mut(&mut self) -> &mut Mapping {
        self.root
            .as_mapping_mut()
            .expect("checked on load")
            .entry(Value::String("project".into()))
            .or_insert_with(|| Value::Mapping(Mapping::new()))
            .as_mapping_mut()
            .expect("project is a mapping")
    }

    pub fn project_number(&self, key: &str, default: u64) -> u64 {
        self.map()
            .get("project")
            .and_then(|p| p.get(key))
            .and_then(number)
            .map(|n| n as u64)
            .unwrap_or(default)
    }

    pub fn set_project_number(&mut self, key: &str, value: u64) {
        self.project_mut()
            .insert(Value::String(key.into()), Value::Number(value.into()));
    }

    pub fn project_bool(&self, key: &str, default: bool) -> bool {
        self.map()
            .get("project")
            .and_then(|p| p.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(default)
    }

    pub fn set_project_bool(&mut self, key: &str, value: bool) {
        self.project_mut()
            .insert(Value::String(key.into()), Value::Bool(value));
    }

    pub fn project_string(&self, key: &str, default: &str) -> String {
        self.map()
            .get("project")
            .and_then(|p| p.get(key))
            .and_then(Value::as_str)
            .unwrap_or(default)
            .to_string()
    }

    pub fn set_project_string(&mut self, key: &str, value: &str) {
        self.project_mut()
            .insert(Value::String(key.into()), Value::String(value.into()));
    }

    /// Font library entries as `(id, file, width, height)`.
    pub fn fonts(&self) -> Vec<(u16, String, u16, u16)> {
        self.map()
            .get("fonts")
            .and_then(Value::as_sequence)
            .map(|fonts| {
                fonts
                    .iter()
                    .filter_map(|font| {
                        Some((
                            number(font.get("id")?)? as u16,
                            font.get("file")?.as_str()?.to_string(),
                            number(font.get("width")?)? as u16,
                            number(font.get("height")?)? as u16,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Adds or replaces a font entry, creating the `fonts:` list if needed.
    pub fn set_font(&mut self, id: u16, file: &str, width: u16, height: u16) {
        let map = self.root.as_mapping_mut().expect("checked on load");
        let fonts = map
            .entry(Value::String("fonts".into()))
            .or_insert_with(|| Value::Sequence(Vec::new()));
        if !fonts.is_sequence() {
            *fonts = Value::Sequence(Vec::new());
        }
        let list = fonts.as_sequence_mut().expect("fonts is a sequence");
        let mut entry = Mapping::new();
        entry.insert("id".into(), Value::Number(id.into()));
        entry.insert("file".into(), Value::String(file.into()));
        entry.insert("width".into(), Value::Number(width.into()));
        entry.insert("height".into(), Value::Number(height.into()));
        if let Some(existing) = list.iter_mut().find(|font| {
            font.get("id")
                .and_then(number)
                .is_some_and(|n| n as u16 == id)
        }) {
            *existing = Value::Mapping(entry);
        } else {
            list.push(Value::Mapping(entry));
        }
    }

    pub fn project_version(&self) -> Option<String> {
        let version = self.map().get("project")?.get("version")?;
        match version {
            Value::String(text) => Some(text.clone()),
            Value::Number(n) => Some(n.to_string()),
            _ => None,
        }
    }

    pub fn screen(&self) -> (f32, f32) {
        let screen = self.map().get("project").and_then(|p| p.get("screen"));
        let w = screen
            .and_then(|s| s.get("width"))
            .and_then(number)
            .unwrap_or(480.0);
        let h = screen
            .and_then(|s| s.get("height"))
            .and_then(number)
            .unwrap_or(320.0);
        (w.max(1.0) as f32, h.max(1.0) as f32)
    }

    pub fn add_page(&mut self) -> usize {
        let id = self.next_page_id();
        let mut page = Mapping::new();
        page.insert("id".into(), Value::Number(Number::from(id)));
        page.insert("touch".into(), Value::Sequence(Vec::new()));
        page.insert("display".into(), Value::Sequence(Vec::new()));
        self.pages_mut().push(Value::Mapping(page));
        self.pages().len() - 1
    }

    pub fn duplicate_page(&mut self, index: usize) -> Option<usize> {
        let id = self.next_page_id();
        let mut copy = self.page(index)?.as_mapping()?.clone();
        copy.insert("id".into(), Value::Number(Number::from(id)));
        self.pages_mut().insert(index + 1, Value::Mapping(copy));
        Some(index + 1)
    }

    /// Removes a page; the last remaining page is kept.
    pub fn delete_page(&mut self, index: usize) -> bool {
        if self.pages().len() <= 1 {
            return false;
        }
        self.pages_mut().remove(index);
        true
    }

    pub fn page_image(&self, index: usize) -> &str {
        self.page(index)
            .and_then(|p| p.get("image"))
            .and_then(Value::as_str)
            .unwrap_or("")
    }

    pub fn set_page_image(&mut self, index: usize, path: &str) {
        if let Some(page) = self
            .pages_mut()
            .get_mut(index)
            .and_then(Value::as_mapping_mut)
        {
            if path.is_empty() {
                page.remove("image");
            } else {
                page.insert("image".into(), Value::String(path.to_string()));
            }
        }
    }

    /// `libraries.background` entries as `(id, path)`.
    pub fn backgrounds(&self) -> Vec<(String, String)> {
        self.map()
            .get("libraries")
            .and_then(|l| l.get("background"))
            .and_then(Value::as_mapping)
            .map(|m| {
                m.iter()
                    .filter_map(|(k, v)| Some((key_str(k), v.as_str()?.to_string())))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// First `fonts:` entry as `(id, width, height)`; new text widgets use it.
    pub fn first_font(&self) -> Option<(u16, u16, u16)> {
        let font = self.map().get("fonts")?.as_sequence()?.first()?;
        Some((
            font.get("id").and_then(number).unwrap_or(0.0) as u16,
            font.get("width").and_then(number).unwrap_or(16.0) as u16,
            font.get("height").and_then(number).unwrap_or(16.0) as u16,
        ))
    }

    /// First key of the default language table, used as a label for new text widgets.
    pub fn default_language_key(&self) -> Option<String> {
        let languages = self.map().get("languages")?;
        let default = languages
            .get("default")
            .and_then(Value::as_str)
            .unwrap_or("");
        let table = languages.get("table")?.as_mapping()?;
        let entry = if default.is_empty() {
            table.values().next()?
        } else {
            table.get(default)?
        };
        entry.as_mapping()?.keys().next().map(key_str)
    }

    pub fn widgets(&self, page: usize, kind: WidgetKind) -> &[Value] {
        self.page(page)
            .and_then(|p| p.get(kind.key()))
            .and_then(Value::as_sequence)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn widget(&self, sel: Selection) -> Option<&Mapping> {
        self.widgets(sel.page, sel.kind)
            .get(sel.index)?
            .as_mapping()
    }

    pub fn widget_mut(&mut self, sel: Selection) -> Option<&mut Mapping> {
        self.pages_mut()
            .get_mut(sel.page)?
            .get_mut(sel.kind.key())?
            .as_sequence_mut()?
            .get_mut(sel.index)?
            .as_mapping_mut()
    }

    fn widgets_mut(&mut self, page: usize, kind: WidgetKind) -> &mut Vec<Value> {
        let map = self.pages_mut()[page]
            .as_mapping_mut()
            .expect("page is a mapping");
        let key = kind.key();
        if !map.contains_key(key) {
            map.insert(Value::String(key.into()), Value::Sequence(Vec::new()));
        }
        map.get_mut(key)
            .and_then(Value::as_sequence_mut)
            .expect("widget list is a sequence")
    }

    pub fn add_widget(
        &mut self,
        page: usize,
        kind: WidgetKind,
        widget: Mapping,
    ) -> Option<Selection> {
        let index = self.widgets(page, kind).len();
        self.widgets_mut(page, kind).push(Value::Mapping(widget));
        Some(Selection { page, kind, index })
    }

    pub fn duplicate_widget(&mut self, sel: Selection) -> Option<Selection> {
        let mut copy = self.widget(sel)?.clone();
        copy.remove("id");
        let list = self.widgets_mut(sel.page, sel.kind);
        list.insert(sel.index + 1, Value::Mapping(copy));
        Some(Selection {
            page: sel.page,
            kind: sel.kind,
            index: sel.index + 1,
        })
    }

    pub fn delete_widget(&mut self, sel: Selection) -> bool {
        let list = self.widgets_mut(sel.page, sel.kind);
        if sel.index >= list.len() {
            return false;
        }
        list.remove(sel.index);
        true
    }

    /// Short one-line description for the widget tree.
    pub fn widget_label(&self, page: usize, kind: WidgetKind, index: usize) -> String {
        let Some(w) = self
            .widgets(page, kind)
            .get(index)
            .and_then(Value::as_mapping)
        else {
            return format!("#{index}");
        };
        let ty = w.get("type").and_then(Value::as_str).unwrap_or("?");
        let detail = w
            .get("lang")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| {
                w.get("vp")
                    .and_then(number)
                    .map(|vp| format!("vp {:#06x}", vp as u16))
            })
            .unwrap_or_default();
        if detail.is_empty() {
            format!("{index}: {ty}")
        } else {
            format!("{index}: {ty} {detail}")
        }
    }
}

/// Widget rectangle in page pixels. `area` and `box` are used when present;
/// otherwise a rough text/data extent is derived from `x`, `y` and `size`.
pub fn widget_rect(widget: &Mapping) -> Option<[f32; 4]> {
    for key in ["box", "area"] {
        if let Some(seq) = widget.get(key).and_then(Value::as_sequence) {
            if seq.len() >= 4 {
                let v: Vec<f32> = seq
                    .iter()
                    .take(4)
                    .filter_map(number)
                    .map(|n| n as f32)
                    .collect();
                if v.len() == 4 {
                    return Some([v[0], v[1], v[2], v[3]]);
                }
            }
        }
    }
    let x = widget.get("x").and_then(number)? as f32;
    let y = widget.get("y").and_then(number)? as f32;
    let size = widget.get("size").and_then(number).unwrap_or(16.0) as f32;
    let h = widget.get("size_y").and_then(number).unwrap_or(size as f64) as f32;
    let ty = widget.get("type").and_then(Value::as_str).unwrap_or("");
    let count = if ty == "data" {
        let digits = widget.get("digits").and_then(number).unwrap_or(4.0);
        let unit = widget
            .get("unit")
            .and_then(Value::as_str)
            .map(|s| s.chars().count())
            .unwrap_or(0);
        digits + unit as f64
    } else {
        widget
            .get("length")
            .and_then(number)
            .or_else(|| {
                widget
                    .get("text")
                    .and_then(Value::as_str)
                    .map(|s| s.chars().count() as f64)
            })
            .unwrap_or(8.0)
    };
    let w = (size * count.max(1.0) as f32).max(8.0);
    Some([x, y, x + w, y + h.max(8.0)])
}

/// Moves a widget by `(dx, dy)`: `box`/`area` and `x`/`y` all move, because a text
/// widget draws at `x`/`y` but is clicked through its `box`.
pub fn translate_widget(widget: &mut Mapping, dx: f64, dy: f64) {
    for key in ["box", "area"] {
        if let Some(seq) = widget.get_mut(key).and_then(Value::as_sequence_mut) {
            if seq.len() >= 4 {
                for (i, item) in seq.iter_mut().take(4).enumerate() {
                    add_number(item, if i % 2 == 0 { dx } else { dy });
                }
            }
        }
    }
    for (key, delta) in [("x", dx), ("y", dy)] {
        if let Some(v) = widget.get_mut(key) {
            add_number(v, delta);
        }
    }
}

/// Reads a YAML number as `f64`.
pub fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n
            .as_f64()
            .or_else(|| n.as_i64().map(|v| v as f64))
            .or_else(|| n.as_u64().map(|v| v as f64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// Writes a whole number back as an integer if the value already was one.
pub fn set_number(value: &mut Value, n: f64) {
    let integral = n.fract() == 0.0;
    *value = if integral {
        Value::Number(Number::from(n as i64))
    } else {
        Value::Number(Number::from(n))
    };
}

fn add_number(value: &mut Value, delta: f64) {
    if let Some(n) = number(value) {
        set_number(value, n + delta);
    }
}

fn key_str(key: &Value) -> String {
    match key {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => format!("{other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEMO: &str = include_str!("../demo/project.yaml");

    #[test]
    fn demo_roundtrip_keeps_unknown_fields() {
        let path =
            std::env::temp_dir().join(format!("dgus-studio-roundtrip-{}.yaml", std::process::id()));
        let mut doc = Document::from_str(&path, DEMO).unwrap();
        let pages = doc.pages().len();
        assert!(pages >= 1);

        let added = doc.add_page();
        assert_eq!(doc.pages().len(), pages + 1);
        assert_eq!(doc.page_id(added), 2);

        let copy = doc.duplicate_page(0).unwrap();
        assert_eq!(doc.pages().len(), pages + 2);
        assert_eq!(doc.page_id(copy), 3);
        assert!(doc.delete_page(copy));
        assert!(doc.delete_page(added));

        let sel = Selection {
            page: 0,
            kind: WidgetKind::Display,
            index: 0,
        };
        let widget = doc.widget_mut(sel).unwrap();
        widget.insert("color".into(), Value::String("#123456".into()));
        assert_eq!(
            doc.widget(sel)
                .unwrap()
                .get("color")
                .and_then(Value::as_str),
            Some("#123456")
        );

        doc.root
            .as_mapping_mut()
            .unwrap()
            .insert("custom_key".into(), Value::String("kept".into()));
        let text = doc.yaml().unwrap();
        assert!(text.contains("custom_key"));
        doc.save().unwrap();

        let reloaded = Document::load(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            reloaded.root.get("custom_key").and_then(Value::as_str),
            Some("kept")
        );
        assert_eq!(reloaded.pages().len(), pages);
        assert_eq!(reloaded.page_id(0), 0);
    }

    #[test]
    fn widget_operations_and_geometry() {
        let mut doc = Document::from_str("demo/project.yaml", DEMO).unwrap();
        let mut text = Mapping::new();
        text.insert("type".into(), Value::String("text".into()));
        text.insert("x".into(), Value::Number(10.into()));
        text.insert("y".into(), Value::Number(20.into()));
        let before_count = doc.widgets(0, WidgetKind::Display).len();
        let sel = doc
            .add_widget(0, WidgetKind::Display, text)
            .expect("add widget");
        assert_eq!(doc.widgets(0, WidgetKind::Display).len(), before_count + 1);
        let rect = widget_rect(doc.widget(sel).unwrap()).unwrap();
        assert_eq!((rect[0], rect[1]), (10.0, 20.0));

        translate_widget(doc.widget_mut(sel).unwrap(), 5.0, -2.0);
        assert_eq!(
            doc.widget(sel).unwrap().get("x").and_then(number),
            Some(15.0)
        );
        let boxed = Selection {
            page: 0,
            kind: WidgetKind::Display,
            index: 0,
        };
        let original = doc.widget(boxed).unwrap();
        let x0 = original.get("x").and_then(number).unwrap();
        let b0 = original.get("box").and_then(Value::as_sequence).unwrap()[1]
            .as_f64()
            .unwrap();
        translate_widget(doc.widget_mut(boxed).unwrap(), 5.0, -2.0);
        let after = doc.widget(boxed).unwrap();
        assert_eq!(after.get("x").and_then(number), Some(x0 + 5.0));
        assert_eq!(
            after.get("box").and_then(Value::as_sequence).unwrap()[1]
                .as_f64()
                .unwrap(),
            b0 - 2.0
        );
        assert_eq!(
            doc.widget(sel).unwrap().get("y").and_then(number),
            Some(18.0)
        );

        let copy = doc.duplicate_widget(sel).unwrap();
        assert_eq!(copy.index, sel.index + 1);
        assert!(doc.delete_widget(sel));
        assert_eq!(doc.widgets(0, WidgetKind::Display).len(), before_count + 1);
    }
}
