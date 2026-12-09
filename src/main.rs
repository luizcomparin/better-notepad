#![windows_subsystem = "windows"]

mod document;
mod store;
#[cfg(windows)]
#[allow(non_snake_case, clippy::upper_case_acronyms)]
mod richedit;
#[cfg(windows)]
mod win;

#[cfg(not(windows))]
compile_error!("por enquanto só há interface para Windows");

fn main() {
    win::run();
}
