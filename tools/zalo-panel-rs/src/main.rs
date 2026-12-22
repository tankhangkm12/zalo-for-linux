mod config;
mod icon;
mod process;
mod ui;

use adw::prelude::*;

fn main() -> adw::glib::ExitCode {
    let app = adw::Application::builder()
        .application_id("net.vietnamlinuxfamily.zalo_panel")
        .build();

    app.connect_activate(|app| {
        ui::build_ui(app);
    });

    app.run()
}
