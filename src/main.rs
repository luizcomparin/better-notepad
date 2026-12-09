#![windows_subsystem = "windows"]

mod document;
mod images;
mod markdown;
mod markup;
mod store;
#[cfg(windows)]
mod scintilla;
#[cfg(windows)]
mod win;

#[cfg(not(windows))]
compile_error!("por enquanto só há interface para Windows");

fn main() {
    win::run();
}
