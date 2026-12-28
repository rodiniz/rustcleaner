mod app;
mod cleaner;
mod duplicates;
mod format;
mod large_files;
mod startup;

use eframe::egui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("RustCleaner")
            .with_inner_size([1220.0, 800.0])
            .with_min_inner_size([980.0, 650.0]),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };

    eframe::run_native(
        "RustCleaner",
        options,
        Box::new(|cc| {
            egui_extras::install_image_loaders(&cc.egui_ctx);
            Ok(Box::new(app::RustCleanerApp::new(cc)))
        }),
    )
}
