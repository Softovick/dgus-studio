# dgus-studio

A desktop visual editor for DWIN DGUS II `project.yaml` files. It edits the same
declarative project format as [`dwin-rust`](../dwin-rust), draws the compiler's own page
previews, builds `DWIN_SET` output, flashes a panel over UART and includes a small live
device panel.

Not published, not a vendor product. DWIN, DGUS and T5L are trademarks of their owners;
see [NOTICE.md](NOTICE.md).

![dgus-studio editor](docs/screenshots/editor.png)

Current version: **0.1.0** (`dgus-studio --version`); the title bar and toolbar show it.

Empty start and the built-in file browser:

![dgus-studio empty state](docs/screenshots/empty.png)
![dgus-studio open dialog](docs/screenshots/open.png)

## Install and run

Rust stable is enough (the crate is built against Rust 1.95+ because of the current
eframe). The `dwin` dependency is fetched from GitHub at tag `v0.1.0`.

```sh
cd dgus-studio
cargo run -- --project demo/project.yaml
```

Without `--project` the editor starts empty. Type a path into the toolbar and press
`New` to create a minimal project, or `Open` to load an existing one. Keyboard shortcuts:
`Ctrl+N`, `Ctrl+O`, `Ctrl+S`, `Ctrl+B`.

Headless modes are useful on servers and in CI:

```sh
cargo run -- --project demo/project.yaml --preview  # page PNGs only
cargo run -- --project demo/project.yaml --build    # out/DWIN_SET + previews
cargo run -- --help
```

The editor writes a temporary `.dgus-studio.preview.yaml` **in the project directory**,
because the compiler resolves relative asset paths from there. It also writes
`.dgus-studio-preview/` for preview builds. Both are disposable.

## Layout and controls

* **Left**: page list (add, duplicate, delete), page image / background library selector,
  and the display/touch widget tree. `+ text` and `+ data` add common controls; `+ more…`
  lists every display/touch type with generic defaults to complete in the inspector.
* **Center**: compiler page preview with zoom and pan. Scroll to zoom; drag with the right
  mouse button to pan. Click an overlay rectangle to select a widget. Drag the selected
  widget with the left mouse button to move it (`x`/`y`, or `box`/`area`).
* **Left sidebar also has** `Image compression` (JPEG quality/icons/min, `t5l1`/`t5l2`,
  `auto_split`) and `Fonts` (TTF -> CP1251 `assets/font<id>.bin`, `fonts:` entry).
* **Right**: inspector for every field of the selected widget. Scalar fields (strings,
  colours, numbers, booleans) are editable; `x`/`y` and four-number `box`/`area` fields get
  numeric drag controls; nested non-scalar values are shown read-only. Unknown fields are
  preserved.
* **Top toolbar**: `New`, `Open…` (built-in file browser), save, build, FAT32 image, flash,
  serial port and baud. The path field is used by `New`.
* **Bottom**: log, status and the YAML comment warning.

Preview rebuilds are automatic, debounced after edits and after a drag ends. There is also
a **Rebuild preview** button. Build writes `<project>/out/DWIN_SET` and previews to
`<project>/out/preview`.

## Fonts and image compression

The sidebar has two project-level sections:

* **Image compression** — JPEG quality, icon quality, minimum quality, `t5l1`/`t5l2`
  image limit and `auto_split`. These map to the project-level YAML keys the compiler reads;
  `Build` applies them to the generated ICL.
* **Fonts** — generate an 8-bit CP1251 font from a TTF (`w`/`h`, id), write
  `assets/font<id>.bin` and add the `fonts:` entry. Set that id in a text widget's `lib`
  field; there is no font glyph preview yet.

## Preview

The editor serialises the in-memory document to the temporary YAML, calls
`dwin::adv::Project::load`, then `dwin::adv::write_dwin_set` into a temporary output
directory. The page image loaded by the editor is the compiler's
`preview/page<id>.png`, not a second renderer.

## Flash and live panel

Flash is manual: fill the port (for example `COM3` or `/dev/ttyUSB0`) and baud, press
**Flash**. The upload runs on a worker thread and reports progress into the log. Nothing is
flashed automatically.

The **Device / live** section connects over UART and shows version, resolution, current page
and VP `0x00AA` (flash state). It can step pages, read/write VPs and push a two-curve demo.
Disconnect drops the serial port.

## Demo projects

The bundled demo is self-contained. The editor also opens the demos of the sibling
libraries when their assets are present:

```sh
cargo run -- --project ../dwin-rust/demo/project.yaml
cargo run -- --project ../dwin-python/demo/project.yaml
cargo run -- --project ../dwin-go/demo/project.yaml
```

## Limits

* Saving rewrites canonical YAML. Comments, anchors and original formatting are lost; the
  editor shows a permanent warning about this.
* The inspector is generic: scalar values and numeric geometry are editable, other nested
  structures are read-only. Use a text editor for complex nested changes.
* Preview output comes from the compiler; pages without a background image have no PNG
  and show a placeholder plus overlays.
* The kernel font (`lib: 0`) and runtime values are not drawn into previews; that is a
  compiler limitation.
* Page ids live in `0..=255`; the flash slot layout is the one `dwin-rust` enforces.

## Tests and checks

```sh
cargo fmt --check
cargo test
cargo build --release
```

The document tests load the demo project, add/delete pages, edit a widget field and verify
that an unknown top-level key survives a save/reload round-trip.

## License

MIT OR Apache-2.0. See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).
The bundled demo font is under the SIL Open Font License 1.1
([demo/assets/OFL.txt](demo/assets/OFL.txt)).

## Links

* [`dwin-rust`](../dwin-rust) - protocol, compiler and previews used by this editor.
* [`dgus-tui`](../dgus-tui) - terminal UI for the same project format.
