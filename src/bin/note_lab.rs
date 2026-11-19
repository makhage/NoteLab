use eframe::egui;
use note_lab::desktop::NoteLabApp;
use note_lab::startup::{parse_args, Launch};
fn main() -> eframe::Result<()> {
    let mut file = None;
    let path = match parse_args(std::env::args_os().skip(1)) {
        Ok(Launch::Welcome) => None,
        Ok(Launch::Notebook(path)) => Some(path),
        // Shell slice: a Markdown file opens in its own tab.
        Ok(Launch::File(path)) => {
            file = Some(path);
            None
        }
        Ok(Launch::Help) => {
            println!("Note Lab\n\nUsage: note-lab [--notebook] <existing notebook folder>\n       note-lab <Markdown file>\n       note-lab\n\nA Markdown file outside a notebook opens in its own tab.\nWithout a folder, choose or create a notebook in the opening screen.\nUse -- before a folder whose name starts with a dash.\n--help       Show launch options\n--version    Show the application version");
            return Ok(());
        }
        Ok(Launch::Version) => {
            println!("Note Lab {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Err(error) => {
            eprintln!("{error}");
            std::process::exit(2);
        }
    };
    // Shell slice: the given file, and the system's link and file handlers.
    note_lab::desktop::prepare_launch(file);
    let options = eframe::NativeOptions {
        // Appshell slice: the app icon, and a transparent window for the
        // translucent window setting.
        viewport: note_lab::desktop::main_window(
            egui::ViewportBuilder::default()
                .with_title("Note Lab")
                .with_inner_size([1280.0, 820.0])
                .with_min_inner_size([760.0, 520.0]),
        ),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "Note Lab",
        options,
        Box::new(move |cc| Ok(Box::new(NoteLabApp::new(cc, path)))),
    )
}
