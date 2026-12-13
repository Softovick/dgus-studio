//! Page preview texture from the compiler's `preview/page<id>.png` output.

use crate::doc::Document;
use eframe::egui::{self, TextureHandle, TextureOptions};
use std::path::PathBuf;

#[derive(Default)]
pub struct Preview {
    pub texture: Option<TextureHandle>,
    pub page: Option<u16>,
    pub error: String,
    dir: Option<PathBuf>,
}

impl Preview {
    pub fn rebuild(
        &mut self,
        ctx: &egui::Context,
        doc: &Document,
        page: u16,
    ) -> Result<(), String> {
        let dir = crate::build::rebuild(doc)?;
        self.dir = Some(dir);
        self.error.clear();
        self.load(ctx, page);
        Ok(())
    }

    pub fn has_dir(&self) -> bool {
        self.dir.is_some()
    }

    pub fn load(&mut self, ctx: &egui::Context, page: u16) {
        self.texture = None;
        self.page = Some(page);
        let Some(dir) = &self.dir else {
            return;
        };
        let path = dir.join(format!("page{page}.png"));
        let Ok(img) = image::open(&path) else {
            return;
        };
        let img = img.to_rgba8();
        let size = [img.width() as usize, img.height() as usize];
        let color = egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw());
        self.texture =
            Some(ctx.load_texture(format!("preview-{page}"), color, TextureOptions::NEAREST));
    }

    pub fn clear(&mut self) {
        self.texture = None;
        self.page = None;
        self.dir = None;
        self.error.clear();
    }
}
