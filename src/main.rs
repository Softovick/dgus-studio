//! dgus-studio CLI: GUI by default, headless build/preview for CI and servers.

mod app;
mod build;
mod doc;
mod preview;

use app::Studio;
use std::process::ExitCode;

const USAGE: &str = "\
dgus-studio - visual editor for DWIN DGUS II project.yaml files

Usage:
  dgus-studio [--project PATH]
  dgus-studio --project PATH --build
  dgus-studio --project PATH --preview

Options:
  -p, --project PATH   project.yaml to open or compile
      --build          compile to <project>/out/DWIN_SET and exit
      --preview        compile only the page previews and exit
  -h, --help           show this help
  -V, --version        print the version
";

#[derive(PartialEq, Eq)]
enum Action {
    Gui,
    Build,
    Preview,
}

fn main() -> ExitCode {
    let mut project: Option<String> = None;
    let mut action = Action::Gui;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-p" | "--project" => project = args.next(),
            "--build" => action = Action::Build,
            "--preview" => action = Action::Preview,
            "-h" | "--help" => {
                print!("{USAGE}");
                return ExitCode::SUCCESS;
            }
            "-V" | "--version" => {
                println!("dgus-studio {}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            other => {
                if let Some(path) = other.strip_prefix("--project=") {
                    project = Some(path.to_string());
                } else {
                    eprintln!("unknown argument: {other}\n\n{USAGE}");
                    return ExitCode::FAILURE;
                }
            }
        }
    }

    if action == Action::Gui {
        let options = eframe::NativeOptions {
            viewport: eframe::egui::ViewportBuilder::default()
                .with_inner_size([1280.0, 820.0])
                .with_title(concat!("dgus-studio ", env!("CARGO_PKG_VERSION"))),
            ..Default::default()
        };
        let result = eframe::run_native(
            "dgus-studio",
            options,
            Box::new(move |_cc| Ok(Box::new(Studio::new(project)))),
        );
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("dgus-studio: {e}");
                ExitCode::FAILURE
            }
        };
    }

    let Some(path) = project else {
        eprintln!("--project is required for --build and --preview\n\n{USAGE}");
        return ExitCode::FAILURE;
    };
    let document = match doc::Document::load(&path) {
        Ok(doc) => doc,
        Err(e) => {
            eprintln!("dgus-studio: {e}");
            return ExitCode::FAILURE;
        }
    };
    let result = match action {
        Action::Build => build::build(&document),
        Action::Preview => build::rebuild(&document).map(|dir| vec![dir.display().to_string()]),
        Action::Gui => unreachable!(),
    };
    match result {
        Ok(files) => {
            for file in files {
                println!("{file}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("dgus-studio: {e}");
            ExitCode::FAILURE
        }
    }
}
