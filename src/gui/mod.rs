//! Native Win32 + GDI+ front-end. No browser engine, no webview, no network.

pub mod app;
pub mod args;
pub mod gdi;
#[cfg(windows)]
pub mod instance;
pub mod render;
pub mod theme;

pub fn run(args: args::GuiArgs) -> Result<(), String> {
    app::run(args)
}
