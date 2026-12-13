//! egui editor: page tree, preview with overlays, inspector, build, flash and live panel.

use crate::doc::{self, Document, Selection, WidgetKind};
use crate::preview::Preview;
use dwin::adv::spec;
use dwin::serial_transport::SerialTransport;
use dwin::Display;
use eframe::egui::{
    self, Align2, Color32, DragValue, FontId, Key, PointerButton, Pos2, Rect, RichText, Sense,
    Stroke, StrokeKind, TextEdit, Vec2,
};
use serde_yaml::{Mapping, Value};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::time::{Duration, Instant};

const ACCENT: Color32 = Color32::from_rgb(90, 160, 235);
const SELECTED: Color32 = Color32::from_rgb(255, 210, 70);

struct Live {
    dev: Display<SerialTransport>,
    version: String,
    resolution: String,
    page: String,
    flash: String,
}

impl Live {
    fn refresh(&mut self) -> Vec<String> {
        let mut lines = Vec::new();
        match self.dev.version() {
            Ok((ctp, gui, os)) => {
                self.version = format!("CTP {ctp}, GUI {gui}, OS {os}");
                lines.push(format!("version: {}", self.version));
            }
            Err(e) => lines.push(format!("version: {e}")),
        }
        match self.dev.resolution() {
            Ok((w, h)) => {
                self.resolution = format!("{w} x {h}");
                lines.push(format!("resolution: {}", self.resolution));
            }
            Err(e) => lines.push(format!("resolution: {e}")),
        }
        match self.dev.page() {
            Ok(page) => {
                self.page = page.to_string();
                lines.push(format!("page: {page}"));
            }
            Err(e) => lines.push(format!("page: {e}")),
        }
        match self.dev.read_vp(0x00AA, 1) {
            Ok(w) => {
                self.flash = format!("{:#06x}", w[0]);
                lines.push(format!("VP 0x00AA: {}", self.flash));
            }
            Err(e) => lines.push(format!("VP 0x00AA: {e}")),
        }
        lines
    }
}

struct Picker {
    dir: PathBuf,
}

pub struct Studio {
    doc: Option<Document>,
    page: usize,
    selection: Option<Selection>,
    drag: Option<Selection>,
    path_input: String,
    log: Vec<String>,
    status: String,
    unsaved: bool,
    zoom: f32,
    pan: Vec2,
    preview: Preview,
    dirty_since: Option<Instant>,
    picker: Option<Picker>,
    port: String,
    baud: u32,
    image_mb: usize,
    font_path: String,
    font_id: u16,
    font_w: u16,
    font_h: u16,
    flash_rx: Option<Receiver<String>>,
    live: Option<Live>,
    vp: String,
    vp_words: String,
}

impl Studio {
    pub fn new(project: Option<String>) -> Self {
        let port = if cfg!(windows) {
            "COM3".to_string()
        } else {
            "/dev/ttyUSB0".to_string()
        };
        let mut studio = Studio {
            doc: None,
            page: 0,
            selection: None,
            drag: None,
            path_input: project.clone().unwrap_or_default(),
            log: Vec::new(),
            status: "ready".into(),
            unsaved: false,
            zoom: 1.0,
            pan: Vec2::ZERO,
            preview: Preview::default(),
            dirty_since: None,
            picker: None,
            port,
            baud: 115200,
            image_mb: 64,
            font_path: if cfg!(windows) {
                r"C:\Windows\Fonts\consola.ttf".to_string()
            } else {
                String::new()
            },
            font_id: 30,
            font_w: 14,
            font_h: 16,
            flash_rx: None,
            live: None,
            vp: "0x1000".into(),
            vp_words: "1".into(),
        };
        studio.log_line("dgus-studio: open a project.yaml to start.");
        if project.is_some() {
            studio.open();
        }
        studio
    }

    fn log_line(&mut self, text: impl Into<String>) {
        let text = text.into();
        self.status = text.clone();
        self.log.push(text);
        if self.log.len() > 600 {
            let drop = self.log.len() - 600;
            self.log.drain(..drop);
        }
    }

    fn marked_dirty(&mut self) {
        self.unsaved = true;
        self.dirty_since = Some(Instant::now());
    }

    fn open(&mut self) {
        if self.path_input.trim().is_empty() {
            self.log_line("open: enter a project.yaml path first");
            return;
        }
        let path = PathBuf::from(self.path_input.trim());
        match Document::load(&path) {
            Ok(doc) => {
                self.path_input = doc.path.display().to_string();
                self.doc = Some(doc);
                self.page = 0;
                self.selection = None;
                self.drag = None;
                self.preview.clear();
                self.unsaved = false;
                self.dirty_since = Some(Instant::now());
                self.log_line(format!("opened {}", self.path_input));
            }
            Err(e) => self.log_line(format!("open: {e}")),
        }
    }

    fn open_picker(&mut self) {
        let base = self
            .doc
            .as_ref()
            .and_then(|doc| doc.path.parent().map(PathBuf::from))
            .or_else(|| {
                let path = self.path_input.trim();
                (!path.is_empty())
                    .then(|| PathBuf::from(path))
                    .and_then(|path| path.parent().map(PathBuf::from))
            })
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));
        self.picker = Some(Picker { dir: base });
    }

    fn picker_ui(&mut self, ctx: &egui::Context) {
        let Some(mut picker) = self.picker.take() else {
            return;
        };
        let mut keep = true;
        let mut chosen = None;
        egui::Window::new("Open project")
            .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
            .collapsible(false)
            .resizable(true)
            .default_width(560.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if ui.button("Up").clicked() {
                        if let Some(parent) = picker.dir.parent() {
                            picker.dir = parent.to_path_buf();
                        }
                    }
                    ui.label(picker.dir.display().to_string());
                });
                ui.separator();
                let mut entries = Vec::new();
                if let Ok(read) = std::fs::read_dir(&picker.dir) {
                    for entry in read.flatten() {
                        let path = entry.path();
                        let is_dir = path.is_dir();
                        let is_yaml = path
                            .extension()
                            .and_then(|e| e.to_str())
                            .map(|e| matches!(e.to_ascii_lowercase().as_str(), "yaml" | "yml"))
                            .unwrap_or(false);
                        if !is_dir && !is_yaml {
                            continue;
                        }
                        let name = entry.file_name().to_string_lossy().to_string();
                        entries.push((!is_dir, name, path));
                    }
                }
                entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for (is_file, name, path) in entries {
                            let label = if is_file {
                                name
                            } else {
                                format!("[dir] {name}")
                            };
                            if ui.button(label).clicked() {
                                if is_file {
                                    chosen = Some(path);
                                } else {
                                    picker.dir = path;
                                }
                            }
                        }
                    });
                ui.separator();
                if ui.button("Cancel").clicked() {
                    keep = false;
                }
            });
        if let Some(path) = chosen {
            self.path_input = path.display().to_string();
            self.open();
        } else if keep {
            self.picker = Some(picker);
        }
    }

    fn new_project(&mut self) {
        let mut path = self.path_input.trim().to_string();
        if path.is_empty() {
            path = "project.yaml".into();
        }
        if std::path::Path::new(&path).exists() {
            self.log_line(format!("new: {path} already exists; choose another path"));
            return;
        }
        let text = r#"project:
  name: untitled
  version: 1
  screen:
    width: 480
    height: 320
  direction: 0
  background_icl: 32
pages:
- id: 0
  display: []
  touch: []
"#;
        match Document::from_str(&path, text) {
            Ok(doc) => {
                self.path_input = path;
                self.doc = Some(doc);
                self.page = 0;
                self.selection = None;
                self.drag = None;
                self.preview.clear();
                self.unsaved = true;
                self.dirty_since = Some(Instant::now());
                self.log_line("new project; add a background, widgets and press Save");
            }
            Err(e) => self.log_line(format!("new: {e}")),
        }
    }

    fn save(&mut self) {
        let res = self.doc.as_ref().map(Document::save);
        match res {
            Some(Ok(())) => {
                self.unsaved = false;
                self.log_line("saved; canonical YAML (comments are not preserved)");
            }
            Some(Err(e)) => self.log_line(format!("save: {e}")),
            None => self.log_line("save: no project open"),
        }
    }

    fn build(&mut self) {
        let res = self.doc.as_ref().map(crate::build::build);
        match res {
            Some(Ok(files)) => {
                self.log_line(format!("build: {} files in out/DWIN_SET", files.len()));
            }
            Some(Err(e)) => {
                for line in e.lines() {
                    self.log_line(format!("build: {line}"));
                }
            }
            None => self.log_line("build: no project open"),
        }
    }

    fn make_image(&mut self) {
        let res = self
            .doc
            .as_ref()
            .map(|doc| crate::build::fat_image(doc, self.image_mb));
        match res {
            Some(Ok(path)) => self.log_line(format!("FAT image: {}", path.display())),
            Some(Err(e)) => self.log_line(format!("FAT image: {e}")),
            None => self.log_line("FAT image: no project open"),
        }
    }

    fn flash(&mut self) {
        if self.flash_rx.is_some() {
            self.log_line("flash: already running");
            return;
        }
        let Some(doc) = &self.doc else {
            self.log_line("flash: no project open");
            return;
        };
        let yaml = match crate::build::temp_yaml(doc) {
            Ok(path) => path,
            Err(e) => {
                self.log_line(format!("flash: {e}"));
                return;
            }
        };
        let port = self.port.clone();
        let baud = self.baud;
        let (tx, rx) = channel();
        self.flash_rx = Some(rx);
        self.log_line(format!("flash: opening {port} at {baud}"));
        std::thread::spawn(move || {
            let send = |line: String| {
                let _ = tx.send(line);
            };
            let project = match dwin::adv::Project::load(&yaml) {
                Ok(p) => p,
                Err(e) => return send(format!("flash: load: {e}")),
            };
            let transport = match SerialTransport::open(&port, baud) {
                Ok(t) => t,
                Err(e) => return send(format!("flash: {e}")),
            };
            let mut dev = Display::new(transport);
            let mut progress = |done: usize, total: usize| {
                send(format!("flash: {done}/{total} bytes"));
            };
            match dwin::adv::upload(&mut dev, &project, None, 20, Some(&mut progress)) {
                Ok(kept) => send(format!("flash: done; kept {} slots", kept.len())),
                Err(e) => send(format!("flash: failed: {e}")),
            }
        });
    }

    fn poll_flash(&mut self) {
        let Some(rx) = &self.flash_rx else {
            return;
        };
        let mut lines = Vec::new();
        let mut done = false;
        loop {
            match rx.try_recv() {
                Ok(line) => lines.push(line),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    done = true;
                    break;
                }
            }
        }
        if done {
            self.flash_rx = None;
        }
        for line in lines {
            self.log_line(line);
        }
    }

    fn connect(&mut self) {
        if self.live.is_some() {
            return;
        }
        match SerialTransport::open(&self.port, self.baud) {
            Ok(transport) => {
                let mut dev = Display::new(transport);
                dev.max_polls = 20;
                dev.retries = 1;
                let mut live = Live {
                    dev,
                    version: String::new(),
                    resolution: String::new(),
                    page: String::new(),
                    flash: String::new(),
                };
                let lines = live.refresh();
                self.live = Some(live);
                self.log_line(format!("connected: {} at {}", self.port, self.baud));
                for line in lines {
                    self.log_line(line);
                }
            }
            Err(e) => self.log_line(format!("connect: {e}")),
        }
    }

    fn disconnect(&mut self) {
        self.live = None;
        self.log_line("disconnected");
    }

    fn poll_live(&mut self, ctx: &egui::Context) {
        if self.live.is_none() {
            return;
        }
        let mut lines = Vec::new();
        if let Some(live) = &mut self.live {
            if let Ok(events) = live.dev.poll_events(2) {
                for event in events {
                    if let Some((state, x, y)) = event.touch_state() {
                        lines.push(format!(
                            "touch vp {:#06x}: state {state} at {x},{y}",
                            event.vp
                        ));
                    } else {
                        lines.push(format!("event vp {:#06x}: {:?}", event.vp, event.words));
                    }
                }
            }
        }
        for line in lines {
            self.log_line(line);
        }
        ctx.request_repaint_after(Duration::from_millis(150));
    }

    fn live_info(&mut self) {
        let Some(live) = &mut self.live else {
            self.log_line("live: not connected");
            return;
        };
        let lines = live.refresh();
        for line in lines {
            self.log_line(line);
        }
    }

    fn live_step(&mut self, delta: isize) {
        let ids: Vec<u16> = self
            .doc
            .as_ref()
            .map(|doc| (0..doc.pages().len()).map(|i| doc.page_id(i)).collect())
            .unwrap_or_default();
        let Some(live) = &mut self.live else {
            self.log_line("live: not connected");
            return;
        };
        if ids.is_empty() {
            self.log_line("live: project has no pages");
            return;
        }
        let current = live.dev.page().unwrap_or(ids[0]);
        let pos = ids.iter().position(|&id| id == current).unwrap_or(0) as isize;
        let next = pos + delta;
        let next = if delta < 0 {
            next.max(0)
        } else {
            next.min(ids.len() as isize - 1)
        };
        let target = ids[next as usize];
        match live.dev.set_page(target) {
            Ok(()) => {
                live.page = target.to_string();
                self.log_line(format!("live: page {target}"));
            }
            Err(e) => self.log_line(format!("live: page {target}: {e}")),
        }
    }

    fn live_read(&mut self) {
        let parsed = parse_vp(&self.vp).and_then(|vp| {
            let count = parse_words(&self.vp_words)
                .ok()
                .and_then(|w| w.first().copied())
                .unwrap_or(1)
                .max(1) as usize;
            Ok((vp, count))
        });
        let (vp, count) = match parsed {
            Ok(v) => v,
            Err(e) => {
                self.log_line(format!("read: {e}"));
                return;
            }
        };
        let Some(live) = &mut self.live else {
            self.log_line("read: not connected");
            return;
        };
        match live.dev.read_vp(vp, count) {
            Ok(words) => {
                let text = words
                    .iter()
                    .map(|w| format!("{w} (0x{w:04x})"))
                    .collect::<Vec<_>>()
                    .join(", ");
                self.log_line(format!("read VP {vp:#06x}: {text}"));
            }
            Err(e) => self.log_line(format!("read VP {vp:#06x}: {e}")),
        }
    }

    fn live_write(&mut self) {
        let parsed = parse_vp(&self.vp).and_then(|vp| {
            let words = parse_words(&self.vp_words)?;
            if words.is_empty() {
                return Err("no words".into());
            }
            Ok((vp, words))
        });
        let (vp, words) = match parsed {
            Ok(v) => v,
            Err(e) => {
                self.log_line(format!("write: {e}"));
                return;
            }
        };
        let Some(live) = &mut self.live else {
            self.log_line("write: not connected");
            return;
        };
        match live.dev.write_vp(vp, &words) {
            Ok(()) => self.log_line(format!("wrote VP {vp:#06x}: {words:?}")),
            Err(e) => self.log_line(format!("write VP {vp:#06x}: {e}")),
        }
    }

    fn live_curves(&mut self) {
        let result = {
            let Some(live) = &mut self.live else {
                self.log_line("curves: not connected");
                return;
            };
            let a: Vec<u16> = (0..64)
                .map(|i| {
                    let t = i as f32 / 63.0 * std::f32::consts::TAU;
                    ((t.sin() * 0.5 + 0.5) * 1000.0) as u16
                })
                .collect();
            let b: Vec<u16> = (0..64)
                .map(|i| {
                    let t = i as f32 / 63.0 * std::f32::consts::TAU + 1.5;
                    ((t.cos() * 0.5 + 0.5) * 1000.0) as u16
                })
                .collect();
            let mut result = Vec::new();
            match live.dev.write_curve(0x01, &a) {
                Ok(()) => result.push("curve 0: 64 samples".to_string()),
                Err(e) => result.push(format!("curve 0: {e}")),
            }
            match live.dev.write_curve(0x02, &b) {
                Ok(()) => result.push("curve 1: 64 samples".to_string()),
                Err(e) => result.push(format!("curve 1: {e}")),
            }
            result
        };
        for line in result {
            self.log_line(line);
        }
    }

    fn sync_preview(&mut self, ctx: &egui::Context) {
        let id = self.doc.as_ref().map(|doc| doc.page_id(self.page));
        if let Some(id) = id {
            if self.preview.page != Some(id) && self.preview.has_dir() {
                self.preview.load(ctx, id);
            }
        }
    }

    fn rebuild_preview(&mut self, ctx: &egui::Context) {
        let page = self.page;
        let res = {
            let Some(doc) = &self.doc else {
                return;
            };
            let id = doc.page_id(page);
            self.preview.rebuild(ctx, doc, id)
        };
        match res {
            Ok(()) => {
                self.log_line("preview rebuilt");
            }
            Err(e) => {
                self.preview.error = e.clone();
                for line in e.lines() {
                    self.log_line(format!("preview: {line}"));
                }
            }
        }
    }

    fn tick(&mut self, ctx: &egui::Context) {
        // A freshly opened project has no preview directory; build it on the
        // first frame instead of showing "no preview" until the user clicks.
        let needs_initial =
            self.doc.is_some() && self.preview.page.is_none() && self.preview.error.is_empty();
        if let Some(since) = self.dirty_since {
            if self.drag.is_none()
                && (needs_initial || since.elapsed() >= Duration::from_millis(400))
            {
                self.dirty_since = None;
                self.rebuild_preview(ctx);
            } else {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
    }

    fn select_page(&mut self, page: usize) {
        self.page = page;
        self.selection = None;
        self.drag = None;
    }

    fn hit_test(&self, at: Pos2) -> Option<Selection> {
        let doc = self.doc.as_ref()?;
        for kind in [WidgetKind::Display, WidgetKind::Touch] {
            let widgets = doc.widgets(self.page, kind);
            for index in (0..widgets.len()).rev() {
                let Some(widget) = widgets[index].as_mapping() else {
                    continue;
                };
                let Some(r) = doc::widget_rect(widget) else {
                    continue;
                };
                if at.x >= r[0] && at.x <= r[2] && at.y >= r[1] && at.y <= r[3] {
                    return Some(Selection {
                        page: self.page,
                        kind,
                        index,
                    });
                }
            }
        }
        None
    }

    fn toolbar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.strong(concat!("dgus-studio ", env!("CARGO_PKG_VERSION")));
            ui.separator();
            ui.label("Project");
            ui.add(
                TextEdit::singleline(&mut self.path_input)
                    .desired_width(340.0)
                    .hint_text("path to project.yaml"),
            );
            if ui.button("New").clicked() {
                self.new_project();
            }
            if ui.button("Open…").clicked() {
                self.open_picker();
            }
            let has_doc = self.doc.is_some();
            if ui.add_enabled(has_doc, egui::Button::new("Save")).clicked() {
                self.save();
            }
            if ui
                .add_enabled(has_doc, egui::Button::new("Build"))
                .clicked()
            {
                self.build();
            }
            if ui
                .add_enabled(has_doc, egui::Button::new("FAT image"))
                .clicked()
            {
                self.make_image();
            }
            ui.label("MB");
            ui.add(DragValue::new(&mut self.image_mb).range(8..=4096));
            ui.separator();
            if ui
                .add_enabled(has_doc, egui::Button::new("Flash"))
                .clicked()
            {
                self.flash();
            }
            ui.label("port");
            ui.add(TextEdit::singleline(&mut self.port).desired_width(110.0));
            ui.label("baud");
            ui.add(DragValue::new(&mut self.baud).speed(100.0));
            ui.separator();
            if let Some(doc) = &self.doc {
                ui.label(format!("{}", doc.path.display()));
                if let Some(version) = doc.project_version() {
                    ui.label(format!("project v{version}"));
                }
                if self.unsaved {
                    ui.colored_label(Color32::from_rgb(230, 180, 80), "unsaved");
                }
            }
        });
    }

    fn left_panel(&mut self, ui: &mut egui::Ui) {
        ui.heading("Pages");
        ui.horizontal(|ui| {
            if ui.button("Add").clicked() {
                if let Some(doc) = &mut self.doc {
                    let page = doc.add_page();
                    self.select_page(page);
                    self.marked_dirty();
                }
            }
            let has_doc = self.doc.is_some();
            if ui
                .add_enabled(has_doc, egui::Button::new("Duplicate"))
                .clicked()
            {
                if let Some(doc) = &mut self.doc {
                    if let Some(page) = doc.duplicate_page(self.page) {
                        self.select_page(page);
                        self.marked_dirty();
                    }
                }
            }
            if ui
                .add_enabled(has_doc, egui::Button::new("Delete"))
                .clicked()
            {
                if let Some(doc) = &mut self.doc {
                    if doc.delete_page(self.page) {
                        self.page = self.page.min(doc.pages().len().saturating_sub(1));
                        self.selection = None;
                        self.marked_dirty();
                    }
                }
            }
        });
        ui.separator();

        let pages: Vec<(usize, u16)> = self
            .doc
            .as_ref()
            .map(|doc| {
                (0..doc.pages().len())
                    .map(|i| (i, doc.page_id(i)))
                    .collect()
            })
            .unwrap_or_default();
        egui::ScrollArea::vertical()
            .id_salt("pages")
            .max_height(220.0)
            .show(ui, |ui| {
                for (index, id) in pages {
                    let label = format!("Page {index}  (id {id})");
                    if ui.selectable_label(self.page == index, label).clicked() {
                        self.select_page(index);
                    }
                }
            });
        ui.separator();

        let (page_id, page_image, backgrounds) = match &self.doc {
            Some(doc) => (
                doc.page_id(self.page),
                doc.page_image(self.page).to_string(),
                doc.backgrounds(),
            ),
            None => (0, String::new(), Vec::new()),
        };
        if self.doc.is_some() {
            ui.heading(format!("Page {} / id {page_id}", self.page));
            let mut image = page_image;
            ui.horizontal(|ui| {
                ui.label("image");
                if ui
                    .add(
                        TextEdit::singleline(&mut image)
                            .desired_width(190.0)
                            .hint_text("assets/bg.png"),
                    )
                    .changed()
                {
                    if let Some(doc) = &mut self.doc {
                        doc.set_page_image(self.page, image.trim());
                    }
                    self.marked_dirty();
                }
            });
            if !backgrounds.is_empty() {
                egui::ComboBox::from_id_salt("backgrounds")
                    .selected_text("library background")
                    .show_ui(ui, |ui| {
                        for (id, path) in &backgrounds {
                            if ui
                                .selectable_label(false, format!("{id}: {path}"))
                                .clicked()
                            {
                                if let Some(doc) = &mut self.doc {
                                    doc.set_page_image(self.page, path);
                                }
                                self.marked_dirty();
                            }
                        }
                    });
            }
        }

        self.image_settings_ui(ui);
        self.fonts_ui(ui);

        ui.separator();
        ui.horizontal(|ui| {
            ui.heading("Widgets");
            if ui.button("+ text").clicked() {
                self.add_text_widget();
            }
            if ui.button("+ data").clicked() {
                self.add_data_widget();
            }
            let mut picked: Option<(WidgetKind, String)> = None;
            egui::ComboBox::from_id_salt("add-widget-type")
                .selected_text("+ more…")
                .show_ui(ui, |ui| {
                    for (name, _) in spec::display_types() {
                        if ui.selectable_label(false, format!("D  {name}")).clicked() {
                            picked = Some((WidgetKind::Display, name.clone()));
                        }
                    }
                    for (name, _) in spec::touch_types() {
                        if ui.selectable_label(false, format!("T  {name}")).clicked() {
                            picked = Some((WidgetKind::Touch, name.clone()));
                        }
                    }
                });
            if let Some((kind, name)) = picked {
                self.add_widget_kind(kind, &name);
            }
        });
        let has_selection = self.selection.is_some();
        ui.horizontal(|ui| {
            if ui
                .add_enabled(has_selection, egui::Button::new("Duplicate"))
                .clicked()
            {
                self.duplicate_widget();
            }
            if ui
                .add_enabled(has_selection, egui::Button::new("Delete"))
                .clicked()
            {
                self.delete_widget();
            }
        });

        egui::ScrollArea::vertical()
            .id_salt("widgets")
            .show(ui, |ui| {
                self.widget_tree(ui, WidgetKind::Display, "Display");
                self.widget_tree(ui, WidgetKind::Touch, "Touch");
            });
    }

    fn widget_tree(&mut self, ui: &mut egui::Ui, kind: WidgetKind, title: &str) {
        let labels: Vec<String> = self
            .doc
            .as_ref()
            .map(|doc| {
                (0..doc.widgets(self.page, kind).len())
                    .map(|i| doc.widget_label(self.page, kind, i))
                    .collect()
            })
            .unwrap_or_default();
        egui::CollapsingHeader::new(format!("{title} ({})", labels.len()))
            .default_open(true)
            .show(ui, |ui| {
                for (index, label) in labels.iter().enumerate() {
                    let selected = self.selection
                        == Some(Selection {
                            page: self.page,
                            kind,
                            index,
                        });
                    if ui.selectable_label(selected, label).clicked() {
                        self.selection = Some(Selection {
                            page: self.page,
                            kind,
                            index,
                        });
                        self.drag = None;
                    }
                }
            });
    }

    fn default_text_widget(&self) -> Mapping {
        let mut widget = Mapping::new();
        widget.insert("type".into(), Value::String("text".into()));
        if let Some(doc) = &self.doc {
            if let Some(key) = doc.default_language_key() {
                widget.insert("lang".into(), Value::String(key));
            }
        }
        let (font, width, height) = self
            .doc
            .as_ref()
            .and_then(Document::first_font)
            .unwrap_or((0, 16, 16));
        widget.insert("x".into(), Value::Number(16.into()));
        widget.insert("y".into(), Value::Number(16.into()));
        widget.insert("color".into(), Value::String("#ffffff".into()));
        widget.insert("lib".into(), Value::Number(font.into()));
        widget.insert("size".into(), Value::Number(width.into()));
        widget.insert("size_y".into(), Value::Number(height.into()));
        widget.insert("length".into(), Value::Number(20.into()));
        widget.insert(
            "box".into(),
            Value::Sequence(vec![
                Value::Number(16.into()),
                Value::Number(16.into()),
                Value::Number((16 + i64::from(width) * 20).into()),
                Value::Number((16 + i64::from(height) + 4).into()),
            ]),
        );
        widget
    }

    fn add_text_widget(&mut self) {
        let widget = self.default_text_widget();
        if let Some(doc) = &mut self.doc {
            if let Some(sel) = doc.add_widget(self.page, WidgetKind::Display, widget) {
                self.selection = Some(sel);
            }
        }
        self.marked_dirty();
    }

    fn add_data_widget(&mut self) {
        let mut widget = Mapping::new();
        widget.insert("type".into(), Value::String("data".into()));
        widget.insert("vp".into(), Value::Number(0x6400u32.into()));
        widget.insert("x".into(), Value::Number(16.into()));
        widget.insert("y".into(), Value::Number(56.into()));
        widget.insert("color".into(), Value::String("#ffffff".into()));
        widget.insert("size".into(), Value::Number(24.into()));
        widget.insert("digits".into(), Value::Number(4.into()));
        if let Some(doc) = &mut self.doc {
            if let Some(sel) = doc.add_widget(self.page, WidgetKind::Display, widget) {
                self.selection = Some(sel);
            }
        }
        self.marked_dirty();
    }

    fn generic_widget(kind: WidgetKind, name: &str, page: u16) -> Mapping {
        let entry = match kind {
            WidgetKind::Display => spec::display_types().get(name),
            WidgetKind::Touch => spec::touch_types().get(name),
        };
        let mut widget = Mapping::new();
        widget.insert("type".into(), Value::String(name.to_string()));
        if kind == WidgetKind::Touch && matches!(name, "key" | "basic") {
            widget.insert(
                "area".into(),
                Value::Sequence(vec![
                    Value::Number(16.into()),
                    Value::Number(16.into()),
                    Value::Number(96.into()),
                    Value::Number(64.into()),
                ]),
            );
            widget.insert("page".into(), Value::Number(page.into()));
            return widget;
        }
        let Some(entry) = entry else {
            return widget;
        };
        for field in &entry.fields {
            if field.name.is_empty() || widget.contains_key(&field.name) {
                continue;
            }
            let value = match field.kind.as_str() {
                "area" => Value::Sequence(vec![
                    Value::Number(16.into()),
                    Value::Number(16.into()),
                    Value::Number(96.into()),
                    Value::Number(64.into()),
                ]),
                "text" => Value::String(String::new()),
                _ if field.name == "x" => Value::Number(16.into()),
                _ if field.name == "y" => Value::Number(56.into()),
                _ if field.name == "vp" || field.name.ends_with("_vp") => {
                    Value::Number(0x6400u32.into())
                }
                _ if field.name == "pic_id" => Value::Number(page.into()),
                _ if matches!(field.name.as_str(), "pic_next" | "pic_on") => {
                    Value::Number(0xFF00u32.into())
                }
                _ if field.name == "key_code" || field.name == "key" => {
                    Value::Number(0x31u32.into())
                }
                _ if field.name == "v_max" || field.name == "v_end" => Value::Number(100u32.into()),
                _ if field.name == "adj_step" => Value::Number(1u32.into()),
                _ if field.name == "color" || field.name.ends_with("_color") => {
                    Value::Number(0xFFFFu32.into())
                }
                _ => Value::Number(0u32.into()),
            };
            widget.insert(Value::String(field.name.clone()), value);
        }
        widget
    }

    fn image_settings_ui(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = &self.doc else {
            return;
        };
        let mut quality = doc.project_number("jpeg_quality", 90).clamp(1, 100) as u32;
        let mut icons = doc
            .project_number("jpeg_quality_icons", quality as u64)
            .clamp(1, 100) as u32;
        let mut min = doc.project_number("jpeg_min_quality", 60).clamp(1, 100) as u32;
        let mut limit = doc.project_string("image_limit", "t5l1");
        if limit != "t5l2" {
            limit = "t5l1".into();
        }
        let mut auto_split = doc.project_bool("auto_split", false);
        let mut changed = false;
        egui::CollapsingHeader::new("Image compression")
            .default_open(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("JPEG q");
                    changed |= ui
                        .add(DragValue::new(&mut quality).range(1..=100))
                        .changed();
                    ui.label("icons");
                    changed |= ui.add(DragValue::new(&mut icons).range(1..=100)).changed();
                    ui.label("min");
                    changed |= ui.add(DragValue::new(&mut min).range(1..=100)).changed();
                });
                ui.horizontal(|ui| {
                    ui.label("limit");
                    egui::ComboBox::from_id_salt("image-limit")
                        .selected_text(&limit)
                        .show_ui(ui, |ui| {
                            for value in ["t5l1", "t5l2"] {
                                if ui
                                    .selectable_value(&mut limit, value.to_string(), value)
                                    .clicked()
                                {
                                    changed = true;
                                }
                            }
                        });
                    changed |= ui.checkbox(&mut auto_split, "auto split").changed();
                });
            });
        if changed {
            if let Some(doc) = &mut self.doc {
                doc.set_project_number("jpeg_quality", quality as u64);
                doc.set_project_number("jpeg_quality_icons", icons as u64);
                doc.set_project_number("jpeg_min_quality", min as u64);
                doc.set_project_string("image_limit", &limit);
                doc.set_project_bool("auto_split", auto_split);
            }
            self.marked_dirty();
        }
    }

    fn fonts_ui(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = &self.doc else {
            return;
        };
        let fonts = doc.fonts();
        egui::CollapsingHeader::new("Fonts")
            .default_open(false)
            .show(ui, |ui| {
                for (id, file, w, h) in &fonts {
                    ui.small(format!("{id}: {file}  {w}x{h}"));
                }
                ui.horizontal(|ui| {
                    ui.label("TTF");
                    ui.add(
                        TextEdit::singleline(&mut self.font_path)
                            .desired_width(180.0)
                            .hint_text(r"C:\Windows\Fonts\consola.ttf"),
                    );
                });
                ui.horizontal(|ui| {
                    ui.label("id");
                    ui.add(DragValue::new(&mut self.font_id).range(1..=255));
                    ui.label("W");
                    ui.add(DragValue::new(&mut self.font_w).range(8..=64));
                    ui.label("H");
                    ui.add(DragValue::new(&mut self.font_h).range(8..=64));
                    if ui.button("Generate").clicked() {
                        self.generate_font();
                    }
                });
                ui.small("CP1251 1-bit library; writes assets/font<id>.bin and fonts:");
            });
    }

    fn generate_font(&mut self) {
        if let Some(doc) = &self.doc {
            let id = self.font_id as u64;
            let used = [
                doc.project_number("background_icl", 32),
                doc.project_number("background_icl2", 0),
                doc.project_number("icon_icl", 48),
            ];
            if used.contains(&id) {
                self.log_line(format!("font: id {id} is already used by an image library"));
                return;
            }
        }
        let path = self.font_path.trim();
        if path.is_empty() {
            self.log_line("font: enter a TTF path");
            return;
        }
        let ttf = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.log_line(format!("font: {path}: {e}"));
                return;
            }
        };
        let bytes = match dwin::adv::fonts::build_cp1251_font(&ttf, self.font_w, self.font_h) {
            Ok(bytes) => bytes,
            Err(e) => {
                self.log_line(format!("font: {e}"));
                return;
            }
        };
        let Some(doc) = &mut self.doc else {
            self.log_line("font: no project open");
            return;
        };
        let dir = crate::build::project_dir(doc).join("assets");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.log_line(format!("font: {}: {e}", dir.display()));
            return;
        }
        let relative = format!("assets/font{}.bin", self.font_id);
        let out = dir.join(format!("font{}.bin", self.font_id));
        if let Err(e) = std::fs::write(&out, &bytes) {
            self.log_line(format!("font: {}: {e}", out.display()));
            return;
        }
        doc.set_font(self.font_id, &relative, self.font_w, self.font_h);
        self.marked_dirty();
        self.log_line(format!(
            "font: {} bytes -> {}; add it to a text widget's lib field",
            bytes.len(),
            relative
        ));
    }

    fn add_widget_kind(&mut self, kind: WidgetKind, name: &str) {
        if kind == WidgetKind::Display && name == "text" {
            self.add_text_widget();
            return;
        }
        if kind == WidgetKind::Display && name == "data" {
            self.add_data_widget();
            return;
        }
        let page = self.doc.as_ref().map(|d| d.page_id(self.page)).unwrap_or(0);
        let widget = Self::generic_widget(kind, name, page);
        if let Some(doc) = &mut self.doc {
            if let Some(sel) = doc.add_widget(self.page, kind, widget) {
                self.selection = Some(sel);
            }
        }
        self.marked_dirty();
        self.log_line(format!("added {name}; fill its fields in the inspector"));
    }

    fn duplicate_widget(&mut self) {
        let Some(sel) = self.selection else {
            return;
        };
        if let Some(doc) = &mut self.doc {
            if let Some(copy) = doc.duplicate_widget(sel) {
                self.selection = Some(copy);
                self.marked_dirty();
            }
        }
    }

    fn delete_widget(&mut self) {
        let Some(sel) = self.selection else {
            return;
        };
        if let Some(doc) = &mut self.doc {
            if doc.delete_widget(sel) {
                let count = doc.widgets(sel.page, sel.kind).len();
                self.selection = if count == 0 {
                    None
                } else {
                    Some(Selection {
                        index: sel.index.min(count - 1),
                        ..sel
                    })
                };
                self.marked_dirty();
            }
        }
    }

    fn right_panel(&mut self, ui: &mut egui::Ui) {
        egui::ScrollArea::vertical()
            .id_salt("right")
            .show(ui, |ui| {
                ui.heading("Inspector");
                self.inspector(ui);
                ui.separator();
                self.device_panel(ui);
            });
    }

    fn inspector(&mut self, ui: &mut egui::Ui) {
        let Some(sel) = self.selection else {
            ui.label("Select a widget in the tree or click its overlay.");
            return;
        };
        let title = self
            .doc
            .as_ref()
            .and_then(|doc| doc.widget(sel))
            .map(|w| {
                format!(
                    "{} #{} ({})",
                    w.get("type").and_then(Value::as_str).unwrap_or("?"),
                    sel.index,
                    sel.kind.key()
                )
            })
            .unwrap_or_else(|| "widget".into());
        ui.heading(title);

        let changed = {
            let Some(doc) = &mut self.doc else {
                return;
            };
            let Some(widget) = doc.widget_mut(sel) else {
                ui.label("Widget no longer exists.");
                return;
            };
            widget_fields(ui, widget)
        };
        if changed {
            self.marked_dirty();
        }
    }

    fn device_panel(&mut self, ui: &mut egui::Ui) {
        egui::CollapsingHeader::new("Device / live")
            .default_open(true)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label("Port");
                    ui.add(TextEdit::singleline(&mut self.port).desired_width(120.0));
                    ui.label("baud");
                    ui.add(DragValue::new(&mut self.baud).speed(100.0));
                });
                if self.live.is_some() {
                    if ui.button("Disconnect").clicked() {
                        self.disconnect();
                    }
                    let info = self.live.as_ref().map(|l| {
                        (
                            l.version.clone(),
                            l.resolution.clone(),
                            l.page.clone(),
                            l.flash.clone(),
                        )
                    });
                    if let Some((version, resolution, page, flash)) = info {
                        ui.label(format!("version: {version}"));
                        ui.label(format!("resolution: {resolution}"));
                        ui.label(format!("page: {page}"));
                        ui.label(format!("VP 0x00AA: {flash}"));
                    }
                    ui.horizontal(|ui| {
                        if ui.button("Info").clicked() {
                            self.live_info();
                        }
                        if ui.button("< Page").clicked() {
                            self.live_step(-1);
                        }
                        if ui.button("Page >").clicked() {
                            self.live_step(1);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("VP");
                        ui.add(TextEdit::singleline(&mut self.vp).desired_width(70.0));
                        ui.label("words");
                        ui.add(TextEdit::singleline(&mut self.vp_words).desired_width(110.0));
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Read").clicked() {
                            self.live_read();
                        }
                        if ui.button("Write").clicked() {
                            self.live_write();
                        }
                        if ui.button("2-curve demo").clicked() {
                            self.live_curves();
                        }
                    });
                } else if ui.button("Connect").clicked() {
                    self.connect();
                }
            });
    }

    fn central(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let page = self.page;
            if let Some(doc) = &self.doc {
                ui.label(format!("Page {page} / id {}", doc.page_id(page)));
                if doc.page_image(page).is_empty() {
                    ui.colored_label(
                        Color32::from_rgb(230, 180, 80),
                        "Add a page background and a font before preview/build",
                    );
                }
            } else {
                ui.label("No project");
            }
            if ui.button("Rebuild preview").clicked() {
                self.rebuild_preview(ui.ctx());
            }
            if ui.button("Reset view").clicked() {
                self.zoom = 1.0;
                self.pan = Vec2::ZERO;
            }
            ui.label(format!("zoom {:.0}%", self.zoom * 100.0));
            if self.preview.has_dir() {
                ui.small("preview: .dgus-studio-preview/preview");
            }
            if !self.preview.error.is_empty() {
                ui.colored_label(Color32::from_rgb(230, 110, 90), "preview error (see log)");
            }
        });

        let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
        painter.rect_filled(response.rect, 0.0, Color32::from_rgb(18, 18, 22));

        let (pw, ph) = self
            .doc
            .as_ref()
            .map(Document::screen)
            .unwrap_or((480.0, 320.0));
        let image_size = Vec2::new(pw * self.zoom, ph * self.zoom);
        let image_rect = Rect::from_center_size(response.rect.center() + self.pan, image_size);
        if let Some(texture) = &self.preview.texture {
            painter.image(
                texture.id(),
                image_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
        } else if self.doc.is_none() {
            painter.rect_filled(image_rect, 0.0, Color32::from_rgb(34, 34, 40));
            painter.text(
                image_rect.center() - Vec2::new(0.0, 12.0),
                Align2::CENTER_CENTER,
                "No project open",
                FontId::proportional(18.0),
                Color32::from_gray(190),
            );
            painter.text(
                image_rect.center() + Vec2::new(0.0, 14.0),
                Align2::CENTER_CENTER,
                "Type a project.yaml path above, then New or Open",
                FontId::proportional(13.0),
                Color32::from_gray(140),
            );
        } else {
            painter.rect_filled(image_rect, 0.0, Color32::from_rgb(34, 34, 40));
            painter.text(
                image_rect.center(),
                Align2::CENTER_CENTER,
                "no preview",
                FontId::proportional(16.0),
                Color32::from_gray(150),
            );
        }

        let to_screen = |x: f32, y: f32| {
            Pos2::new(
                image_rect.min.x + x * self.zoom,
                image_rect.min.y + y * self.zoom,
            )
        };
        self.paint_overlays(&painter, to_screen);

        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll != 0.0 {
                self.zoom = (self.zoom * (1.0 + scroll * 0.0015)).clamp(0.2, 8.0);
            }
        }
        if response.dragged_by(PointerButton::Secondary) {
            self.pan += response.drag_delta();
        }

        if response.clicked() {
            if let Some(pos) = response.interact_pointer_pos() {
                if image_rect.contains(pos) {
                    let page = Pos2::new(
                        (pos.x - image_rect.min.x) / self.zoom,
                        (pos.y - image_rect.min.y) / self.zoom,
                    );
                    self.selection = self.hit_test(page);
                }
            }
        }
        if response.drag_started_by(PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let page = Pos2::new(
                    (pos.x - image_rect.min.x) / self.zoom,
                    (pos.y - image_rect.min.y) / self.zoom,
                );
                self.selection = self.hit_test(page);
                self.drag = self.selection;
            }
        }
        if response.dragged_by(PointerButton::Primary) {
            if let Some(sel) = self.drag {
                let delta = response.drag_delta() / self.zoom;
                if let Some(doc) = &mut self.doc {
                    if let Some(widget) = doc.widget_mut(sel) {
                        doc::translate_widget(widget, delta.x as f64, delta.y as f64);
                    }
                }
                self.marked_dirty();
            }
        }
        if response.drag_stopped_by(PointerButton::Primary) && self.drag.take().is_some() {
            self.marked_dirty();
        }
    }

    fn paint_overlays(&self, painter: &egui::Painter, to_screen: impl Fn(f32, f32) -> Pos2) {
        let Some(doc) = &self.doc else {
            return;
        };
        for kind in [WidgetKind::Display, WidgetKind::Touch] {
            let widgets = doc.widgets(self.page, kind);
            for (index, widget) in widgets.iter().enumerate() {
                let Some(widget) = widget.as_mapping() else {
                    continue;
                };
                let Some(r) = doc::widget_rect(widget) else {
                    continue;
                };
                let rect = Rect::from_min_max(to_screen(r[0], r[1]), to_screen(r[2], r[3]));
                let selected = self.selection
                    == Some(Selection {
                        page: self.page,
                        kind,
                        index,
                    });
                let (width, color) = if selected {
                    (2.0, SELECTED)
                } else if kind == WidgetKind::Display {
                    (1.0, ACCENT)
                } else {
                    (1.0, Color32::from_rgb(120, 200, 130))
                };
                painter.rect_stroke(rect, 0.0, Stroke::new(width, color), StrokeKind::Outside);
                if selected {
                    painter.text(
                        rect.left_top() + Vec2::new(2.0, -14.0),
                        Align2::LEFT_BOTTOM,
                        format!(
                            "{} {}",
                            widget.get("type").and_then(Value::as_str).unwrap_or("?"),
                            index
                        ),
                        FontId::proportional(11.0),
                        SELECTED,
                    );
                }
            }
        }
    }

    fn log_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong("Log");
            if ui.button("Clear").clicked() {
                self.log.clear();
            }
            ui.label(&self.status);
            ui.separator();
            ui.small("Saving writes canonical YAML; comments are lost.");
        });
        egui::ScrollArea::vertical()
            .id_salt("log")
            .stick_to_bottom(true)
            .show(ui, |ui| {
                for line in &self.log {
                    ui.small(RichText::new(line).monospace());
                }
            });
    }
}

impl eframe::App for Studio {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let (new, open, save, build) = ui.ctx().input(|i| {
            let cmd = i.modifiers.command;
            (
                cmd && i.key_pressed(Key::N),
                cmd && i.key_pressed(Key::O),
                cmd && i.key_pressed(Key::S),
                cmd && i.key_pressed(Key::B),
            )
        });
        if new {
            self.new_project();
        }
        if open {
            self.open_picker();
        }
        if save {
            self.save();
        }
        if build {
            self.build();
        }
        self.picker_ui(ui.ctx());
        self.poll_flash();
        self.poll_live(ui.ctx());
        self.sync_preview(ui.ctx());

        egui::Panel::top("toolbar").show(ui, |ui| self.toolbar(ui));
        egui::Panel::bottom("log")
            .resizable(true)
            .default_size(140.0)
            .show(ui, |ui| self.log_panel(ui));
        egui::Panel::left("pages")
            .resizable(true)
            .default_size(280.0)
            .show(ui, |ui| self.left_panel(ui));
        egui::Panel::right("inspector")
            .resizable(true)
            .default_size(340.0)
            .show(ui, |ui| self.right_panel(ui));
        egui::CentralPanel::default().show(ui, |ui| self.central(ui));

        self.tick(ui.ctx());
    }
}

fn parse_vp(text: &str) -> Result<u16, String> {
    let text = text.trim();
    let value = if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16)
    } else {
        text.parse::<u32>()
    }
    .map_err(|_| format!("bad VP {text:?}"))?;
    if value > 0xFFFF {
        return Err(format!("VP {text:?} out of range"));
    }
    Ok(value as u16)
}

fn parse_words(text: &str) -> Result<Vec<u16>, String> {
    text.split(|c: char| c == ',' || c.is_whitespace())
        .filter(|part| !part.is_empty())
        .map(|part| {
            let value =
                if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
                    u16::from_str_radix(hex, 16)
                } else {
                    part.parse::<u16>()
                };
            value.map_err(|_| format!("bad word {part:?}"))
        })
        .collect()
}

fn edit_numeric(ui: &mut egui::Ui, value: &mut Value) -> bool {
    let Some(n) = doc::number(value) else {
        ui.label("not a number");
        return false;
    };
    let mut edited = n;
    let changed = ui
        .add(DragValue::new(&mut edited).speed(1.0).max_decimals(2))
        .changed();
    if changed {
        doc::set_number(value, edited);
    }
    changed
}

fn edit_scalar(ui: &mut egui::Ui, value: &mut Value) -> bool {
    match value {
        Value::String(text) => ui
            .add(TextEdit::singleline(text).desired_width(170.0))
            .changed(),
        Value::Bool(flag) => {
            let mut checked = *flag;
            let changed = ui.checkbox(&mut checked, "").changed();
            if changed {
                *flag = checked;
            }
            changed
        }
        Value::Number(_) => edit_numeric(ui, value),
        Value::Null => {
            ui.weak("null");
            false
        }
        other => {
            let text = serde_yaml::to_string(other).unwrap_or_default();
            ui.small(RichText::new(text.trim().replace('\n', " ")).weak());
            false
        }
    }
}

fn widget_fields(ui: &mut egui::Ui, widget: &mut Mapping) -> bool {
    let mut changed = false;

    if widget.contains_key("x") || widget.contains_key("y") {
        ui.horizontal(|ui| {
            ui.label("position");
            if let Some(value) = widget.get_mut("x") {
                ui.label("x");
                changed |= edit_numeric(ui, value);
            }
            if let Some(value) = widget.get_mut("y") {
                ui.label("y");
                changed |= edit_numeric(ui, value);
            }
        });
    }
    for key in ["box", "area"] {
        if let Some(seq) = widget.get_mut(key).and_then(Value::as_sequence_mut) {
            ui.horizontal(|ui| {
                ui.label(key);
                for (i, value) in seq.iter_mut().take(4).enumerate() {
                    let label = ["x1", "y1", "x2", "y2"][i.min(3)];
                    ui.label(label);
                    changed |= edit_numeric(ui, value);
                }
            });
        }
    }

    let keys: Vec<String> = widget
        .keys()
        .filter_map(|k| k.as_str().map(str::to_string))
        .collect();
    for key in keys {
        if matches!(key.as_str(), "x" | "y" | "box" | "area") {
            continue;
        }
        let Some(value) = widget.get_mut(&key) else {
            continue;
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new(&key).monospace());
            changed |= edit_scalar(ui, value);
        });
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn font_generate_writes_asset_and_entry() {
        let font = std::path::Path::new(r"C:\Windows\Fonts\consola.ttf");
        if !font.is_file() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("dgus-studio-font-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut studio = Studio::new(None);
        studio.path_input = dir.join("project.yaml").display().to_string();
        studio.new_project();
        studio.font_path = font.display().to_string();
        studio.font_id = 33;
        studio.font_w = 14;
        studio.font_h = 16;
        studio.generate_font();
        let bin = dir.join("assets").join("font33.bin");
        assert!(bin.is_file(), "font asset was not written");
        let doc = studio.doc.as_ref().unwrap();
        assert!(doc
            .fonts()
            .iter()
            .any(|(id, file, _, _)| *id == 33 && file == "assets/font33.bin"));
        studio.save();
        let reopened = Document::load(dir.join("project.yaml")).unwrap();
        assert!(reopened.fonts().iter().any(|(id, _, _, _)| *id == 33));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cp1251_font_generator_runs() {
        let path = std::path::Path::new(r"C:\Windows\Fonts\consola.ttf");
        let Ok(ttf) = std::fs::read(path) else {
            return;
        };
        let bytes = dwin::adv::fonts::build_cp1251_font(&ttf, 14, 16).unwrap();
        assert!(!bytes.is_empty());
        assert_eq!(bytes.len() % 16, 0);
    }

    #[test]
    fn image_settings_and_fonts_roundtrip() {
        let text = "project:\n  name: test\npages:\n- id: 0\n";
        let mut doc = Document::from_str("project.yaml", text).unwrap();
        doc.set_project_number("jpeg_quality", 80);
        doc.set_project_number("jpeg_min_quality", 55);
        doc.set_project_string("image_limit", "t5l2");
        doc.set_project_bool("auto_split", true);
        doc.set_font(31, "assets/font31.bin", 16, 18);
        let saved = doc.yaml().unwrap();
        let reopened = Document::from_str("project.yaml", &saved).unwrap();
        assert_eq!(reopened.project_number("jpeg_quality", 90), 80);
        assert_eq!(reopened.project_number("jpeg_min_quality", 60), 55);
        assert_eq!(reopened.project_string("image_limit", "t5l1"), "t5l2");
        assert!(reopened.project_bool("auto_split", false));
        assert_eq!(
            reopened.fonts(),
            vec![(31, "assets/font31.bin".into(), 16, 18)]
        );
    }

    #[test]
    fn generic_widgets_pack() {
        for name in spec::display_types().keys() {
            let widget = Studio::generic_widget(WidgetKind::Display, name, 0);
            if let Err(e) = dwin::adv::record::pack_display(&widget) {
                panic!("display {name}: {e}");
            }
        }
        for name in spec::touch_types().keys() {
            if name == "keyboard" {
                continue;
            }
            let widget = Studio::generic_widget(WidgetKind::Touch, name, 0);
            if let Err(e) = dwin::adv::record::pack_touch(&widget) {
                panic!("touch {name}: {e}");
            }
        }
    }

    #[test]
    fn new_project_creates_a_document() {
        let mut studio = Studio::new(None);
        let dir =
            std::env::temp_dir().join(format!("dgus-studio-new-project-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("project.yaml");
        studio.path_input = path.display().to_string();
        studio.new_project();
        {
            let doc = studio.doc.as_ref().expect("new project");
            assert_eq!(doc.page_id(0), 0);
            assert_eq!(studio.path_input, path.display().to_string());
            assert!(studio.unsaved);
        }
        studio.save();
        assert!(path.is_file());
        assert!(!studio.unsaved);
        studio.doc = None;
        studio.open();
        assert_eq!(studio.doc.as_ref().expect("reopened").page_id(0), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
