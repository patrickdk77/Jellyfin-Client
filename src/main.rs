#![windows_subsystem = "windows"]

fn main() {
    jellyfin_client::run(gpui_kit::application());
}
