use crate::{
    cleaner::{self, CleanItem},
    duplicates::{self, DuplicateGroup},
    format,
    large_files::{self, LargeFile},
    startup::{self, StartupEntry},
};
use eframe::egui;
use egui_lucide::Lucide;
use std::{
    collections::HashSet,
    path::PathBuf,
    sync::mpsc::{self, Receiver, Sender},
    thread,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Overview,
    Cleaner,
    LargeFiles,
    Duplicates,
    Startup,
    Settings,
}

enum AppMessage {
    CleanerBatch(Vec<CleanItem>),
    CleanerFinished(Result<usize, String>),
    LargeFilesFinished(Result<Vec<LargeFile>, String>),
    DuplicatesFinished(Result<Vec<DuplicateGroup>, String>),
    StartupFinished(Result<Vec<StartupEntry>, String>),
    StartupRemoved(Result<(), String>),
    TrashFinished {
        removed: Vec<PathBuf>,
        failures: Vec<String>,
    },
}

pub struct RustCleanerApp {
    page: Page,
    tx: Sender<AppMessage>,
    rx: Receiver<AppMessage>,
    cleaner_items: Vec<CleanItem>,
    large_files: Vec<LargeFile>,
    duplicate_groups: Vec<DuplicateGroup>,
    startup_entries: Vec<StartupEntry>,
    large_root: Option<PathBuf>,
    duplicate_root: Option<PathBuf>,
    large_min_mb: u64,
    scanning: bool,
    is_trashing: bool,
    confirm_trash: bool,
    startup_loaded: bool,
    status: String,
    status_is_error: bool,
}

impl RustCleanerApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        shadcn_egui::Theme::vega().apply(&cc.egui_ctx);

        let (tx, rx) = mpsc::channel();
        Self {
            page: Page::Overview,
            tx,
            rx,
            cleaner_items: Vec::new(),
            large_files: Vec::new(),
            duplicate_groups: Vec::new(),
            startup_entries: Vec::new(),
            large_root: dirs::home_dir(),
            duplicate_root: dirs::home_dir(),
            large_min_mb: 250,
            scanning: false,
            is_trashing: false,
            confirm_trash: false,
            startup_loaded: false,
            status: "Ready. Nothing is changed until you review and confirm a cleanup.".to_owned(),
            status_is_error: false,
        }
    }

    fn poll_messages(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                AppMessage::CleanerBatch(batch) => {
                    let count = batch.len();
                    self.cleaner_items.extend(batch);
                    self.set_status(
                        format!("Scanning… {} files found", self.cleaner_items.len()),
                        false,
                    );
                    let _ = count;
                }
                AppMessage::CleanerFinished(result) => {
                    self.scanning = false;
                    match result {
                        Ok(total_count) => {
                            self.cleaner_items.sort_by(|a, b| {
                                a.category
                                    .cmp(&b.category)
                                    .then_with(|| a.path.cmp(&b.path))
                            });
                            let bytes: u64 = self.cleaner_items.iter().map(|item| item.size).sum();
                            self.set_status(
                                format!("Scan complete: {total_count} files, {} potentially reclaimable.", format::bytes(bytes)),
                                false,
                            );
                        }
                        Err(error) => {
                            self.set_status(format!("Cleaner scan failed: {error}"), true)
                        }
                    }
                }
                AppMessage::LargeFilesFinished(result) => {
                    self.scanning = false;
                    match result {
                        Ok(files) => {
                            let count = files.len();
                            self.large_files = files;
                            self.set_status(
                                format!("Large-file scan complete: {count} files found."),
                                false,
                            );
                        }
                        Err(error) => {
                            self.set_status(format!("Large-file scan failed: {error}"), true)
                        }
                    }
                }
                AppMessage::DuplicatesFinished(result) => {
                    self.scanning = false;
                    match result {
                        Ok(groups) => {
                            let count: usize = groups.iter().map(|group| group.files.len()).sum();
                            self.duplicate_groups = groups;
                            self.set_status(
                                format!(
                                    "Duplicate scan complete: {count} files in matching groups."
                                ),
                                false,
                            );
                        }
                        Err(error) => {
                            self.set_status(format!("Duplicate scan failed: {error}"), true)
                        }
                    }
                }
                AppMessage::StartupFinished(result) => {
                    self.scanning = false;
                    match result {
                        Ok(entries) => {
                            let count = entries.len();
                            self.startup_entries = entries;
                            self.set_status(format!("Loaded {count} startup entries."), false);
                        }
                        Err(error) => self.set_status(error, true),
                    }
                }
                AppMessage::StartupRemoved(result) => match result {
                    Ok(()) => {
                        self.set_status(
                            "Startup entry removed. Refreshing list…".to_owned(),
                            false,
                        );
                        let tx = self.tx.clone();
                        thread::spawn(move || {
                            let result = startup::read_startup_entries();
                            let _ = tx.send(AppMessage::StartupFinished(result));
                        });
                    }
                    Err(error) => {
                        self.set_status(format!("Failed to remove startup entry: {error}"), true)
                    }
                },
                AppMessage::TrashFinished { removed, failures } => {
                    self.is_trashing = false;
                    let removed_set: HashSet<PathBuf> = removed.iter().cloned().collect();
                    self.cleaner_items
                        .retain(|item| !removed_set.contains(&item.path));
                    self.large_files
                        .retain(|item| !removed_set.contains(&item.path));
                    for group in &mut self.duplicate_groups {
                        group.files.retain(|file| !removed_set.contains(&file.path));
                    }
                    self.duplicate_groups.retain(|group| group.files.len() > 1);

                    let message = format!(
                        "Moved {} item(s) to the Recycle Bin; {} item(s) failed.",
                        removed.len(),
                        failures.len()
                    );
                    let detail = failures
                        .first()
                        .map(|failure| format!(" First error: {failure}"))
                        .unwrap_or_default();
                    self.set_status(format!("{message}{detail}"), !failures.is_empty());
                }
            }
        }
    }

    fn set_status(&mut self, message: String, is_error: bool) {
        self.status = message;
        self.status_is_error = is_error;
    }

    fn start_cleaner_scan(&mut self) {
        if self.scanning || self.is_trashing {
            return;
        }
        self.scanning = true;
        self.cleaner_items.clear();
        self.set_status(
            "Scanning approved temporary and cache locations…".to_owned(),
            false,
        );
        let tx = self.tx.clone();
        let batch_tx = self.tx.clone();
        thread::spawn(move || {
            let result = cleaner::scan_cleanable_files(|batch| {
                let _ = batch_tx.send(AppMessage::CleanerBatch(batch.to_vec()));
            })
            .map_err(|error| error.to_string());
            let _ = tx.send(AppMessage::CleanerFinished(result));
        });
    }

    fn start_large_scan(&mut self) {
        if self.scanning || self.is_trashing {
            return;
        }
        let Some(root) = self.large_root.clone() else {
            self.set_status("Choose a folder to scan first.".to_owned(), true);
            return;
        };
        self.scanning = true;
        self.set_status(
            format!("Searching {} for large files…", root.display()),
            false,
        );
        let minimum = self.large_min_mb.saturating_mul(1024 * 1024);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result =
                large_files::scan_large_files(&root, minimum).map_err(|error| error.to_string());
            let _ = tx.send(AppMessage::LargeFilesFinished(result));
        });
    }

    fn start_duplicate_scan(&mut self) {
        if self.scanning || self.is_trashing {
            return;
        }
        let Some(root) = self.duplicate_root.clone() else {
            self.set_status("Choose a folder to scan first.".to_owned(), true);
            return;
        };
        self.scanning = true;
        self.set_status(
            format!("Comparing file contents under {}…", root.display()),
            false,
        );
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = duplicates::scan_duplicates(&root).map_err(|error| error.to_string());
            let _ = tx.send(AppMessage::DuplicatesFinished(result));
        });
    }

    fn start_startup_scan(&mut self) {
        if self.scanning {
            return;
        }
        self.scanning = true;
        self.startup_loaded = true;
        self.set_status(
            "Reading Windows startup registry entries…".to_owned(),
            false,
        );
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = startup::read_startup_entries();
            let _ = tx.send(AppMessage::StartupFinished(result));
        });
    }

    fn start_startup_removal(&mut self, name: String, location: String) {
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = startup::remove_startup_entry(&name, &location);
            let _ = tx.send(AppMessage::StartupRemoved(result));
        });
    }

    fn selected_paths(&self) -> Vec<PathBuf> {
        match self.page {
            Page::Cleaner => self
                .cleaner_items
                .iter()
                .filter(|item| item.selected)
                .map(|item| item.path.clone())
                .collect(),
            Page::LargeFiles => self
                .large_files
                .iter()
                .filter(|item| item.selected)
                .map(|item| item.path.clone())
                .collect(),
            Page::Duplicates => self
                .duplicate_groups
                .iter()
                .flat_map(|group| group.files.iter())
                .filter(|file| file.selected && !file.is_reference)
                .map(|file| file.path.clone())
                .collect(),
            _ => Vec::new(),
        }
    }

    fn begin_trash(&mut self) {
        if self.is_trashing || self.scanning {
            return;
        }
        let paths = self.selected_paths();
        if paths.is_empty() {
            self.set_status("No files are selected.".to_owned(), true);
            return;
        }
        self.is_trashing = true;
        self.set_status(
            format!(
                "Moving {} selected item(s) to the Recycle Bin…",
                paths.len()
            ),
            false,
        );
        let tx = self.tx.clone();
        thread::spawn(move || {
            let mut removed = Vec::new();
            let mut failures = Vec::new();
            for path in paths {
                match trash::delete(&path) {
                    Ok(()) => removed.push(path),
                    Err(error) => failures.push(format!("{}: {error}", path.display())),
                }
            }
            let _ = tx.send(AppMessage::TrashFinished { removed, failures });
        });
    }

    fn selected_bytes(&self) -> u64 {
        match self.page {
            Page::Cleaner => self
                .cleaner_items
                .iter()
                .filter(|item| item.selected)
                .map(|item| item.size)
                .sum(),
            Page::LargeFiles => self
                .large_files
                .iter()
                .filter(|item| item.selected)
                .map(|item| item.size)
                .sum(),
            Page::Duplicates => self
                .duplicate_groups
                .iter()
                .flat_map(|group| &group.files)
                .filter(|file| file.selected && !file.is_reference)
                .map(|file| file.size)
                .sum(),
            _ => 0,
        }
    }

    fn choose_large_folder(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Choose a folder to scan for large files")
            .pick_folder()
        {
            self.large_root = Some(path);
            self.large_files.clear();
        }
    }

    fn choose_duplicate_folder(&mut self) {
        if let Some(path) = rfd::FileDialog::new()
            .set_title("Choose a folder to scan for duplicate files")
            .pick_folder()
        {
            self.duplicate_root = Some(path);
            self.duplicate_groups.clear();
        }
    }

    fn sidebar(&mut self, root_ui: &mut egui::Ui) {
        egui::Panel::left("navigation")
            .exact_size(220.0)
            .frame(
                egui::Frame::side_top_panel(root_ui.style())
                    .fill(egui::Color32::from_rgb(15, 23, 42)),
            )
            .show(root_ui, |ui| {
                ui.add_space(20.0);
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.add(
                        Lucide::Sparkles
                            .size(20.0)
                            .color(egui::Color32::from_rgb(74, 222, 128)),
                    );
                    ui.add_space(10.0);
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new("RustCleaner").size(17.0).strong());
                        ui.label(
                            egui::RichText::new("System Utilities")
                                .size(9.0)
                                .color(egui::Color32::from_rgb(148, 163, 184)),
                        );
                    });
                });
                ui.add_space(24.0);
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Overview,
                    Lucide::LayoutDashboard,
                    "Overview",
                );
                ui.add_space(4.0);
                section_label(ui, "Cleanup");
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Cleaner,
                    Lucide::Trash,
                    "Junk Cleaner",
                );
                nav_button(
                    ui,
                    &mut self.page,
                    Page::LargeFiles,
                    Lucide::HardDrive,
                    "Large Files",
                );
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Duplicates,
                    Lucide::Copy,
                    "Duplicate Finder",
                );
                ui.add_space(10.0);
                section_label(ui, "Management");
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Startup,
                    Lucide::Rocket,
                    "Startup Apps",
                );
                ui.add_space(10.0);
                section_label(ui, "Application");
                nav_button(
                    ui,
                    &mut self.page,
                    Page::Settings,
                    Lucide::Settings,
                    "Settings",
                );
                ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
                    ui.add_space(18.0);
                    ui.horizontal(|ui| {
                        ui.add_space(16.0);
                        ui.label(
                            egui::RichText::new("v0.1.0 · Local only")
                                .size(10.0)
                                .color(egui::Color32::from_rgb(100, 116, 139)),
                        );
                    });
                    ui.add_space(16.0);
                });
            });
    }

    fn overview_ui(&mut self, ui: &mut egui::Ui) {
        page_heading(ui, "Overview", "A safer way to reclaim disk space.");
        ui.add_space(14.0);

        let disk = disk_summary();
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_rgb(24, 32, 44))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
            .corner_radius(egui::CornerRadius::same(14))
            .inner_margin(egui::Margin::same(22))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(
                            egui::RichText::new("DISK SPACE")
                                .size(11.0)
                                .color(egui::Color32::from_rgb(148, 163, 184))
                                .strong(),
                        );
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(&disk.primary_text).size(26.0).strong());
                        ui.label(
                            egui::RichText::new(&disk.secondary_text)
                                .size(12.5)
                                .color(egui::Color32::from_rgb(100, 116, 139)),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.add(
                            Lucide::HardDrive
                                .size(44.0)
                                .color(egui::Color32::from_rgb(52, 211, 153)),
                        );
                    });
                });
                ui.add_space(16.0);
                ui.add(
                    egui::ProgressBar::new(disk.used_fraction)
                        .text(disk.bar_text)
                        .animate(true),
                );
            });

        ui.add_space(18.0);
        ui.label(
            egui::RichText::new("QUICK ACTIONS")
                .size(11.0)
                .strong()
                .color(egui::Color32::from_rgb(100, 116, 139)),
        );
        ui.add_space(10.0);
        let clicked = ui.columns(3, |columns| {
            let cleaner = action_card(
                &mut columns[0],
                "Junk Cleaner",
                "Find temporary files and application caches.",
                "Open cleaner",
            );
            let large = action_card(
                &mut columns[1],
                "Large Files",
                "Find files that take up significant space.",
                "Open analyzer",
            );
            let duplicates = action_card(
                &mut columns[2],
                "Duplicate Finder",
                "Compare file contents to locate duplicates.",
                "Open finder",
            );
            (cleaner, large, duplicates)
        });
        if clicked.0 {
            self.page = Page::Cleaner;
        }
        if clicked.1 {
            self.page = Page::LargeFiles;
        }
        if clicked.2 {
            self.page = Page::Duplicates;
        }
        ui.add_space(18.0);
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_rgb(24, 32, 44))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::same(18))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(Lucide::Info.size(16.0).color(egui::Color32::from_rgb(52, 211, 153)));
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Safety first")
                            .strong()
                            .size(13.0)
                            .color(egui::Color32::from_rgb(241, 245, 249)),
                    );
                });
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("RustCleaner scans locally. It does not upload file names or contents. Files are only moved after you select them and confirm the action.")
                        .size(12.0)
                        .color(egui::Color32::from_rgb(148, 163, 184)),
                );
            });
    }

    fn cleaner_ui(&mut self, ui: &mut egui::Ui) {
        use shadcn_egui::components::button::{Button, ButtonVariant};
        page_heading(
            ui,
            "Junk Cleaner",
            "Review temporary files and known application caches.",
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui
                .add(Button::new(if self.scanning { "Scanning…" } else { "Analyze" }))
                .clicked()
            {
                self.start_cleaner_scan();
            }
            if ui.add(Button::new("Select all").variant(ButtonVariant::Outline)).clicked() {
                for item in &mut self.cleaner_items {
                    item.selected = true;
                }
            }
            if ui.add(Button::new("Select none").variant(ButtonVariant::Outline)).clicked() {
                for item in &mut self.cleaner_items {
                    item.selected = false;
                }
            }
            ui.separator();
            ui.label(
                egui::RichText::new(format!(
                    "{} files · {} selected",
                    self.cleaner_items.len(),
                    self.cleaner_items.iter().filter(|i| i.selected).count()
                ))
                .size(11.5)
                .color(egui::Color32::from_rgb(148, 163, 184)),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let enabled =
                    !self.is_trashing && !self.scanning && self.selected_paths().len() > 0;
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(format!(
                            "Move to Recycle Bin · {}",
                            format::bytes(self.selected_bytes())
                        ))
                        .fill(egui::Color32::from_rgb(16, 185, 129))
                        .corner_radius(egui::CornerRadius::same(8)),
                    )
                    .clicked()
                {
                    self.confirm_trash = true;
                }
            });
        });
        ui.add_space(8.0);
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_rgb(24, 32, 44))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(520.0).show(ui, |ui| {
                    if self.cleaner_items.is_empty() {
                        empty_state(ui, "No scan results yet", "Run Analyze to inspect the approved temporary and cache locations.");
                    } else {
                        let mut group_start = 0;
                        while group_start < self.cleaner_items.len() {
                            let category = self.cleaner_items[group_start].category.clone();
                            let mut group_end = group_start + 1;
                            while group_end < self.cleaner_items.len() && self.cleaner_items[group_end].category == *category {
                                group_end += 1;
                            }

                            let group_count = group_end - group_start;
                            let group_selected_count = self.cleaner_items[group_start..group_end]
                                .iter()
                                .filter(|item| item.selected)
                                .count();
                            let group_bytes: u64 = self.cleaner_items[group_start..group_end]
                                .iter()
                                .map(|item| item.size)
                                .sum();
                            let group_select_all = group_selected_count == group_count;
                            let mut select_all = group_select_all;
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut select_all, "").changed() {
                                    for item in &mut self.cleaner_items[group_start..group_end] {
                                        item.selected = select_all;
                                    }
                                }
                                ui.label(
                                    egui::RichText::new(category)
                                        .strong()
                                        .size(12.5)
                                        .color(egui::Color32::from_rgb(241, 245, 249)),
                                );
                                ui.label(
                                    egui::RichText::new(format!("({group_selected_count}/{group_count})"))
                                        .size(11.0)
                                        .color(egui::Color32::from_rgb(148, 163, 184)),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            egui::RichText::new(format::bytes(group_bytes))
                                                .size(11.0)
                                                .color(egui::Color32::from_rgb(148, 163, 184)),
                                        );
                                    },
                                );
                            });
                            ui.add_space(6.0);

                            group_start = group_end;
                        }
                    }
                });
            });
    }

    fn large_files_ui(&mut self, ui: &mut egui::Ui) {
        use shadcn_egui::components::button::{Button, ButtonVariant};
        page_heading(
            ui,
            "Large Files",
            "Find the files consuming the most storage.",
        );
        ui.add_space(12.0);
        ui.horizontal(|ui| {
            if ui.add(Button::new("Choose folder…").variant(ButtonVariant::Outline)).clicked() {
                self.choose_large_folder();
            }
            ui.label(
                self.large_root
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "No folder selected".to_owned()),
            );
        });
        ui.horizontal(|ui| {
            ui.label("Minimum size");
            ui.add(egui::Slider::new(&mut self.large_min_mb, 50..=5000).suffix(" MB"));
            if primary_button(
                ui,
                if self.scanning {
                    "Scanning…"
                } else {
                    "Scan folder"
                },
            )
            .clicked()
            {
                self.start_large_scan();
            }
            if ghost_button(ui, "Select all").clicked() {
                for file in &mut self.large_files {
                    file.selected = true;
                }
            }
            if ghost_button(ui, "Select none").clicked() {
                for file in &mut self.large_files {
                    file.selected = false;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let enabled = !self.is_trashing
                    && !self.scanning
                    && self.large_files.iter().any(|f| f.selected);
                if ui
                    .add_enabled(
                        enabled,
                        egui::Button::new(format!(
                            "Recycle selected · {}",
                            format::bytes(self.selected_bytes())
                        ))
                        .fill(egui::Color32::from_rgb(16, 185, 129))
                        .corner_radius(egui::CornerRadius::same(8)),
                    )
                    .clicked()
                {
                    self.confirm_trash = true;
                }
            });
        });
        ui.add_space(8.0);
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_rgb(24, 32, 44))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(750.0).show(ui, |ui| {
                    if self.large_files.is_empty() {
                        empty_state(ui, "No large files listed", "Choose a folder and scan. Results are sorted from largest to smallest.");
                    } else {
                        for file in &mut self.large_files {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut file.selected, "");
                                ui.add(egui::Label::new(file.path.display().to_string()).wrap());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(format::bytes(file.size));
                                    },
                                );
                            });
                        }
                    }
                });
            });
    }

    fn duplicates_ui(&mut self, ui: &mut egui::Ui) {
        use shadcn_egui::components::button::{Button, ButtonVariant};
        use shadcn_egui::components::checkbox::Checkbox;
        use shadcn_egui::components::separator::separator;
        use shadcn_egui::layout;
        use shadcn_egui::Theme;

        const FIELD_GAP: f32 = 12.0; // gap-3
        const ITEM_GAP: f32 = 8.0; // gap-2

        let t = Theme::current(ui.ctx());

        ui.label(
            egui::RichText::new("Duplicate Finder")
                .size(22.0)
                .strong()
                .color(t.palette().foreground),
        );
        ui.label(
            egui::RichText::new("Files are compared by size and content hash, not just by name.")
                .size(12.5)
                .color(t.palette().muted_foreground),
        );
        ui.add_space(FIELD_GAP);

        layout::row(ui, ITEM_GAP, |ui| {
            if ui
                .add(Button::new("Choose folder…").variant(ButtonVariant::Outline))
                .clicked()
            {
                self.choose_duplicate_folder();
            }
            ui.label(
                self.duplicate_root
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "No folder selected".to_owned()),
            );
        });

        ui.add_space(ITEM_GAP);

        layout::row(ui, ITEM_GAP, |ui| {
            if ui
                .add(Button::new(if self.scanning {
                    "Scanning…"
                } else {
                    "Find duplicates"
                }))
                .clicked()
            {
                self.start_duplicate_scan();
            }
            if ui
                .add(Button::new("Select duplicate candidates").variant(ButtonVariant::Ghost))
                .clicked()
            {
                for group in &mut self.duplicate_groups {
                    for file in &mut group.files {
                        file.selected = !file.is_reference;
                    }
                }
            }
            if ui
                .add(Button::new("Select none").variant(ButtonVariant::Ghost))
                .clicked()
            {
                for group in &mut self.duplicate_groups {
                    for file in &mut group.files {
                        file.selected = false;
                    }
                }
            }
            separator(ui);
            if ui
                .add(Button::new("Keep newest · select all but latest").variant(ButtonVariant::Ghost))
                .clicked()
            {
                for group in &mut self.duplicate_groups {
                    let newest_idx = group
                        .files
                        .iter()
                        .position(|f| {
                            f.modified == group.files.iter().map(|f| f.modified).max().flatten()
                        })
                        .unwrap_or(0);
                    for (i, file) in group.files.iter_mut().enumerate() {
                        file.selected = i != newest_idx && !file.is_reference;
                    }
                }
            }
            if ui
                .add(Button::new("Keep oldest · select all but earliest").variant(ButtonVariant::Ghost))
                .clicked()
            {
                for group in &mut self.duplicate_groups {
                    let oldest_idx = group
                        .files
                        .iter()
                        .position(|f| {
                            f.modified == group.files.iter().map(|f| f.modified).min().flatten()
                        })
                        .unwrap_or(0);
                    for (i, file) in group.files.iter_mut().enumerate() {
                        file.selected = i != oldest_idx && !file.is_reference;
                    }
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let enabled = !self.is_trashing
                    && !self.scanning
                    && self
                        .duplicate_groups
                        .iter()
                        .any(|g| g.files.iter().any(|f| f.selected));
                if ui
                    .add_enabled(
                        enabled,
                        Button::new(format!(
                            "Recycle selected · {}",
                            format::bytes(self.selected_bytes())
                        )),
                    )
                    .clicked()
                {
                    self.confirm_trash = true;
                }
            });
        });

        ui.add_space(ITEM_GAP);

        egui::ScrollArea::vertical().max_height(500.0).show(ui, |ui| {
            if self.duplicate_groups.is_empty() {
                empty_state(
                    ui,
                    "No duplicate groups listed",
                    "Choose a folder and scan. The first file in each group is protected as the reference copy.",
                );
            }
            for (group_index, group) in self.duplicate_groups.iter_mut().enumerate() {
                egui::Frame::group(ui.style())
                    .fill(t.palette().card)
                    .stroke(egui::Stroke::new(1.0, t.palette().border))
                    .inner_margin(egui::Margin::same(12))
                    .corner_radius(egui::CornerRadius::same(10))
                    .show(ui, |ui| {
                    layout::row(ui, ITEM_GAP, |ui| {
                        ui.label(
                            egui::RichText::new(format!("Duplicate set {}", group_index + 1))
                                .strong()
                                .color(t.palette().foreground),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{} identical files · {} each",
                                group.files.len(),
                                format::bytes(group.files.first().map(|f| f.size).unwrap_or_default())
                            ))
                            .color(t.palette().muted_foreground),
                        );
                    });
                    ui.add_space(ITEM_GAP);

                    let col_count = group.files.len();
                    egui::Grid::new(format!("dup_preview_{group_index}"))
                        .num_columns(col_count)
                        .spacing([12.0, 8.0])
                        .show(ui, |ui| {
                            for file in &mut group.files {
                                ui.vertical(|ui| {
                                    if file.is_reference {
                                        ui.add_enabled(false, Checkbox::new(&mut file.selected));
                                    } else {
                                        ui.add(Checkbox::new(&mut file.selected));
                                    }
                                    let status_color = if file.is_reference {
                                        t.palette().primary
                                    } else {
                                        t.palette().destructive
                                    };
                                    ui.label(
                                        egui::RichText::new(if file.is_reference {
                                            "REFERENCE"
                                        } else {
                                            "DUPLICATE"
                                        })
                                        .size(10.0)
                                        .color(status_color),
                                    );
                                });
                            }
                            ui.end_row();

                            for file in &mut group.files {
                                ui.label(
                                    egui::RichText::new(file.path.display().to_string())
                                        .color(t.palette().foreground),
                                )
                                .on_hover_text(file.path.display().to_string());
                            }
                            ui.end_row();

                            for file in &mut group.files {
                                ui.vertical(|ui| {
                                    ui.label(
                                        egui::RichText::new(format::bytes(file.size))
                                            .color(t.palette().muted_foreground),
                                    );
                                    if let Some(modified) = file.modified {
                                        let elapsed = modified.elapsed().unwrap_or_default();
                                        let ago: String = if elapsed.as_secs() < 60 {
                                            "just now".to_owned()
                                        } else if elapsed.as_secs() < 3600 {
                                            format!("{} min ago", elapsed.as_secs() / 60)
                                        } else if elapsed.as_secs() < 86400 {
                                            format!("{} h ago", elapsed.as_secs() / 3600)
                                        } else {
                                            format!("{} d ago", elapsed.as_secs() / 86400)
                                        };
                                        ui.label(
                                            egui::RichText::new(ago)
                                                .size(10.0)
                                                .color(t.palette().muted_foreground),
                                        );
                                    } else {
                                        ui.label(
                                            egui::RichText::new("unknown")
                                                .size(10.0)
                                                .color(t.palette().muted_foreground),
                                        );
                                    }
                                });
                            }
                            ui.end_row();
                        });

                    ui.add_space(ITEM_GAP);

                    layout::row(ui, ITEM_GAP, |ui| {
                        let newest_idx = group
                            .files
                            .iter()
                            .position(|f| {
                                f.modified == group.files.iter().map(|f| f.modified).max().flatten()
                            })
                            .unwrap_or(0);
                        let oldest_idx = group
                            .files
                            .iter()
                            .position(|f| {
                                f.modified == group.files.iter().map(|f| f.modified).min().flatten()
                            })
                            .unwrap_or(0);
                        if ui
                            .add(Button::new(format!("Keep newest only ({})", newest_idx + 1)).variant(ButtonVariant::Ghost))
                            .clicked()
                        {
                            for (i, file) in group.files.iter_mut().enumerate() {
                                file.selected = i != newest_idx && !file.is_reference;
                            }
                        }
                        if ui
                            .add(Button::new(format!("Keep oldest only ({})", oldest_idx + 1)).variant(ButtonVariant::Ghost))
                            .clicked()
                        {
                            for (i, file) in group.files.iter_mut().enumerate() {
                                file.selected = i != oldest_idx && !file.is_reference;
                            }
                        }
                    });
                });
                ui.add_space(ITEM_GAP);
            }
        });
    }

    fn startup_ui(&mut self, ui: &mut egui::Ui) {
        page_heading(
            ui,
            "Startup Apps",
            "Review applications registered to launch when you sign in.",
        );
        ui.add_space(12.0);
        if !self.startup_loaded && !self.scanning {
            self.start_startup_scan();
        }
        ui.horizontal(|ui| {
            if ghost_button(
                ui,
                if self.scanning {
                    "Loading…"
                } else {
                    "Refresh startup list"
                },
            )
            .clicked()
            {
                self.startup_loaded = false;
                self.start_startup_scan();
            }
            #[cfg(windows)]
            if ui.button("Open Windows Startup settings").clicked() {
                let _ = std::process::Command::new("cmd")
                    .args(["/C", "start", "", "ms-settings:startupapps"])
                    .spawn();
            }
        });
        ui.add_space(8.0);
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_rgb(24, 32, 44))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                egui::ScrollArea::vertical().max_height(500.0).show(ui, |ui| {
                    if self.startup_entries.is_empty() {
                        empty_state(ui, "Startup list not loaded", "Refresh the list to read the current-user and machine Run registry keys.");
                    } else {
                        let entries: Vec<StartupEntry> = self.startup_entries.clone();
                        egui::Grid::new("startup_rows").num_columns(5).spacing([15.0, 8.0]).striped(true).show(ui, |ui| {
                            ui.label(egui::RichText::new("ICON").strong().color(egui::Color32::from_rgb(148, 163, 184)));
                            ui.label(egui::RichText::new("NAME").strong().color(egui::Color32::from_rgb(148, 163, 184)));
                            ui.label(egui::RichText::new("LOCATION").strong().color(egui::Color32::from_rgb(148, 163, 184)));
                            ui.label(egui::RichText::new("COMMAND").strong().color(egui::Color32::from_rgb(148, 163, 184)));
                            ui.label(egui::RichText::new("ACTION").strong().color(egui::Color32::from_rgb(148, 163, 184)));
                            ui.end_row();
                            for entry in &entries {
                                let icon = entry.icon();
                                ui.add(icon.size(16.0));
                                ui.label(&entry.name);
                                ui.label(&entry.location);
                                ui.add(egui::Label::new(&entry.command).truncate()).on_hover_text(&entry.command);
                                if ui.button("Remove").clicked() {
                                    let name = entry.name.clone();
                                    let location = entry.location.clone();
                                    self.start_startup_removal(name, location);
                                }
                                ui.end_row();
                            }
                        });
                    }
                });
            });
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new(
                "Removing an entry deletes it from the Windows Run registry key. Use with care.",
            )
            .size(12.0)
            .color(egui::Color32::GRAY),
        );
    }

    fn settings_ui(&mut self, ui: &mut egui::Ui) {
        page_heading(
            ui,
            "Settings & Safety",
            "What RustCleaner scans, and what it deliberately avoids.",
        );
        ui.add_space(12.0);
        safety_row(
            ui,
            "Recycle Bin",
            "Selected files are moved to the OS Recycle Bin / Trash. You can restore them there.",
        );
        safety_row(
            ui,
            "No permanent deletion",
            "There is no permanent-delete action in this version.",
        );
        safety_row(
            ui,
            "Recent files skipped",
            "The junk scan skips files modified within the last 24 hours.",
        );
        safety_row(
            ui,
            "Explicit scan targets",
            "The junk scan is limited to Windows and user temporary folders, browser cache folders, and matching thumbnail-cache files.",
        );
        safety_row(
            ui,
            "No telemetry",
            "Scanning and hashing run locally. File paths and contents are not uploaded.",
        );
        safety_row(
            ui,
            "No registry cleanup",
            "Registry cleaning, service tuning, driver updates, and memory optimizers are intentionally excluded.",
        );
        ui.add_space(16.0);
        egui::Frame::group(ui.style())
            .fill(egui::Color32::from_rgb(24, 32, 44))
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
            .corner_radius(egui::CornerRadius::same(12))
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ui.label(egui::RichText::new("Before cleaning").strong().size(13.0).color(egui::Color32::from_rgb(241, 245, 249)));
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Close browsers and applications before cleaning their caches. Review every selected path. A file may still be in use or protected by Windows; failed moves are reported and left untouched.")
                        .size(12.0)
                        .color(egui::Color32::from_rgb(148, 163, 184)),
                );
                ui.add_space(12.0);
                ui.label(egui::RichText::new("Limits").strong().size(13.0).color(egui::Color32::from_rgb(241, 245, 249)));
                ui.add_space(6.0);
                ui.label(
                    egui::RichText::new("Directory scans are capped at 100,000 files per operation and do not follow symbolic links. Large-file and duplicate scans operate only inside the folder you choose.")
                        .size(12.0)
                        .color(egui::Color32::from_rgb(148, 163, 184)),
                );
            });
    }

    fn status_bar(&self, root_ui: &mut egui::Ui) {
        egui::Panel::bottom("status_bar")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(15, 23, 42))
                    .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
                    .inner_margin(egui::Margin::symmetric(14, 8)),
            )
            .show(root_ui, |ui| {
                ui.horizontal(|ui| {
                    let color = if self.status_is_error {
                        egui::Color32::from_rgb(239, 68, 68)
                    } else {
                        egui::Color32::from_rgb(74, 222, 128)
                    };
                    ui.label(egui::RichText::new("●").color(color));
                    ui.label(
                        egui::RichText::new(&self.status)
                            .size(11.5)
                            .color(egui::Color32::from_rgb(148, 163, 184)),
                    );
                    if self.scanning || self.is_trashing {
                        ui.spinner();
                    }
                });
            });
    }

    fn trash_confirmation(&mut self, ctx: &egui::Context) {
        if !self.confirm_trash {
            return;
        }
        let count = self.selected_paths().len();
        let bytes = self.selected_bytes();
        let mut open = self.confirm_trash;
        let mut confirm = false;
        let mut cancel = false;
        egui::Window::new("Confirm cleanup")
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(
                    egui::RichText::new(format!(
                        "Move {count} selected file(s), totaling {}, to the Recycle Bin?",
                        format::bytes(bytes)
                    ))
                    .size(13.0),
                );
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("This does not permanently delete the files. Review the list before continuing.")
                        .size(12.0)
                        .color(egui::Color32::from_rgb(148, 163, 184)),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ghost_button(ui, "Cancel").clicked() {
                        cancel = true;
                    }
                    if ui
                        .add_enabled(
                            count > 0,
                            egui::Button::new("Move to Recycle Bin")
                                .fill(egui::Color32::from_rgb(16, 185, 129))
                                .corner_radius(egui::CornerRadius::same(8)),
                        )
                        .clicked()
                    {
                        confirm = true;
                    }
                });
            });
        self.confirm_trash = open && !cancel && !confirm;
        if confirm {
            self.begin_trash();
        }
    }
}

impl eframe::App for RustCleanerApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_messages();
        if self.scanning || self.is_trashing {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.sidebar(ui);
        self.status_bar(ui);

        egui::Panel::top("title_bar")
            .frame(
                egui::Frame::new()
                    .fill(egui::Color32::from_rgb(15, 23, 42))
                    .inner_margin(egui::Margin::symmetric(24, 14)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        egui::RichText::new("SYSTEM HEALTH")
                            .size(10.0)
                            .strong()
                            .color(egui::Color32::GRAY),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new("LOCAL MODE  ·  SAFE CLEANUP")
                                .size(10.0)
                                .color(egui::Color32::from_rgb(130, 191, 176)),
                        );
                    });
                });
            });

        egui::CentralPanel::default()
            .frame(
                egui::Frame::central_panel(&ui.style())
                    .fill(egui::Color32::from_rgb(15, 23, 42))
                    .inner_margin(egui::Margin::same(24)),
            )
            .show(ui, |ui| match self.page {
                Page::Overview => self.overview_ui(ui),
                Page::Cleaner => self.cleaner_ui(ui),
                Page::LargeFiles => self.large_files_ui(ui),
                Page::Duplicates => self.duplicates_ui(ui),
                Page::Startup => self.startup_ui(ui),
                Page::Settings => self.settings_ui(ui),
            });

        self.trash_confirmation(&ctx);
    }
}

struct DiskSummary {
    primary_text: String,
    secondary_text: String,
    used_fraction: f32,
    bar_text: String,
}

fn disk_summary() -> DiskSummary {
    let Ok(disks) = sysinfo::Disks::new_with_refreshed_list() else {
        return DiskSummary {
            primary_text: "Disk information unavailable".to_owned(),
            secondary_text: "The operating system did not return disk information.".to_owned(),
            used_fraction: 0.0,
            bar_text: String::new(),
        };
    };
    let disk = disks
        .iter()
        .find(|disk| disk.mount_point().to_string_lossy().starts_with("C:"))
        .or_else(|| disks.iter().next());

    if let Some(disk) = disk {
        let total = disk.total_space();
        let free = disk.available_space();
        let used = total.saturating_sub(free);
        let fraction = if total > 0 {
            used as f32 / total as f32
        } else {
            0.0
        };
        DiskSummary {
            primary_text: format!("{} free", format::bytes(free)),
            secondary_text: format!(
                "{} used of {} · {}",
                format::bytes(used),
                format::bytes(total),
                disk.mount_point().display()
            ),
            used_fraction: fraction.clamp(0.0, 1.0),
            bar_text: format!("{}% used", (fraction * 100.0).round() as u32),
        }
    } else {
        DiskSummary {
            primary_text: "Disk information unavailable".to_owned(),
            secondary_text: "No mounted disks were reported by the system.".to_owned(),
            used_fraction: 0.0,
            bar_text: "".to_owned(),
        }
    }
}

fn nav_button(ui: &mut egui::Ui, current: &mut Page, page: Page, icon: Lucide, label: &str) {
    let active = *current == page;
    let height = 36.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let fill = if active {
        egui::Color32::from_rgb(30, 41, 59)
    } else if response.hovered() {
        egui::Color32::from_rgb(24, 32, 44)
    } else {
        egui::Color32::TRANSPARENT
    };
    let stroke = if active {
        egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85))
    } else {
        egui::Stroke::NONE
    };
    let icon_color = if active {
        egui::Color32::from_rgb(74, 222, 128)
    } else {
        egui::Color32::from_rgb(148, 163, 184)
    };
    let label_color = if active {
        egui::Color32::from_rgb(241, 245, 249)
    } else {
        egui::Color32::from_rgb(148, 163, 184)
    };
    ui.painter_at(rect)
        .rect(rect, 8.0, fill, stroke, egui::StrokeKind::Inside);
    let icon_size = 15.0;
    let gap = 8.0;
    let icon_rect = egui::Rect::from_min_size(
        egui::pos2(rect.left() + 11.0, rect.center().y - icon_size * 0.5),
        egui::Vec2::splat(icon_size),
    );
    ui.put(icon_rect, icon.size(icon_size).color(icon_color).image());
    let font_id = egui::FontId::new(12.5, egui::FontFamily::Proportional);
    ui.painter_at(rect).text(
        egui::pos2(rect.left() + 11.0 + icon_size + gap, rect.center().y - 6.0),
        egui::Align2::LEFT_TOP,
        label,
        font_id,
        label_color,
    );
    if response.clicked() {
        *current = page;
    }
}

fn section_label(ui: &mut egui::Ui, label: &str) {
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.label(
            egui::RichText::new(label)
                .size(10.0)
                .strong()
                .extra_letter_spacing(1.0)
                .color(egui::Color32::from_rgb(100, 116, 139)),
        );
    });
    ui.add_space(4.0);
}

fn page_heading(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    let t = shadcn_egui::Theme::current(ui.ctx());
    ui.label(
        egui::RichText::new(title)
            .size(22.0)
            .strong()
            .color(t.palette().foreground),
    );
    ui.label(
        egui::RichText::new(subtitle)
            .size(12.5)
            .color(t.palette().muted_foreground),
    );
}

fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(label)
            .fill(egui::Color32::from_rgb(16, 185, 129))
            .corner_radius(egui::CornerRadius::same(8)),
    )
}

fn ghost_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(label)
            .fill(egui::Color32::TRANSPARENT)
            .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
            .corner_radius(egui::CornerRadius::same(8)),
    )
}

fn empty_state(ui: &mut egui::Ui, title: &str, message: &str) {
    let t = shadcn_egui::Theme::current(ui.ctx());
    ui.vertical_centered(|ui| {
        ui.add_space(32.0);
        ui.label(
            egui::RichText::new("○")
                .size(40.0)
                .color(t.palette().muted_foreground),
        );
        ui.add_space(10.0);
        ui.label(egui::RichText::new(title).strong().size(15.0).color(t.palette().foreground));
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(message)
                .color(t.palette().muted_foreground)
                .size(12.5),
        );
        ui.add_space(32.0);
    });
}

fn action_card(ui: &mut egui::Ui, title: &str, description: &str, button: &str) -> bool {
    let mut clicked = false;
    egui::Frame::group(ui.style())
        .fill(egui::Color32::from_rgb(24, 32, 44))
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::same(16))
        .show(ui, |ui| {
            ui.set_min_height(120.0);
            ui.label(egui::RichText::new(title).strong().size(14.0));
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(description)
                    .size(11.5)
                    .color(egui::Color32::from_rgb(148, 163, 184)),
            );
            ui.add_space(14.0);
            clicked = ui
                .link(
                    egui::RichText::new(button)
                        .size(11.5)
                        .strong()
                        .color(egui::Color32::from_rgb(74, 222, 128)),
                )
                .clicked();
        });
    clicked
}

fn safety_row(ui: &mut egui::Ui, heading: &str, detail: &str) {
    egui::Frame::group(ui.style())
        .fill(egui::Color32::from_rgb(24, 32, 44))
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgb(51, 65, 85)))
        .inner_margin(egui::Margin::same(12))
        .corner_radius(egui::CornerRadius::same(8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("✓")
                        .color(egui::Color32::from_rgb(74, 222, 128))
                        .strong(),
                );
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.label(egui::RichText::new(heading).strong().size(12.5));
                    ui.label(
                        egui::RichText::new(detail)
                            .size(11.0)
                            .color(egui::Color32::from_rgb(148, 163, 184)),
                    );
                });
            });
        });
    ui.add_space(6.0);
}
