#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg_attr(target_os = "macos", path = "ui/macos.rs")]
#[cfg_attr(windows, path = "ui/windows.rs")]
mod ui;

fn main() {
    ui::run();
}
