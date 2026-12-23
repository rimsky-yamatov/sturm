#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

mod app;
mod fatal;
#[cfg(target_os = "linux")]
mod linux;

const HELP: &str = "Sturm - a very fast, very light web browser\n\n\
USAGE:\n    sturm [URL or search terms]\n\n\
OPTIONS:\n    --smoke      open a window, load a blank page and exit (for CI)\n    --version    print the version\n    --help       print this help\n\n\
ENVIRONMENT:\n    STURM_DATA_DIR            where bookmarks, history and cookies are kept\n    STURM_SUSPEND_MINUTES     free background tabs after N idle minutes (default 15, 0 = never)\n";

fn main() {
    fatal::install_panic_hook();
    fatal::init(&app::data_dir());
    app::use_bundled_webview2();
    let mut opts = app::Options::default();
    let mut words: Vec<String> = Vec::new();
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--smoke" => opts.smoke = true,
            "--version" | "-V" => {
                println!("sturm {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => {
                print!("{HELP}");
                return;
            }
            _ => words.push(a),
        }
    }
    if !words.is_empty() {
        opts.start_url = Some(words.join(" "));
    }
    app::run(opts)
}
