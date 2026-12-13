//! Build and preview helpers around the `dwin-rust` compiler.

use crate::doc::Document;
use dwin::adv::{self, Project};
use std::path::{Path, PathBuf};

/// Temporary YAML lives next to the project so relative asset paths keep working.
pub const TEMP_YAML: &str = ".dgus-studio.preview.yaml";

pub fn project_dir(doc: &Document) -> PathBuf {
    doc.path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
        .to_path_buf()
}

/// Writes the current document next to the project and returns the temp path.
pub fn temp_yaml(doc: &Document) -> Result<PathBuf, String> {
    let path = project_dir(doc).join(TEMP_YAML);
    std::fs::write(&path, doc.yaml()?).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// Temporary compiler output. `write_dwin_set` writes page PNGs to `preview/` next to
/// `DWIN_SET/`, which is exactly what the editor loads.
pub fn preview_root(doc: &Document) -> PathBuf {
    project_dir(doc).join(".dgus-studio-preview")
}

/// Compiles the document into the temp directory and returns the preview directory.
pub fn rebuild(doc: &Document) -> Result<PathBuf, String> {
    let yaml = temp_yaml(doc)?;
    let project = Project::load(&yaml)?;
    let root = preview_root(doc);
    let set = root.join("DWIN_SET");
    adv::build::write_dwin_set(&project, &set)?;
    Ok(root.join("preview"))
}

/// Compiles the document into `<project>/out/DWIN_SET`.
pub fn build(doc: &Document) -> Result<Vec<String>, String> {
    let yaml = temp_yaml(doc)?;
    let project = Project::load(&yaml)?;
    let out = project_dir(doc).join("out").join("DWIN_SET");
    adv::build::write_dwin_set(&project, &out)
}

/// Packs `<project>/out/DWIN_SET` into a FAT32 image, building it first if needed.
pub fn fat_image(doc: &Document, size_mb: usize) -> Result<PathBuf, String> {
    let out = project_dir(doc).join("out");
    let set = out.join("DWIN_SET");
    if !set.is_dir() {
        build(doc)?;
    }
    adv::disk::image_from_dwin_set_opts(
        &set,
        &out.join("DWIN_SET.img"),
        size_mb.clamp(8, 4096),
        false,
    )
}
