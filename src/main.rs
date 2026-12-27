//! Rebar: a status bar for macOS.

#[cfg(not(all(target_os = "macos", target_arch = "aarch64")))]
compile_error!("Rebar runs on macOS with Apple silicon only");

mod app;
mod bar;
mod clock;
mod config;
mod ffi;
mod ipc;
mod json;
mod look;
mod menu;
mod menus;
mod state;
mod sys;
mod text;
mod theme;
mod toml;
mod window;
mod wm;

const HELP: &str = "rebar daemon         run the bar
rebar menu NAME      open or close an item's menu, for a hot key: wifi, bluetooth, sound, battery,
                     clock, cpu, ram, net, input, vpn, apple
rebar theme [NAME]   change the colors, or list the choices
rebar reload         read ~/.config/rebar/rebar.toml again
rebar check-config   find mistakes in it
rebar status         what the bar knows, for finding problems
rebar quit

In a menu: arrows or j and k to move, Return to choose, h and l for volume and months, Esc to leave.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let done = |r: Result<(), String>| {
        if let Err(e) = r {
            eprintln!("rebar: {e}");
            std::process::exit(1);
        }
    };
    match words[..] {
        ["daemon"] => done(app::run()),
        [] | ["help" | "--help" | "-h"] => println!("{HELP}"),
        ["--version" | "-V"] => println!("rebar {}", env!("CARGO_PKG_VERSION")),
        ["check-config"] => done(config::load().map(|_| println!("{} is fine", config::path().display()))),
        ["theme"] => theme::THEMES.iter().for_each(|t| println!("{}", t.name)),
        ["theme", name] => {
            done(config::set_theme(name));
            std::process::exit(ipc::ask(&["reload".into()]));
        }
        _ => std::process::exit(ipc::ask(&args)),
    }
}
