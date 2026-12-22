use crate::icons::{IconKind, icon, icon_button};
use crate::model::{
    AppSettings, DiffKind, Entry, LogSummary, ScanState, Snapshot, format_bytes, format_count,
    format_delta, format_modified, format_timestamp,
};
use crate::scanner::{ScanMsg, start_scan};
use crate::snapshot::{compute_log, load_snapshot, save_snapshot_atomic};
use crate::treemap::{PALETTE, TreemapItem, build_rounded_gradient_shape, draw_rounded_gradient_rect, draw_tile, layout_treemap};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::Receiver,
};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Overview,
    Log,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsTab {
    General,
    TreeList,
    Treemap,
    Filtering,
}

#[derive(Clone, Copy)]
struct Theme {
    app_bg: Color32,
    white: Color32,
    subtle: Color32,
    mint: Color32,
    header_bot: Color32,
    card_bot: Color32,
    teal: Color32,
    teal_dark: Color32,
    text_main: Color32,
    text_muted: Color32,
    text_warm: Color32,
    is_dark: bool,
}

impl Theme {
    fn from_t(t: f32) -> Self {
        let lerp = |a: Color32, b: Color32| {
            Color32::from_rgb(
                (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
                (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
                (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
            )
        };
        Self {
            app_bg: lerp(Color32::from_rgb(245, 247, 249), Color32::from_rgb(20, 25, 31)),
            white: lerp(Color32::WHITE, Color32::from_rgb(30, 37, 45)),
            subtle: lerp(Color32::from_rgb(241, 244, 246), Color32::from_rgb(40, 49, 59)),
            mint: lerp(Color32::from_rgb(229, 241, 237), Color32::from_rgb(32, 62, 56)),
            header_bot: lerp(Color32::from_rgb(243, 250, 248), Color32::from_rgb(24, 31, 38)),
            card_bot: lerp(Color32::from_rgb(241, 246, 245), Color32::from_rgb(25, 31, 38)),
            teal: lerp(Color32::from_rgb(56, 148, 129), Color32::from_rgb(73, 170, 145)),
            teal_dark: lerp(Color32::from_rgb(38, 125, 110), Color32::from_rgb(112, 207, 182)),
            text_main: lerp(Color32::from_rgb(37, 43, 50), Color32::from_rgb(230, 237, 243)),
            text_muted: lerp(Color32::from_rgb(122, 132, 142), Color32::from_rgb(142, 154, 168)),
            text_warm: lerp(Color32::from_rgb(175, 107, 80), Color32::from_rgb(224, 148, 116)),
            is_dark: t > 0.5,
        }
    }
}

pub struct StoriumApp {
    page: Page,
    root: Option<String>,
    scan_roots: Vec<PathBuf>,
    selected: Option<String>,
    focused: Option<String>,
    entries: HashMap<String, Entry>,
    children_index: HashMap<String, Vec<String>>,
    expanded_dirs: HashSet<String>,
    filter_text: String,

    scan_state: ScanState,
    scan_rx: Option<Receiver<ScanMsg>>,
    pick_rx: Option<Receiver<Option<PathBuf>>>,
    snapshot_rx: Option<Receiver<Option<Snapshot>>>,
    available_drives: Vec<String>,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    started_at: Option<Instant>,
    elapsed_secs: u64,
    last_scan_at: u64,
    current_dir: String,
    skipped_count: u64,
    main_skip_reason: Option<String>,

    previous_snapshot: Option<Snapshot>,
    log_summary: Option<LogSummary>,
    selected_log_idx: Option<usize>,

    dirty: bool,
    last_cache_rebuild: Instant,
    cached_children: Vec<Entry>,
    cached_types: Vec<(String, u64)>,

    delete_confirm: Option<Entry>,
    show_add_modal: bool,
    show_dots_menu: bool,
    show_settings_modal: bool,
    show_about_modal: bool,
    settings_tab: SettingsTab,
    settings: AppSettings,
    modal_selected: HashSet<String>,
    modal_custom: Vec<PathBuf>,
    status_note: Option<String>,

    screenshot_out: Option<PathBuf>,
    screenshot_requested: bool,
    screenshot_frames: u32,
    auto_save_snapshot: bool,
}

impl Default for StoriumApp {
    fn default() -> Self {
        Self {
            page: Page::Overview,
            root: None,
            scan_roots: Vec::new(),
            selected: None,
            focused: None,
            entries: HashMap::new(),
            children_index: HashMap::new(),
            expanded_dirs: HashSet::new(),
            filter_text: String::new(),
            scan_state: ScanState::Idle,
            scan_rx: None,
            pick_rx: None,
            snapshot_rx: None,
            available_drives: Vec::new(),
            cancel: Arc::new(AtomicBool::new(false)),
            pause: Arc::new(AtomicBool::new(false)),
            started_at: None,
            elapsed_secs: 0,
            last_scan_at: 0,
            current_dir: String::new(),
            skipped_count: 0,
            main_skip_reason: None,
            previous_snapshot: None,
            log_summary: None,
            selected_log_idx: None,
            dirty: false,
            last_cache_rebuild: Instant::now(),
            cached_children: Vec::new(),
            cached_types: Vec::new(),
            delete_confirm: None,
            show_add_modal: false,
            show_dots_menu: false,
            show_settings_modal: false,
            show_about_modal: false,
            settings_tab: SettingsTab::General,
            settings: AppSettings::default(),
            modal_selected: HashSet::new(),
            modal_custom: Vec::new(),
            status_note: None,
            screenshot_out: None,
            screenshot_requested: false,
            screenshot_frames: 0,
            auto_save_snapshot: false,
        }
    }
}

impl StoriumApp {
    pub fn with_options(
        path: Option<PathBuf>,
        initial_page: Option<Page>,
        initial_modal: Option<String>,
        force_dark: bool,
        screenshot_out: Option<PathBuf>,
        auto_save_snapshot: bool,
        ctx: &egui::Context,
    ) -> Self {
        load_windows_fonts(ctx);
        apply_light_style(ctx);
        let mut app = Self::default();
        app.settings = load_settings();
        if force_dark {
            app.settings.dark_mode = true;
        }
        app.available_drives = detect_local_drives();
        if let Some(first_drv) = app.available_drives.first() {
            app.modal_selected.insert(first_drv.clone());
        }
        if let Some(pg) = initial_page {
            app.page = pg;
        }
        match initial_modal.as_deref() {
            Some("add") => app.show_add_modal = true,
            Some("settings") => app.show_settings_modal = true,
            Some("about") => app.show_about_modal = true,
            _ => {}
        }
        app.screenshot_out = screenshot_out;
        app.auto_save_snapshot = auto_save_snapshot;
        if let Some(p) = path {
            if p.exists() {
                app.begin_scan_many(vec![p], ctx);
            }
        }
        app
    }

    fn begin_scan(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.begin_scan_many(vec![path], ctx);
    }

    fn begin_scan_many(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let valid: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
        if valid.is_empty() {
            self.scan_state = ScanState::Error("No valid folder or drive selected".to_string());
            return;
        }
        if self.scan_state.is_busy() {
            self.cancel.store(true, Ordering::Relaxed);
        }
        self.scan_roots = valid.clone();

        let (root_str, virtual_parent) = if valid.len() == 1 {
            (valid[0].to_string_lossy().to_string(), None)
        } else {
            let names: Vec<String> = valid
                .iter()
                .map(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| p.to_string_lossy().trim_end_matches('\\').to_string())
                })
                .collect();
            let vroot = format!("Selected ({})", names.join(", "));
            (vroot.clone(), Some(vroot))
        };

        self.root = Some(root_str.clone());
        self.selected = Some(root_str.clone());
        self.focused = Some(root_str.clone());
        self.entries.clear();
        self.children_index.clear();
        self.expanded_dirs.clear();
        self.expanded_dirs.insert(root_str.clone());
        self.filter_text.clear();
        self.cached_children.clear();
        self.cached_types.clear();
        self.status_note = None;
        self.delete_confirm = None;

        if let Some(vname) = &virtual_parent {
            self.entries.insert(
                vname.clone(),
                Entry {
                    path: vname.clone(),
                    parent: String::new(),
                    name: vname.clone(),
                    size: 0,
                    count: 0,
                    dir: true,
                    modified: 0,
                    category: "Folder".to_string(),
                    error: None,
                },
            );
        }

        self.previous_snapshot = None;
        self.log_summary = None;
        self.selected_log_idx = None;
        let (snap_tx, snap_rx) = std::sync::mpsc::channel();
        self.snapshot_rx = Some(snap_rx);
        let snap_root = root_str.clone();
        let snap_ctx = ctx.clone();
        std::thread::spawn(move || {
            let loaded = load_snapshot(&snap_root);
            let _ = snap_tx.send(loaded);
            snap_ctx.request_repaint();
        });

        self.cancel = Arc::new(AtomicBool::new(false));
        self.pause = Arc::new(AtomicBool::new(false));
        self.scan_state = ScanState::Scanning;
        self.started_at = Some(Instant::now());
        self.elapsed_secs = 0;
        self.skipped_count = 0;
        self.main_skip_reason = None;
        self.current_dir = valid[0]
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| root_str.clone());

        let patterns: Vec<String> = self
            .settings
            .exclude_patterns
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        self.scan_rx = Some(start_scan(
            valid,
            virtual_parent,
            self.settings.skip_symlinks,
            patterns,
            self.cancel.clone(),
            self.pause.clone(),
            ctx.clone(),
        ));
        self.dirty = true;
    }

    fn open_folder_picker(&mut self, ctx: &egui::Context) {
        if self.pick_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.pick_rx = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new().pick_folder();
            let _ = tx.send(picked);
            ctx.request_repaint();
        });
    }

    fn poll_snapshot(&mut self) {
        let Some(rx) = self.snapshot_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(snap) => {
                self.previous_snapshot = snap;
                if !self.scan_state.is_busy() {
                    self.recompute_log();
                }
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.snapshot_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
    }

    fn poll_picker(&mut self, ctx: &egui::Context) {
        let Some(rx) = self.pick_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(Some(path)) => {
                if self.show_add_modal {
                    let s = path.to_string_lossy().to_string();
                    if !self.modal_custom.contains(&path) {
                        self.modal_custom.push(path);
                    }
                    self.modal_selected.insert(s);
                } else {
                    self.begin_scan(path, ctx);
                }
            }
            Ok(None) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.pick_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
        }
    }

    fn poll_scanner(&mut self) {
        let Some(rx) = self.scan_rx.take() else {
            return;
        };
        let mut finished = false;
        let frame_budget = Instant::now();
        while let Ok(msg) = rx.try_recv() {
            match msg {
                ScanMsg::Batch(batch) => {
                    for e in batch {
                        let path = e.path.clone();
                        let size = e.size;
                        let mut parent = e.parent.clone();
                        if !self.entries.contains_key(&path) && !parent.is_empty() {
                            self.children_index
                                .entry(parent.clone())
                                .or_default()
                                .push(path.clone());
                        }
                        self.entries.insert(path, e);
                        while let Some(p) = self.entries.get_mut(&parent) {
                            p.size = p.size.saturating_add(size);
                            p.count = p.count.saturating_add(1);
                            parent = p.parent.clone();
                        }
                    }
                    self.dirty = true;
                }
                ScanMsg::Progress {
                    current_dir,
                    skipped,
                    main_reason,
                } => {
                    self.current_dir = current_dir;
                    self.skipped_count = skipped;
                    self.main_skip_reason = main_reason;
                }
                ScanMsg::Done {
                    cancelled,
                    skipped,
                    main_reason,
                } => {
                    finished = true;
                    self.skipped_count = skipped;
                    self.main_skip_reason = main_reason;
                    if let Some(st) = self.started_at {
                        self.elapsed_secs = st.elapsed().as_secs();
                    }
                    self.last_scan_at = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_secs();
                    self.scan_state = if cancelled {
                        ScanState::Cancelled
                    } else if skipped > 0 {
                        ScanState::CompleteWithSkipped
                    } else {
                        ScanState::Complete
                    };
                    self.recompute_log();
                    if self.auto_save_snapshot && self.scan_state.can_save_snapshot() {
                        self.auto_save_snapshot = false;
                        self.save_snapshot();
                    }
                    self.dirty = true;
                    break;
                }
            }
            if frame_budget.elapsed() >= std::time::Duration::from_millis(12) {
                break;
            }
        }
        if !finished {
            self.scan_rx = Some(rx);
            if let Some(st) = self.started_at {
                if self.scan_state == ScanState::Scanning {
                    self.elapsed_secs = st.elapsed().as_secs();
                }
            }
        }
    }

    fn recompute_log(&mut self) {
        if let Some(prev) = &self.previous_snapshot {
            self.log_summary = Some(compute_log(
                &self.entries,
                prev,
                self.scan_state.is_partial(),
            ));
            self.selected_log_idx = Some(0);
        } else {
            self.log_summary = None;
            self.selected_log_idx = None;
        }
    }

    fn rebuild_caches(&mut self) {
        if !self.dirty {
            return;
        }
        if self.scan_state == ScanState::Scanning
            && self.last_cache_rebuild.elapsed() < std::time::Duration::from_millis(320)
        {
            return;
        }
        self.dirty = false;
        self.last_cache_rebuild = Instant::now();

        let Some(sel) = &self.selected else {
            self.cached_children.clear();
            self.cached_types.clear();
            return;
        };

        let filter = self.filter_text.trim().to_lowercase();
        let mut children: Vec<Entry> = self
            .children_index
            .get(sel)
            .map(|paths| {
                paths
                    .iter()
                    .filter_map(|p| self.entries.get(p))
                    .filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter))
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        children.sort_by(|a, b| b.size.cmp(&a.size).then_with(|| a.name.cmp(&b.name)));
        self.cached_children = children;

        // Walk subtree via children_index (avoids scanning unrelated entries in the map)
        let mut kinds: BTreeMap<String, u64> = BTreeMap::new();
        let mut stack = vec![sel.clone()];
        let mut visited = 0usize;
        while let Some(dir_path) = stack.pop() {
            if let Some(child_paths) = self.children_index.get(&dir_path) {
                for cp in child_paths {
                    if let Some(e) = self.entries.get(cp) {
                        if e.dir {
                            stack.push(e.path.clone());
                        } else {
                            *kinds.entry(e.category.clone()).or_default() += e.size;
                        }
                    }
                    visited += 1;
                    if self.scan_state == ScanState::Scanning && visited > 40_000 {
                        break;
                    }
                }
            }
            if self.scan_state == ScanState::Scanning && visited > 40_000 {
                break;
            }
        }
        let mut types: Vec<(String, u64)> = kinds.into_iter().collect();
        types.sort_by(|a, b| b.1.cmp(&a.1));
        types.truncate(8);
        self.cached_types = types;
    }

    fn select_folder(&mut self, path: String) {
        if self.entries.get(&path).is_some_and(|e| e.dir) {
            self.selected = Some(path.clone());
            self.focused = Some(path.clone());
            self.expanded_dirs.insert(path);
            self.dirty = true;
        }
    }

    fn go_up(&mut self) {
        if let Some(sel) = &self.selected {
            if Some(sel) == self.root.as_ref() {
                return;
            }
            if let Some(e) = self.entries.get(sel) {
                let parent = e.parent.clone();
                if self.entries.contains_key(&parent) {
                    self.selected = Some(parent.clone());
                    self.focused = Some(parent);
                    self.dirty = true;
                }
            }
        }
    }

    fn save_snapshot(&mut self) {
        let Some(root) = &self.root else { return };
        if !self.scan_state.can_save_snapshot() {
            self.status_note = Some("Finish a scan before saving a snapshot.".to_string());
            return;
        }
        let snap = Snapshot {
            root: root.clone(),
            at: if self.last_scan_at > 0 {
                self.last_scan_at
            } else {
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs()
            },
            partial: self.scan_state.is_partial(),
            entries: self.entries.values().cloned().collect(),
        };
        match save_snapshot_atomic(&snap) {
            Ok(()) => {
                self.previous_snapshot = Some(snap);
                self.recompute_log();
                self.status_note = Some("Snapshot saved".to_string());
            }
            Err(err) => {
                self.status_note = Some(err);
            }
        }
    }

    fn execute_delete(&mut self, target: Entry) {
        if self.scan_state.is_busy() {
            self.status_note = Some("Pause or finish scan before deleting.".to_string());
            return;
        }
        match trash::delete(&target.path) {
            Ok(()) => {
                self.remove_entry_from_model(&target);
                self.status_note = Some(format!("Moved {} to Recycle Bin", target.name));
            }
            Err(err) => {
                self.status_note = Some(format!("Delete failed: {}", err));
            }
        }
    }

    fn remove_entry_from_model(&mut self, target: &Entry) {
        let removed_size = target.size;
        let removed_count = if target.dir {
            let prefix_slash = format!("{}\\", target.path.trim_end_matches('\\'));
            let to_remove: Vec<String> = self
                .entries
                .keys()
                .filter(|k| *k == &target.path || k.starts_with(&prefix_slash))
                .cloned()
                .collect();
            let count = to_remove.len() as u64;
            for k in &to_remove {
                self.entries.remove(k);
                self.children_index.remove(k);
            }
            count
        } else {
            self.entries.remove(&target.path);
            1
        };
        if let Some(siblings) = self.children_index.get_mut(&target.parent) {
            siblings.retain(|p| p != &target.path);
        }

        let mut parent = target.parent.clone();
        while let Some(p) = self.entries.get_mut(&parent) {
            p.size = p.size.saturating_sub(removed_size);
            p.count = p.count.saturating_sub(removed_count);
            parent = p.parent.clone();
        }

        if self.selected.as_deref() == Some(&target.path) {
            self.selected = Some(target.parent.clone());
        }
        self.focused = self.selected.clone();
        self.recompute_log();
        self.dirty = true;
    }

    fn open_in_explorer(entry: &Entry) {
        if entry.dir {
            let _ = std::process::Command::new("explorer.exe")
                .arg(&entry.path)
                .spawn();
        } else {
            let _ = std::process::Command::new("explorer.exe")
                .arg(format!("/select,{}", entry.path))
                .spawn();
        }
    }

    fn total_scanned_size(&self) -> u64 {
        self.root
            .as_ref()
            .and_then(|r| self.entries.get(r))
            .map(|e| e.size)
            .unwrap_or(0)
    }

    fn status_label(&self) -> String {
        match &self.scan_state {
            ScanState::Idle => "Ready".to_string(),
            ScanState::Scanning => format!("Scanning · {} items", format_count(self.entries.len() as u64)),
            ScanState::Paused => format!("Paused · {} items", format_count(self.entries.len() as u64)),
            ScanState::Complete => format!("Scan complete · {} items", format_count(self.entries.len() as u64)),
            ScanState::CompleteWithSkipped => format!(
                "Scan complete · {} skipped (partial)",
                format_count(self.skipped_count)
            ),
            ScanState::Cancelled => "Stopped · partial results".to_string(),
            ScanState::Error(e) => format!("Error · {}", e),
        }
    }
}

impl eframe::App for StoriumApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        Color32::TRANSPARENT.to_normalized_gamma_f32()
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_picker(ctx);
        self.poll_snapshot();
        self.poll_scanner();
        self.rebuild_caches();

        if self.scan_state == ScanState::Scanning {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }

        // Optional automated screenshot capture for visual verification
        if let Some(out_path) = self.screenshot_out.clone() {
            let captured = ctx.input(|i| {
                i.events.iter().find_map(|ev| {
                    if let egui::Event::Screenshot { image, .. } = ev {
                        Some(image.clone())
                    } else {
                        None
                    }
                })
            });
            if let Some(img) = captured {
                let rgba = image::RgbaImage::from_raw(
                    img.width() as u32,
                    img.height() as u32,
                    img.as_raw().to_vec(),
                );
                if let Some(buf) = rgba {
                    let _ = buf.save(&out_path);
                }
                self.screenshot_out = None;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else if !self.screenshot_requested {
                self.screenshot_frames += 1;
                let ready = !self.scan_state.is_busy() && self.screenshot_frames >= 4;
                if ready {
                    self.screenshot_requested = true;
                    ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(
                        egui::UserData::default(),
                    ));
                } else {
                    ctx.request_repaint_after(std::time::Duration::from_millis(80));
                }
            }
        }

        let theme_t = ctx.animate_bool_with_time(
            egui::Id::new("storium_dark_mode_anim"),
            self.settings.dark_mode,
            0.22,
        );
        let th = Theme::from_t(theme_t);
        if ctx.style().visuals.dark_mode != th.is_dark
            || (theme_t - if self.settings.dark_mode { 1.0 } else { 0.0 }).abs() > 0.001
            || self.screenshot_frames == 0
        {
            apply_theme_style(ctx, &th);
        }

        let is_maximized = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
        let outer_margin = if is_maximized { 0 } else { 14 };
        let outer_radius = if is_maximized {
            CornerRadius::ZERO
        } else {
            CornerRadius::same(14)
        };
        let outer_frame = egui::Frame::new()
            .fill(th.app_bg)
            .corner_radius(outer_radius)
            .stroke(if is_maximized {
                Stroke::NONE
            } else {
                Stroke::new(
                    1.0_f32,
                    if th.is_dark {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 22)
                    } else {
                        Color32::from_rgba_unmultiplied(39, 54, 74, 38)
                    },
                )
            })
            .shadow(if is_maximized {
                egui::Shadow::NONE
            } else {
                egui::Shadow {
                    offset: [0, 10],
                    blur: 32,
                    spread: 2,
                    color: Color32::from_rgba_unmultiplied(12, 18, 28, if th.is_dark { 110 } else { 68 }),
                }
            })
            .inner_margin(Margin::ZERO);

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::same(outer_margin)))
            .show(ctx, |ui| {
                outer_frame.show(ui, |ui| {
                    let inner_ctx = ui;
                    // Top Header (borderless / macOS-style traffic lights on left + draggable)
                    egui::TopBottomPanel::top("header")
                        .exact_height(52.0)
                        .show_separator_line(false)
                        .frame(egui::Frame::new().fill(th.white).corner_radius(CornerRadius {
                            nw: outer_radius.nw,
                            ne: outer_radius.ne,
                            sw: 0,
                            se: 0,
                        }).inner_margin(Margin::symmetric(18, 10)))
                        .show_inside(inner_ctx, |ui| {
                            let header_rect = ui.max_rect().expand2(Vec2::new(19.0, 11.0));
                            draw_rounded_gradient_rect(
                                ui.painter(),
                                header_rect,
                                outer_radius.nw as f32,
                                th.white,
                                th.header_bot,
                            );

                            ui.horizontal_centered(|ui| {
                                // macOS-style traffic lights: Close (red), Minimize (yellow), Maximize/Fullscreen (green)
                                let lights_rect = ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 8.0;
                                    if traffic_light_btn(ui, Color32::from_rgb(255, 95, 87), TrafficKind::Close, "Close").clicked() {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                    }
                                    if traffic_light_btn(ui, Color32::from_rgb(254, 188, 46), TrafficKind::Minimize, "Minimize").clicked() {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
                                    }
                                    if traffic_light_btn(
                                        ui,
                                        Color32::from_rgb(40, 200, 64),
                                        TrafficKind::Maximize,
                                        if is_maximized { "Restore" } else { "Maximize" },
                                    )
                                    .clicked()
                                    {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                                    }
                                }).response.rect;

                                ui.add_space(12.0);
                                icon(ui, 18.0, IconKind::StoriumLogo, th.teal);
                                ui.label(RichText::new("Storium").size(17.0).color(th.text_main).strong());

                                let right_rect = ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    // Three-dots menu: Save snapshot, Settings, About
                                    let (dots_rect, dots_resp) = ui.allocate_exact_size(Vec2::new(34.0, 32.0), egui::Sense::click());
                                    let dots_hover = ctx.animate_bool_responsive(dots_resp.id, dots_resp.hovered() || self.show_dots_menu);
                                    let dots_bg = lerp_c(th.subtle, th.mint, dots_hover);
                                    ui.painter().rect_filled(dots_rect, CornerRadius::same(8), dots_bg);
                                    crate::icons::draw_icon(
                                        ui.painter(),
                                        egui::Rect::from_center_size(dots_rect.center(), Vec2::splat(14.0)),
                                        IconKind::Dots,
                                        th.text_main,
                                    );
                                    if dots_resp.clicked() {
                                        self.show_dots_menu = !self.show_dots_menu;
                                    }
                                    if self.show_dots_menu {
                                        let menu_w = 165.0_f32;
                                        let menu_pos = egui::Pos2::new(
                                            (dots_rect.right() - menu_w).max(16.0),
                                            dots_rect.bottom() + 6.0,
                                        );
                                        let menu_resp = egui::Area::new(ui.make_persistent_id("header_dots_menu"))
                                            .fixed_pos(menu_pos)
                                            .order(egui::Order::Foreground)
                                            .show(ctx, |ui| {
                                                let shadow_slot = ui.painter().add(egui::Shape::Noop);
                                                let bg_slot = ui.painter().add(egui::Shape::Noop);
                                                let frame_resp = egui::Frame::new()
                                                    .fill(Color32::TRANSPARENT)
                                                    .corner_radius(CornerRadius::same(10))
                                                    .inner_margin(Margin::same(6))
                                                    .show(ui, |ui| {
                                                        ui.set_width(menu_w - 12.0);
                                                        let can_save = self.scan_state.can_save_snapshot();
                                                        if ui
                                                            .add_enabled(
                                                                can_save,
                                                                egui::Button::new("Save snapshot")
                                                                    .fill(Color32::TRANSPARENT)
                                                                    .min_size(Vec2::new(ui.available_width(), 28.0))
                                                                    .corner_radius(CornerRadius::same(6)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.save_snapshot();
                                                            self.show_dots_menu = false;
                                                        }
                                                        let dm_label = if self.settings.dark_mode {
                                                            "Light mode"
                                                        } else {
                                                            "Dark mode"
                                                        };
                                                        if ui
                                                            .add(
                                                                egui::Button::new(dm_label)
                                                                    .fill(Color32::TRANSPARENT)
                                                                    .min_size(Vec2::new(ui.available_width(), 28.0))
                                                                    .corner_radius(CornerRadius::same(6)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.settings.dark_mode = !self.settings.dark_mode;
                                                            save_settings(&self.settings);
                                                            self.show_dots_menu = false;
                                                        }
                                                        ui.separator();
                                                        if ui
                                                            .add(
                                                                egui::Button::new("Settings...")
                                                                    .fill(Color32::TRANSPARENT)
                                                                    .min_size(Vec2::new(ui.available_width(), 28.0))
                                                                    .corner_radius(CornerRadius::same(6)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.show_settings_modal = true;
                                                            self.show_dots_menu = false;
                                                        }
                                                        if ui
                                                            .add(
                                                                egui::Button::new("About Storium")
                                                                    .fill(Color32::TRANSPARENT)
                                                                    .min_size(Vec2::new(ui.available_width(), 28.0))
                                                                    .corner_radius(CornerRadius::same(6)),
                                                            )
                                                            .clicked()
                                                        {
                                                            self.show_about_modal = true;
                                                            self.show_dots_menu = false;
                                                        }
                                                    });
                                                let r = frame_resp.response.rect;
                                                let sh = egui::Shadow {
                                                    offset: [0, 8],
                                                    blur: 22,
                                                    spread: 1,
                                                    color: Color32::from_rgba_unmultiplied(12, 18, 28, if th.is_dark { 100 } else { 42 }),
                                                };
                                                ui.painter().set(shadow_slot, sh.as_shape(r, CornerRadius::same(10)));
                                                ui.painter().set(
                                                    bg_slot,
                                                    build_rounded_gradient_shape(r, 10.0, th.white, th.card_bot),
                                                );
                                            });
                                        if ctx.input(|i| i.pointer.any_pressed())
                                            && !dots_resp.hovered()
                                            && !menu_resp.response.hovered()
                                        {
                                            self.show_dots_menu = false;
                                        }
                                    }

                                    ui.add_space(6.0);

                                    // Animated Segmented Pill Bar: Log | Overview (with sliding capsule)
                                    let pill_w = 140.0_f32;
                                    let pill_h = 32.0_f32;
                                    let (pill_rect, _) = ui.allocate_exact_size(Vec2::new(pill_w, pill_h), egui::Sense::hover());
                                    ui.painter().rect_filled(pill_rect, CornerRadius::same(10), th.subtle);

                                    let slide_t = ctx.animate_bool_with_time(
                                        egui::Id::new("nav_pill_slide"),
                                        self.page == Page::Overview,
                                        0.20,
                                    );
                                    let half_w = (pill_w - 6.0) * 0.5;
                                    let cap_x = pill_rect.left() + 3.0 + half_w * slide_t;
                                    let cap_rect = egui::Rect::from_min_size(
                                        egui::Pos2::new(cap_x, pill_rect.top() + 3.0),
                                        Vec2::new(half_w, pill_h - 6.0),
                                    );
                                    ui.painter().rect_filled(
                                        cap_rect.translate(Vec2::new(0.0, 1.5)),
                                        CornerRadius::same(7),
                                        Color32::from_rgba_unmultiplied(12, 18, 28, if th.is_dark { 60 } else { 18 }),
                                    );
                                    ui.painter().rect_filled(cap_rect, CornerRadius::same(7), th.white);

                                    let log_rect = egui::Rect::from_min_size(
                                        egui::Pos2::new(pill_rect.left() + 3.0, pill_rect.top() + 3.0),
                                        Vec2::new(half_w, pill_h - 6.0),
                                    );
                                    let ov_rect = egui::Rect::from_min_size(
                                        egui::Pos2::new(pill_rect.left() + 3.0 + half_w, pill_rect.top() + 3.0),
                                        Vec2::new(half_w, pill_h - 6.0),
                                    );
                                    let log_resp = ui.interact(log_rect, ui.id().with("nav_log"), egui::Sense::click());
                                    let ov_resp = ui.interact(ov_rect, ui.id().with("nav_ov"), egui::Sense::click());

                                    let log_col = lerp_c(th.teal_dark, th.text_muted, slide_t);
                                    let ov_col = lerp_c(th.text_muted, th.teal_dark, slide_t);
                                    let log_g = ui.painter().layout_no_wrap("Log".into(), egui::FontId::proportional(12.5), log_col);
                                    let ov_g = ui.painter().layout_no_wrap("Overview".into(), egui::FontId::proportional(12.5), ov_col);
                                    ui.painter().galley(log_rect.center() - log_g.size() * 0.5, log_g, log_col);
                                    ui.painter().galley(ov_rect.center() - ov_g.size() * 0.5, ov_g, ov_col);
                                    if log_resp.clicked() {
                                        self.page = Page::Log;
                                    }
                                    if ov_resp.clicked() {
                                        self.page = Page::Overview;
                                    }
                                }).response.rect;

                                // Allow dragging the borderless window from empty header space
                                let drag_left = lights_rect.right() + 90.0;
                                let drag_right = right_rect.left() - 80.0;
                                if drag_right > drag_left {
                                    let drag_rect = egui::Rect::from_min_max(
                                        egui::Pos2::new(drag_left, header_rect.top()),
                                        egui::Pos2::new(drag_right, header_rect.bottom()),
                                    );
                                    let drag_resp = ui.interact(
                                        drag_rect,
                                        ui.id().with("header_drag"),
                                        egui::Sense::click_and_drag(),
                                    );
                                    if drag_resp.drag_started() {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
                                    }
                                    if drag_resp.double_clicked() {
                                        ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(!is_maximized));
                                    }
                                }
                            });
                        });

                    // Footer
                    egui::TopBottomPanel::bottom("footer")
                        .exact_height(36.0)
                        .show_separator_line(false)
                        .frame(egui::Frame::new().fill(Color32::TRANSPARENT).corner_radius(CornerRadius {
                            nw: 0,
                            ne: 0,
                            sw: outer_radius.sw,
                            se: outer_radius.se,
                        }).inner_margin(Margin::symmetric(22, 8)))
                        .show_inside(inner_ctx, |ui| {
                            let foot_rect = ui.max_rect().expand2(Vec2::new(22.0, 8.0));
                            draw_rounded_gradient_rect(
                                ui.painter(),
                                foot_rect,
                                outer_radius.sw as f32,
                                th.white,
                                th.header_bot,
                            );
                            ui.horizontal_centered(|ui| {
                                let left_text = if let Some(note) = &self.status_note {
                                    note.clone()
                                } else if self.scan_state == ScanState::Scanning {
                                    "Scan running in background".to_string()
                                } else {
                                    self.status_label()
                                };
                                ui.label(RichText::new(left_text).size(11.5).color(th.text_muted));

                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let skip_text = if self.skipped_count > 0 {
                                        let reason = self
                                            .main_skip_reason
                                            .as_deref()
                                            .unwrap_or("Access/symlink");
                                        format!("{} items skipped ({})", format_count(self.skipped_count), reason)
                                    } else if self.root.is_some() {
                                        "0 items skipped".to_string()
                                    } else {
                                        "No location selected".to_string()
                                    };
                                    ui.label(RichText::new(skip_text).size(11.5).color(th.text_muted));
                                });
                            });
                        });

                    match self.page {
                        Page::Overview => self.render_overview(inner_ctx, ctx, &th),
                        Page::Log => self.render_log(inner_ctx, &th),
                    }
                });
            });

        // Add locations modal (multi-disk + custom folder)
        if self.show_add_modal {
            modal_overlay(ctx, &th, "add_locations_modal", 400.0, |ui| {
                ui.label(
                    RichText::new("Select locations to scan")
                        .size(16.0)
                        .strong()
                        .color(th.text_main),
                );
                ui.label(
                    RichText::new("Choose one or more local disks, or add custom folders.")
                        .size(12.0)
                        .color(th.text_muted),
                );
                ui.add_space(10.0);

                let drives = self.available_drives.clone();
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    for drv in &drives {
                        let mut checked = self.modal_selected.contains(drv);
                        let row_bg = if checked { th.mint } else { th.subtle };
                        egui::Frame::new()
                            .fill(row_bg)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                if ui
                                    .checkbox(
                                        &mut checked,
                                        RichText::new(format!("Local Disk ({})", drv.trim_end_matches('\\')))
                                            .size(13.0)
                                            .color(th.text_main),
                                    )
                                    .changed()
                                {
                                    if checked {
                                        self.modal_selected.insert(drv.clone());
                                    } else {
                                        self.modal_selected.remove(drv);
                                    }
                                }
                            });
                    }

                    let customs = self.modal_custom.clone();
                    for custom in &customs {
                        let s = custom.to_string_lossy().to_string();
                        let mut checked = self.modal_selected.contains(&s);
                        let row_bg = if checked { th.mint } else { th.subtle };
                        egui::Frame::new()
                            .fill(row_bg)
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(10, 7))
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                if ui
                                    .checkbox(
                                        &mut checked,
                                        RichText::new(&s).size(12.5).color(th.text_main),
                                    )
                                    .changed()
                                {
                                    if checked {
                                        self.modal_selected.insert(s);
                                    } else {
                                        self.modal_selected.remove(&s);
                                    }
                                }
                            });
                    }
                });

                ui.add_space(6.0);
                if icon_button(ui, IconKind::Plus, "Browse custom folder...", th.subtle, th.text_main).clicked() {
                    self.open_folder_picker(ctx);
                }

                ui.add_space(12.0);
                let count = self.modal_selected.len();
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let scan_btn = egui::Button::new(
                            RichText::new(format!("Scan ({})", count)).color(Color32::WHITE),
                        )
                        .fill(if count > 0 { th.teal } else { th.text_muted })
                        .min_size(Vec2::new(92.0, 32.0))
                        .corner_radius(CornerRadius::same(8));
                        if ui.add_enabled(count > 0, scan_btn).clicked() {
                            let mut chosen: Vec<PathBuf> = self
                                .available_drives
                                .iter()
                                .filter(|d| self.modal_selected.contains(*d))
                                .map(PathBuf::from)
                                .collect();
                            for c in &self.modal_custom {
                                let cs = c.to_string_lossy().to_string();
                                if self.modal_selected.contains(&cs) {
                                    chosen.push(c.clone());
                                }
                            }
                            self.show_add_modal = false;
                            self.begin_scan_many(chosen, ctx);
                        }

                        let cancel_btn = egui::Button::new(
                            RichText::new("Cancel").color(th.text_main),
                        )
                        .fill(th.subtle)
                        .min_size(Vec2::new(74.0, 32.0))
                        .corner_radius(CornerRadius::same(8));
                        if ui.add(cancel_btn).clicked() {
                            self.show_add_modal = false;
                        }
                    });
                });
            });
        }

        // Settings Modal (inspired by WinDirStat Options: General, Tree & List, Treemap, Filtering)
        if self.show_settings_modal {
            modal_overlay(ctx, &th, "settings_modal", 430.0, |ui| {
                ui.label(RichText::new("Settings").size(16.5).strong().color(th.text_main));
                ui.add_space(8.0);

                egui::Frame::new()
                    .fill(th.subtle)
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::same(3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (tab, label) in [
                                (SettingsTab::General, "General"),
                                (SettingsTab::TreeList, "Tree & List"),
                                (SettingsTab::Treemap, "Treemap"),
                                (SettingsTab::Filtering, "Filtering"),
                            ] {
                                let active = self.settings_tab == tab;
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(label)
                                                .size(12.5)
                                                .color(if active { th.teal_dark } else { th.text_muted }),
                                        )
                                        .fill(if active { th.white } else { Color32::TRANSPARENT })
                                        .corner_radius(CornerRadius::same(7)),
                                    )
                                    .clicked()
                                {
                                    self.settings_tab = tab;
                                }
                            }
                        });
                    });

                ui.add_space(12.0);
                match self.settings_tab {
                    SettingsTab::General => {
                        if ui
                            .checkbox(
                                &mut self.settings.dark_mode,
                                "Dark mode",
                            )
                            .changed()
                        {
                            save_settings(&self.settings);
                        }
                        ui.checkbox(
                            &mut self.settings.confirm_recycle_bin,
                            "Confirm before moving items to Recycle Bin",
                        );
                        ui.checkbox(
                            &mut self.settings.binary_units,
                            "Use binary size units (1024-based KB/MB/GB)",
                        );
                    }
                    SettingsTab::TreeList => {
                        ui.checkbox(
                            &mut self.settings.show_count_col,
                            "Show Items count column in Largest items",
                        );
                        ui.checkbox(
                            &mut self.settings.show_modified_col,
                            "Show Modified date column in Largest items",
                        );
                        ui.checkbox(
                            &mut self.settings.show_size_bars,
                            "Show relative size bar graphs in Largest items",
                        );
                    }
                    SettingsTab::Treemap => {
                        ui.checkbox(
                            &mut self.settings.treemap_labels,
                            "Show labels inside large treemap tiles",
                        );
                        ui.horizontal(|ui| {
                            ui.label("Tile spacing (px):");
                            ui.add(egui::Slider::new(&mut self.settings.treemap_gap, 2.0..=10.0));
                        });
                        ui.horizontal(|ui| {
                            ui.label("Max tiles displayed:");
                            ui.add(egui::Slider::new(&mut self.settings.treemap_max_tiles, 12..=64));
                        });
                    }
                    SettingsTab::Filtering => {
                        ui.checkbox(
                            &mut self.settings.skip_symlinks,
                            "Skip symlinks and junctions (prevents scan loops)",
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new("Exclude filename patterns (comma-separated):")
                                .size(12.5)
                                .color(th.text_main),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.exclude_patterns)
                                .hint_text("e.g. *.tmp, ~$*")
                                .desired_width(ui.available_width()),
                        );
                    }
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Save").color(Color32::WHITE))
                                    .fill(th.teal)
                                    .min_size(Vec2::new(74.0, 32.0))
                                    .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            save_settings(&self.settings);
                            self.show_settings_modal = false;
                        }
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Cancel").color(th.text_main))
                                    .fill(th.subtle)
                                    .min_size(Vec2::new(74.0, 32.0))
                                    .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            self.show_settings_modal = false;
                        }
                    });
                });
            });
        }

        // About Modal
        if self.show_about_modal {
            modal_overlay(ctx, &th, "about_modal", 340.0, |ui| {
                ui.horizontal(|ui| {
                    icon(ui, 20.0, IconKind::StoriumLogo, th.teal);
                    ui.label(RichText::new("Storium").size(17.0).strong().color(th.text_main));
                    ui.label(RichText::new("v0.3.0").size(12.0).color(th.text_muted));
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new("Native Rust desktop disk usage analyzer for Windows.")
                        .size(13.0)
                        .color(th.text_main),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new("Non-blocking background scanner, interactive squarified treemap, Recycle Bin cleanup without full rescan, and snapshot Log comparison.")
                        .size(12.0)
                        .color(th.text_muted),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new("Close").color(Color32::WHITE))
                                    .fill(th.teal)
                                    .min_size(Vec2::new(72.0, 30.0))
                                    .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            self.show_about_modal = false;
                        }
                    });
                });
            });
        }

        // Confirmation modal for Recycle Bin
        if let Some(target) = self.delete_confirm.clone() {
            modal_overlay(ctx, &th, "delete_confirm_modal", 360.0, |ui| {
                ui.label(
                    RichText::new(format!("Move \"{}\" to the Recycle Bin?", target.name))
                        .size(14.5)
                        .strong()
                        .color(th.text_main),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(format!(
                        "{} · {}",
                        format_bytes(target.size),
                        target.path
                    ))
                    .size(12.0)
                    .color(th.text_muted),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let confirm = egui::Button::new(
                            RichText::new("Move to Recycle Bin").color(Color32::WHITE),
                        )
                        .fill(th.text_warm)
                        .min_size(Vec2::new(140.0, 32.0))
                        .corner_radius(CornerRadius::same(8));
                        if ui.add(confirm).clicked() {
                            self.delete_confirm = None;
                            self.execute_delete(target);
                        }
                        let cancel = egui::Button::new("Cancel")
                            .fill(th.subtle)
                            .min_size(Vec2::new(72.0, 32.0))
                            .corner_radius(CornerRadius::same(8));
                        if ui.add(cancel).clicked() {
                            self.delete_confirm = None;
                        }
                    });
                });
            });
        }
    }
}

impl StoriumApp {
    fn render_overview(&mut self, parent_ui: &mut egui::Ui, ctx: &egui::Context, th: &Theme) {
        // Scan Bar
        egui::TopBottomPanel::top("scanbar")
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::symmetric(22, 12)))
            .show_inside(parent_ui, |ui| {
                let bar_bg_rect = ui.max_rect().expand2(Vec2::new(22.0, 12.0));
                draw_rounded_gradient_rect(
                    ui.painter(),
                    bar_bg_rect,
                    0.0,
                    th.white,
                    th.header_bot,
                );
                ui.horizontal(|ui| {
                    let current_drive_label = match &self.root {
                        Some(r) => {
                            let short = Path::new(r)
                                .file_name()
                                .map(|n| n.to_string_lossy().to_string())
                                .filter(|s| !s.is_empty())
                                .unwrap_or_else(|| r.clone());
                            short
                        }
                        None => "Drive".to_string(),
                    };
                    let mut picked_drive: Option<PathBuf> = None;
                    let mut open_picker = false;
                    let drives = self.available_drives.clone();

                    // Styled Drive dropdown matching height (34px), roundness (8px), and Storium theme
                    let btn_w = 112.0_f32;
                    let (drv_rect, drv_resp) =
                        ui.allocate_exact_size(Vec2::new(btn_w, 34.0), egui::Sense::click());
                    let drv_hover = ctx.animate_bool_responsive(drv_resp.id, drv_resp.hovered());
                    ui.painter().rect_filled(
                        drv_rect.translate(Vec2::new(0.0, 2.0 + drv_hover)),
                        CornerRadius::same(8),
                        Color32::from_rgba_unmultiplied(12, 18, 28, if th.is_dark { 50 } else { 22 }),
                    );
                    let drv_bg = lerp_c(th.subtle, th.mint, drv_hover);
                    ui.painter().rect_filled(drv_rect, CornerRadius::same(8), drv_bg);
                    let drv_galley = ui.painter().layout_no_wrap(
                        current_drive_label,
                        egui::FontId::proportional(13.0),
                        th.text_main,
                    );
                    let drv_text_pos = egui::Pos2::new(
                        drv_rect.left() + 12.0,
                        drv_rect.center().y - drv_galley.size().y * 0.5,
                    );
                    ui.painter().galley(drv_text_pos, drv_galley, th.text_main);
                    let chev_rect = egui::Rect::from_center_size(
                        egui::Pos2::new(drv_rect.right() - 14.0, drv_rect.center().y),
                        Vec2::splat(11.0),
                    );
                    crate::icons::draw_icon(ui.painter(), chev_rect, IconKind::ChevronDown, th.text_muted);

                    let popup_id = ui.make_persistent_id("drive_dropdown_popup");
                    if drv_resp.clicked() {
                        ui.memory_mut(|m| m.toggle_popup(popup_id));
                    }
                    egui::popup_below_widget(
                        ui,
                        popup_id,
                        &drv_resp,
                        egui::PopupCloseBehavior::CloseOnClick,
                        |ui| {
                            ui.set_min_width(170.0);
                            for drv in &drives {
                                let label = format!("Drive {}", drv.trim_end_matches('\\'));
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(label).size(13.0).color(th.text_main))
                                            .fill(Color32::TRANSPARENT)
                                            .min_size(Vec2::new(ui.available_width(), 30.0))
                                            .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                                {
                                    picked_drive = Some(PathBuf::from(drv));
                                }
                            }
                            if !drives.is_empty() {
                                ui.separator();
                            }
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Browse folder...").size(13.0).color(th.teal_dark))
                                        .fill(Color32::TRANSPARENT)
                                        .min_size(Vec2::new(ui.available_width(), 30.0))
                                        .corner_radius(CornerRadius::same(6)),
                                )
                                .clicked()
                            {
                                open_picker = true;
                            }
                        },
                    );
                    if let Some(p) = picked_drive {
                        self.begin_scan(p, ctx);
                    }
                    if open_picker {
                        self.open_folder_picker(ctx);
                    }

                    // Path pill (34px height, 8px radius)
                    let path_text = match &self.root {
                        Some(r) => format!("{}  ·  {}", r, format_bytes(self.total_scanned_size())),
                        None => "No folder selected — click Add folder to start scanning".to_string(),
                    };
                    let pill_w = (ui.available_width() - 280.0).max(160.0);
                    let (pill_rect, _) =
                        ui.allocate_exact_size(Vec2::new(pill_w, 34.0), egui::Sense::hover());
                    ui.painter().rect_filled(pill_rect, CornerRadius::same(8), th.subtle);
                    let pill_galley = ui.painter().layout(
                        path_text,
                        egui::FontId::proportional(13.0),
                        th.text_main,
                        pill_w - 24.0,
                    );
                    ui.painter().with_clip_rect(pill_rect.shrink(6.0)).galley(
                        egui::Pos2::new(
                            pill_rect.left() + 12.0,
                            pill_rect.center().y - pill_galley.size().y * 0.5,
                        ),
                        pill_galley,
                        th.text_main,
                    );

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.scan_state.is_busy() {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new("Cancel").color(th.text_main))
                                        .fill(th.subtle)
                                        .min_size(Vec2::new(72.0, 34.0))
                                        .corner_radius(CornerRadius::same(8)),
                                )
                                .clicked()
                            {
                                self.cancel.store(true, Ordering::Relaxed);
                            }

                            let is_paused = self.scan_state == ScanState::Paused;
                            let pause_resp = icon_button(
                                ui,
                                if is_paused { IconKind::Play } else { IconKind::Pause },
                                if is_paused { "Resume" } else { "Pause" },
                                th.teal,
                                Color32::WHITE,
                            );
                            if pause_resp.clicked() {
                                let next = !is_paused;
                                self.pause.store(next, Ordering::Relaxed);
                                self.scan_state = if next {
                                    ScanState::Paused
                                } else {
                                    ScanState::Scanning
                                };
                            }
                        } else if !self.scan_roots.is_empty() {
                            if icon_button(
                                ui,
                                IconKind::Rescan,
                                "Rescan",
                                th.teal,
                                Color32::WHITE,
                            )
                            .clicked()
                            {
                                let roots = self.scan_roots.clone();
                                self.begin_scan_many(roots, ctx);
                            }
                        }

                        if icon_button(
                            ui,
                            IconKind::Plus,
                            "Add folder",
                            th.subtle,
                            th.text_main,
                        )
                        .clicked()
                        {
                            self.show_add_modal = true;
                        }
                    });
                });

                ui.add_space(10.0);

                // Thin green progress bar (4px)
                let (bar_rect, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 4.0), egui::Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(bar_rect, CornerRadius::same(2), th.subtle);
                let fill_frac = match self.scan_state {
                    ScanState::Idle => 0.0,
                    ScanState::Scanning => {
                        let t = (ui.input(|i| i.time) * 0.65) % 1.0;
                        0.25 + 0.55 * t as f32
                    }
                    ScanState::Paused => 0.5,
                    ScanState::Complete | ScanState::CompleteWithSkipped => 1.0,
                    ScanState::Cancelled => 0.72,
                    ScanState::Error(_) => 0.0,
                };
                if fill_frac > 0.0 {
                    let fill_col = match self.scan_state {
                        ScanState::Paused | ScanState::Cancelled => Color32::from_rgb(198, 152, 92),
                        _ => Color32::from_rgb(72, 175, 148),
                    };
                    let fill_rect = egui::Rect::from_min_size(
                        bar_rect.min,
                        Vec2::new(bar_rect.width() * fill_frac, bar_rect.height()),
                    );
                    painter.rect_filled(fill_rect, CornerRadius::same(2), fill_col);
                }

                ui.add_space(6.0);

                ui.horizontal(|ui| {
                    let status_col = if self.scan_state.is_partial() {
                        th.text_warm
                    } else if self.scan_state == ScanState::Idle {
                        th.text_muted
                    } else {
                        th.teal_dark
                    };
                    ui.label(RichText::new(self.status_label()).size(12.0).strong().color(status_col));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mins = self.elapsed_secs / 60;
                        let secs = self.elapsed_secs % 60;
                        ui.label(
                            RichText::new(format!("{:02}:{:02}", mins, secs))
                                .size(12.0)
                                .color(th.text_muted),
                        );
                    });
                });
            });

        // Left Column: Folders
        egui::SidePanel::left("folders_pane")
            .exact_width(245.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(16)))
            .show_inside(parent_ui, |ui| {
                ui.label(RichText::new("Folders").size(11.5).color(th.text_muted));
                ui.add_space(8.0);

                let total_size = self.total_scanned_size();
                let sub = match self.scan_state {
                    ScanState::Idle => "no scan yet",
                    ScanState::Scanning | ScanState::Paused => "scanned so far",
                    ScanState::Complete => "total size",
                    ScanState::CompleteWithSkipped | ScanState::Cancelled => "partial results",
                    ScanState::Error(_) => "scan error",
                };
                soft_card(ui, th, |ui| {
                    ui.label(
                        RichText::new(format_bytes(total_size))
                            .size(21.0)
                            .strong()
                            .color(th.text_main),
                    );
                    ui.label(RichText::new(sub).size(11.5).color(th.text_muted));
                });

                ui.add_space(10.0);

                let tree_height = if self.scan_state.is_busy() {
                    (ui.available_height() - 88.0).max(120.0)
                } else {
                    ui.available_height()
                };
                egui::ScrollArea::vertical()
                    .max_height(tree_height)
                    .show(ui, |ui| {
                        if let Some(root) = self.root.clone() {
                            self.render_tree_node(ui, &root, 0, th);
                        } else {
                            ui.label(
                                RichText::new("Choose a folder to begin")
                                    .size(12.5)
                                    .color(th.text_muted),
                            );
                        }
                    });

                if self.scan_state.is_busy() {
                    ui.add_space(10.0);
                    soft_card(ui, th, |ui| {
                        ui.label(
                            RichText::new("Currently scanning")
                                .size(11.0)
                                .color(th.text_muted),
                        );
                        ui.add_space(4.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("●").size(10.0).color(th.teal));
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&self.current_dir).size(12.5).color(th.text_main),
                                )
                                .truncate(),
                            );
                        });
                    });
                }
            });

        // Right Column: File types & Selection
        egui::SidePanel::right("details_pane")
            .exact_width(240.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(16)))
            .show_inside(parent_ui, |ui| {
                ui.label(RichText::new("File types").size(11.5).color(th.text_muted));
                ui.add_space(8.0);

                if let Some(sel) = &self.selected {
                    let sel_entry = self.entries.get(sel).cloned();
                    let sel_name = sel_entry
                        .as_ref()
                        .map(|e| e.name.clone())
                        .unwrap_or_else(|| sel.clone());
                    let sel_size = sel_entry.as_ref().map(|e| e.size).unwrap_or(0);

                    soft_card(ui, th, |ui| {
                        ui.label(
                            RichText::new(format_bytes(sel_size))
                                .size(20.0)
                                .strong()
                                .color(th.text_main),
                        );
                        ui.add(
                            egui::Label::new(RichText::new(sel_name).size(11.5).color(th.text_muted))
                                .truncate(),
                        );
                    });

                    ui.add_space(10.0);
                    if self.cached_types.is_empty() {
                        ui.label(
                            RichText::new("No files in this folder")
                                .size(12.0)
                                .color(th.text_muted),
                        );
                    } else {
                        for (idx, (ext, sz)) in self.cached_types.iter().enumerate() {
                            let dot_col = PALETTE[idx % PALETTE.len()].1;
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").size(10.0).color(dot_col));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(ext).size(12.5).color(th.text_main),
                                    )
                                    .truncate(),
                                );
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        ui.label(
                                            RichText::new(format_bytes(*sz))
                                                .size(12.0)
                                                .color(th.text_muted),
                                        );
                                    },
                                );
                            });
                        }
                    }
                } else {
                    soft_card(ui, th, |ui| {
                        ui.label(RichText::new("0 B").size(20.0).strong().color(th.text_main));
                        ui.label(
                            RichText::new("No folder selected")
                                .size(11.5)
                                .color(th.text_muted),
                        );
                    });
                }

                ui.add_space(16.0);

                // Selection detail card
                if let Some(focus_path) = &self.focused {
                    if let Some(item) = self.entries.get(focus_path).cloned() {
                        soft_card(ui, th, |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&item.name)
                                        .size(13.0)
                                        .strong()
                                        .color(th.text_main),
                                )
                                .truncate(),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                RichText::new(&item.path)
                                    .size(11.0)
                                    .color(th.text_muted),
                            );
                            ui.add_space(6.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    format_bytes(item.size),
                                    if item.dir { "Folder" } else { &item.category }
                                ))
                                .size(12.0)
                                .color(th.teal_dark),
                            );
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Open").size(12.0).color(th.text_main),
                                        )
                                        .fill(th.subtle)
                                        .corner_radius(CornerRadius::same(7)),
                                    )
                                    .clicked()
                                {
                                    Self::open_in_explorer(&item);
                                }

                                let can_delete = !self.scan_state.is_busy()
                                    && Some(&item.path) != self.root.as_ref();
                                let del_btn = egui::Button::new(
                                    RichText::new("Delete")
                                        .size(12.0)
                                        .color(if can_delete { th.text_warm } else { th.text_muted }),
                                )
                                .fill(th.subtle)
                                .corner_radius(CornerRadius::same(7));
                                if ui.add_enabled(can_delete, del_btn).clicked() {
                                    if self.settings.confirm_recycle_bin {
                                        self.delete_confirm = Some(item);
                                    } else {
                                        self.execute_delete(item);
                                    }
                                }
                            });
                        });
                    }
                }
            });

        // Center Column: Largest items + Space map
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(18)))
            .show_inside(parent_ui, |ui| {
                // Largest items header
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Largest items")
                            .size(14.5)
                            .strong()
                            .color(th.text_main),
                    );
                    if self.selected.is_some() && self.selected != self.root {
                        if icon_button(ui, IconKind::UpArrow, "Up", th.white, th.text_main).clicked() {
                            self.go_up();
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new("Size ↓").size(12.0).color(th.text_muted));
                        let filter_res = ui.add(
                            egui::TextEdit::singleline(&mut self.filter_text)
                                .hint_text("Filter folder...")
                                .desired_width(140.0),
                        );
                        if filter_res.changed() {
                            self.dirty = true;
                        }
                    });
                });

                ui.add_space(8.0);

                // Table header
                let avail_w = ui.available_width();
                let name_w = (avail_w * 0.44).max(140.0);
                let size_w = (avail_w * 0.17).max(70.0);
                let items_w = (avail_w * 0.15).max(60.0);
                let mod_w = (avail_w * 0.16).max(75.0);

                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    left_cell(ui, name_w - 8.0, RichText::new("Name").size(11.5).color(th.text_muted));
                    left_cell(ui, size_w, RichText::new("Size").size(11.5).color(th.text_muted));
                    left_cell(ui, items_w, RichText::new("Items").size(11.5).color(th.text_muted));
                    left_cell(ui, mod_w, RichText::new("Modified").size(11.5).color(th.text_muted));
                });

                let table_h = (ui.available_height() * 0.44).clamp(150.0, 260.0);
                let mut open_folder: Option<String> = None;
                let mut focus_item: Option<String> = None;

                egui::ScrollArea::vertical()
                    .id_salt("largest_items_scroll")
                    .max_height(table_h)
                    .min_scrolled_height(table_h)
                    .show(ui, |ui| {
                        ui.set_min_width(avail_w);
                        if self.root.is_none() {
                            ui.add_space(40.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("Choose a folder to analyze disk usage")
                                        .size(13.0)
                                        .color(th.text_muted),
                                );
                            });
                            return;
                        }
                        if self.cached_children.is_empty() {
                            ui.add_space(30.0);
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("No matching items in this folder")
                                        .size(12.5)
                                        .color(th.text_muted),
                                );
                            });
                            return;
                        }

                        for (idx, item) in self.cached_children.iter().take(200).enumerate() {
                            let is_focused = self.focused.as_deref() == Some(&item.path);
                            let row_bg = if is_focused {
                                th.mint
                            } else {
                                Color32::TRANSPARENT
                            };
                            let resp = egui::Frame::new()
                                .fill(row_bg)
                                .corner_radius(CornerRadius::same(7))
                                .inner_margin(Margin::symmetric(8, 7))
                                .show(ui, |ui| {
                                    ui.set_min_width(avail_w - 16.0);
                                    ui.horizontal(|ui| {
                                        ui.allocate_ui_with_layout(
                                            Vec2::new(name_w - 8.0, 20.0),
                                            egui::Layout::left_to_right(egui::Align::Center),
                                            |ui| {
                                                ui.set_min_width(name_w - 8.0);
                                                ui.set_max_width(name_w - 8.0);
                                                if item.dir {
                                                    draw_folder_icon(ui);
                                                } else {
                                                    ui.label(
                                                        RichText::new("●")
                                                            .size(10.0)
                                                            .color(PALETTE[idx % PALETTE.len()].1),
                                                    );
                                                }
                                                ui.add(
                                                    egui::Label::new(
                                                        RichText::new(&item.name)
                                                            .size(12.5)
                                                            .color(th.text_main),
                                                    )
                                                    .truncate(),
                                                );
                                            },
                                        );
                                        left_cell(ui, size_w, RichText::new(format_bytes(item.size)).size(12.0).color(th.text_muted));
                                        let count_str = if item.dir {
                                            format_count(item.count)
                                        } else {
                                            "—".to_string()
                                        };
                                        left_cell(ui, items_w, RichText::new(count_str).size(12.0).color(th.text_muted));
                                        left_cell(ui, mod_w, RichText::new(format_modified(item.modified)).size(12.0).color(th.text_muted));
                                        if item.dir {
                                            ui.label(RichText::new("›").size(13.0).color(th.text_muted));
                                        }
                                    });
                                })
                                .response
                                .interact(egui::Sense::click());

                            if resp.clicked() {
                                focus_item = Some(item.path.clone());
                            }
                            if resp.double_clicked() && item.dir {
                                open_folder = Some(item.path.clone());
                            }
                        }
                    });

                ui.add_space(14.0);

                // Space map header
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("Space map")
                            .size(14.5)
                            .strong()
                            .color(th.text_main),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new("Treemap").size(12.0).color(th.text_muted));
                    });
                });
                ui.add_space(6.0);

                // Treemap area
                let map_h = ui.available_height().max(150.0);
                let (map_rect, _) = ui.allocate_exact_size(
                    Vec2::new(ui.available_width(), map_h),
                    egui::Sense::hover(),
                );

                if self.cached_children.is_empty() {
                    ui.painter().rect_filled(
                        map_rect,
                        CornerRadius::same(10),
                        th.subtle,
                    );
                    ui.painter().text(
                        map_rect.center(),
                        egui::Align2::CENTER_CENTER,
                        if self.root.is_none() {
                            "Space map will appear after scanning"
                        } else {
                            "No sized items to display"
                        },
                        egui::FontId::proportional(13.0),
                        th.text_muted,
                    );
                } else {
                    let items: Vec<TreemapItem> = self
                        .cached_children
                        .iter()
                        .take(self.settings.treemap_max_tiles)
                        .map(|e| TreemapItem {
                            path: e.path.clone(),
                            name: e.name.clone(),
                            size: e.size,
                            count: e.count,
                            dir: e.dir,
                        })
                        .collect();
                    let tiles = layout_treemap(&items, map_rect, self.settings.treemap_gap);
                    let parent_total = self
                        .selected
                        .as_ref()
                        .and_then(|s| self.entries.get(s))
                        .map(|e| e.size)
                        .unwrap_or(1);
                    let pointer_pos = ui.input(|i| i.pointer.hover_pos());

                    for tile in &tiles {
                        let resp = ui.interact(
                            tile.rect,
                            ui.id().with(&tile.item.path),
                            egui::Sense::click(),
                        );
                        let is_hovered = pointer_pos.is_some_and(|p| tile.rect.contains(p));
                        let hover_t = ctx.animate_bool_responsive(resp.id.with("tile_hover"), is_hovered);
                        let is_focused = self.focused.as_deref() == Some(&tile.item.path);
                        draw_tile(
                            ui.painter(),
                            tile,
                            is_focused,
                            hover_t,
                            self.settings.treemap_labels,
                            parent_total,
                        );

                        let pct = if parent_total > 0 {
                            (tile.item.size as f64 / parent_total as f64) * 100.0
                        } else {
                            0.0
                        };
                        let tip = if tile.item.dir {
                            format!(
                                "{}\n{} ({:.1}%) · {} items",
                                tile.item.name,
                                format_bytes(tile.item.size),
                                pct,
                                format_count(tile.item.count)
                            )
                        } else {
                            format!(
                                "{}\n{} ({:.1}%)",
                                tile.item.name,
                                format_bytes(tile.item.size),
                                pct
                            )
                        };
                        resp.clone().on_hover_text(tip);

                        if resp.clicked() {
                            focus_item = Some(tile.item.path.clone());
                        }
                        if resp.double_clicked() && tile.item.dir {
                            open_folder = Some(tile.item.path.clone());
                        }
                    }
                }

                if let Some(p) = focus_item {
                    self.focused = Some(p);
                }
                if let Some(p) = open_folder {
                    self.select_folder(p);
                }
            });
    }

    fn render_tree_node(&mut self, ui: &mut egui::Ui, path: &str, depth: usize, th: &Theme) {
        let Some(entry) = self.entries.get(path).cloned() else {
            return;
        };
        if !entry.dir {
            return;
        }
        let is_selected = self.selected.as_deref() == Some(path);
        let is_expanded = self.expanded_dirs.contains(path);

        let mut child_dirs: Vec<Entry> = self
            .children_index
            .get(path)
            .map(|paths| {
                paths
                    .iter()
                    .filter_map(|p| self.entries.get(p))
                    .filter(|e| e.dir)
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        child_dirs.sort_by(|a, b| b.size.cmp(&a.size));

        let bg = if is_selected { th.mint } else { Color32::TRANSPARENT };
        let resp = egui::Frame::new()
            .fill(bg)
            .corner_radius(CornerRadius::same(7))
            .inner_margin(Margin::symmetric(6, 5))
            .show(ui, |ui| {
                let row_w = ui.available_width();
                let size_text = format_bytes(entry.size);
                let size_col_w = 56.0_f32;
                let indent_w = (depth as f32) * 12.0;
                let name_max_w = (row_w - indent_w - size_col_w - 38.0).max(36.0);

                ui.horizontal(|ui| {
                    ui.add_space(indent_w);
                    let arrow_resp = if child_dirs.is_empty() {
                        ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::hover()).1
                    } else {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(12.0), egui::Sense::click());
                        crate::icons::draw_icon(
                            ui.painter(),
                            r,
                            if is_expanded { IconKind::ChevronDown } else { IconKind::ChevronRight },
                            th.text_muted,
                        );
                        resp
                    };
                    if arrow_resp.clicked() {
                        if is_expanded {
                            self.expanded_dirs.remove(path);
                        } else {
                            self.expanded_dirs.insert(path.to_string());
                        }
                    }
                    if depth == 0 {
                        icon(ui, 13.0, IconKind::Overview, th.teal);
                    } else {
                        draw_folder_icon(ui);
                    }
                    ui.allocate_ui_with_layout(
                        Vec2::new(name_max_w, 18.0),
                        egui::Layout::left_to_right(egui::Align::Center),
                        |ui| {
                            ui.set_max_width(name_max_w);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&entry.name)
                                        .size(12.5)
                                        .color(if is_selected { th.teal_dark } else { th.text_main }),
                                )
                                .truncate(),
                            );
                        },
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new(size_text)
                                .size(11.0)
                                .color(th.text_muted),
                        );
                    });
                });
            })
            .response
            .interact(egui::Sense::click());

        if resp.clicked() {
            self.select_folder(path.to_string());
        }

        if is_expanded {
            for child in child_dirs.into_iter().take(40) {
                self.render_tree_node(ui, &child.path, depth + 1, th);
            }
        }
    }

    fn render_log(&mut self, parent_ui: &mut egui::Ui, th: &Theme) {
        // Right detail card for selected log row
        egui::SidePanel::right("log_details")
            .exact_width(230.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(16)))
            .show_inside(parent_ui, |ui| {
                ui.label(RichText::new("Selected change").size(13.0).strong().color(th.text_main));
                ui.add_space(10.0);
                if let (Some(log), Some(idx)) = (&self.log_summary, self.selected_log_idx) {
                    if let Some(row) = log.rows.get(idx) {
                        soft_card(ui, th, |ui| {
                            ui.label(RichText::new(&row.name).size(14.0).strong().color(th.text_main));
                            ui.add_space(4.0);
                            ui.label(RichText::new(&row.path).size(11.0).color(th.text_muted));
                            ui.add_space(8.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} · {}",
                                    row.kind.label(),
                                    format_delta(row.delta)
                                ))
                                .size(12.0)
                                .strong()
                                .color(if row.delta >= 0 { th.text_warm } else { th.teal_dark }),
                            );
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Current size").size(12.0).color(th.text_muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format_bytes(row.curr_size)).size(12.0).strong().color(th.text_main));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Previous size").size(12.0).color(th.text_muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format_bytes(row.prev_size)).size(12.0).color(th.text_muted));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Files added").size(12.0).color(th.text_muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format_count(log.files_added)).size(12.0).color(th.text_muted));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("Files removed").size(12.0).color(th.text_muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format_count(log.files_removed)).size(12.0).color(th.text_muted));
                            });
                        });

                        let additions: Vec<_> = log
                            .rows
                            .iter()
                            .filter(|r| !r.dir && r.delta > 0)
                            .take(3)
                            .collect();
                        if !additions.is_empty() {
                            ui.add_space(12.0);
                            soft_card(ui, th, |ui| {
                                ui.label(
                                    RichText::new("Largest additions")
                                        .size(12.5)
                                        .strong()
                                        .color(th.text_main),
                                );
                                ui.add_space(6.0);
                                for add in additions {
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&add.name)
                                                    .size(12.0)
                                                    .color(th.text_muted),
                                            )
                                            .truncate(),
                                        );
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(
                                                    RichText::new(format_delta(add.delta))
                                                        .size(12.0)
                                                        .strong()
                                                        .color(th.text_warm),
                                                );
                                            },
                                        );
                                    });
                                }
                            });
                        }
                    }
                } else {
                    soft_card(ui, th, |ui| {
                        ui.label(RichText::new("No selection").size(13.0).color(th.text_muted));
                    });
                }
            });

        // Main Log area
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(22)))
            .show_inside(parent_ui, |ui| {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Log").size(22.0).strong().color(th.text_main));
                        let sub = match &self.root {
                            Some(r) => format!("Since previous snapshot · {}", r),
                            None => "Scan a folder to compare with a saved snapshot".to_string(),
                        };
                        ui.label(RichText::new(sub).size(12.0).color(th.text_muted));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if let Some(log) = &self.log_summary {
                            ui.label(
                                RichText::new(format!("Snapshot · {}", format_timestamp(log.snapshot_at)))
                                    .size(12.0)
                                    .color(th.text_muted),
                            );
                        }
                    });
                });

                ui.add_space(16.0);

                let Some(log) = self.log_summary.clone() else {
                    soft_card(ui, th, |ui| {
                        ui.label(
                            RichText::new("Save a snapshot, then scan the same location again.")
                                .size(14.0)
                                .color(th.text_main),
                        );
                        ui.add_space(8.0);
                        if self.scan_state.can_save_snapshot() {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new("Save snapshot").color(Color32::WHITE),
                                    )
                                    .fill(th.teal)
                                    .corner_radius(CornerRadius::same(8)),
                                )
                                .clicked()
                            {
                                self.save_snapshot();
                            }
                        }
                    });
                    return;
                };

                if log.current_partial || log.snapshot_partial {
                    egui::Frame::new()
                        .fill(th.subtle)
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 8))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new("Partial results — this comparison is based on an incomplete or skipped-item scan.")
                                    .size(12.0)
                                    .color(th.text_warm),
                            );
                        });
                    ui.add_space(12.0);
                }

                // 3 Stat Cards
                ui.columns(3, |cols| {
                    soft_card(&mut cols[0], th, |ui| {
                        ui.label(RichText::new("Net change").size(11.5).color(th.text_muted));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format_delta(log.net_change))
                                .size(21.0)
                                .strong()
                                .color(if log.net_change >= 0 { th.text_warm } else { th.teal_dark }),
                        );
                    });
                    soft_card(&mut cols[1], th, |ui| {
                        ui.label(RichText::new("Added").size(11.5).color(th.text_muted));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("+{}", format_bytes(log.added_bytes)))
                                .size(21.0)
                                .strong()
                                .color(th.text_main),
                        );
                    });
                    soft_card(&mut cols[2], th, |ui| {
                        ui.label(RichText::new("Removed").size(11.5).color(th.text_muted));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("−{}", format_bytes(log.removed_bytes)))
                                .size(21.0)
                                .strong()
                                .color(th.text_main),
                        );
                    });
                });

                ui.add_space(18.0);
                ui.label(RichText::new("Biggest changes").size(14.5).strong().color(th.text_main));
                ui.add_space(8.0);

                if log.rows.is_empty() {
                    soft_card(ui, th, |ui| {
                        ui.label(
                            RichText::new("No size changes detected since the saved snapshot.")
                                .size(13.0)
                                .color(th.text_muted),
                        );
                    });
                    return;
                }

                let avail_w = ui.available_width();
                let path_w = (avail_w * 0.46).max(160.0);
                let delta_w = (avail_w * 0.18).max(80.0);
                let now_w = (avail_w * 0.18).max(75.0);
                let kind_w = (avail_w * 0.14).max(65.0);

                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    left_cell(ui, path_w - 8.0, RichText::new("Path").size(11.5).color(th.text_muted));
                    left_cell(ui, delta_w, RichText::new("Delta").size(11.5).color(th.text_muted));
                    left_cell(ui, now_w, RichText::new("Now").size(11.5).color(th.text_muted));
                    left_cell(ui, kind_w, RichText::new("Change").size(11.5).color(th.text_muted));
                });

                let root_prefix = self.root.as_deref().unwrap_or("");
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.set_min_width(avail_w);
                    for (idx, row) in log.rows.iter().enumerate() {
                        let selected = self.selected_log_idx == Some(idx);
                        let bg = if selected { th.mint } else { Color32::from_white_alpha(150) };
                        let rel_path = row
                            .path
                            .strip_prefix(root_prefix)
                            .map(|s| s.trim_start_matches(['\\', '/']))
                            .filter(|s| !s.is_empty())
                            .unwrap_or(&row.name);
                        let resp = egui::Frame::new()
                            .fill(bg)
                            .corner_radius(CornerRadius::same(7))
                            .inner_margin(Margin::symmetric(8, 8))
                            .show(ui, |ui| {
                                ui.set_min_width(avail_w - 16.0);
                                ui.horizontal(|ui| {
                                    ui.allocate_ui_with_layout(
                                        Vec2::new(path_w - 8.0, 20.0),
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.set_min_width(path_w - 8.0);
                                            ui.set_max_width(path_w - 8.0);
                                            if row.dir {
                                                draw_folder_icon(ui);
                                            } else {
                                                icon(ui, 13.0, IconKind::File, th.text_muted);
                                            }
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(rel_path)
                                                        .size(12.0)
                                                        .color(th.text_main),
                                                )
                                                .truncate(),
                                            );
                                        },
                                    );
                                    let delta_col = match row.kind {
                                        DiffKind::Added | DiffKind::Grown => th.text_warm,
                                        DiffKind::Removed | DiffKind::Shrunk => th.teal_dark,
                                    };
                                    left_cell(
                                        ui,
                                        delta_w,
                                        RichText::new(format_delta(row.delta))
                                            .size(12.0)
                                            .strong()
                                            .color(delta_col),
                                    );
                                    left_cell(
                                        ui,
                                        now_w,
                                        RichText::new(format_bytes(row.curr_size))
                                            .size(12.0)
                                            .color(th.text_muted),
                                    );
                                    left_cell(
                                        ui,
                                        kind_w,
                                        RichText::new(row.kind.label())
                                            .size(12.0)
                                            .color(th.text_muted),
                                    );
                                });
                            })
                            .response
                            .interact(egui::Sense::click());

                        if resp.clicked() {
                            self.selected_log_idx = Some(idx);
                        }
                    }
                });
            });
    }
}

#[derive(Clone, Copy)]
enum TrafficKind {
    Close,
    Minimize,
    Maximize,
}

fn traffic_light_btn(
    ui: &mut egui::Ui,
    color: Color32,
    kind: TrafficKind,
    tooltip: &str,
) -> egui::Response {
    let size = 13.0_f32;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    let p = ui.painter();
    let c = rect.center();
    let fill = if resp.hovered() {
        color.gamma_multiply(0.9)
    } else {
        color
    };
    p.circle_filled(c, size * 0.5, fill);

    if resp.hovered() {
        let fg = Color32::from_black_alpha(170);
        let st = Stroke::new(1.3_f32, fg);
        match kind {
            TrafficKind::Close => {
                let d = 2.8_f32;
                p.line_segment([egui::Pos2::new(c.x - d, c.y - d), egui::Pos2::new(c.x + d, c.y + d)], st);
                p.line_segment([egui::Pos2::new(c.x + d, c.y - d), egui::Pos2::new(c.x - d, c.y + d)], st);
            }
            TrafficKind::Minimize => {
                let d = 3.2_f32;
                p.line_segment([egui::Pos2::new(c.x - d, c.y), egui::Pos2::new(c.x + d, c.y)], st);
            }
            TrafficKind::Maximize => {
                let d = 2.8_f32;
                p.line_segment([egui::Pos2::new(c.x - d, c.y), egui::Pos2::new(c.x + d, c.y)], st);
                p.line_segment([egui::Pos2::new(c.x, c.y - d), egui::Pos2::new(c.x, c.y + d)], st);
            }
        }
    }

    resp.on_hover_text(tooltip)
}

fn modal_overlay(
    ctx: &egui::Context,
    th: &Theme,
    id: &str,
    width: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let screen = ctx.screen_rect();
    let fade_t = ctx.animate_bool_with_time(egui::Id::new(id).with("fade"), true, 0.16);
    egui::Area::new(egui::Id::new(id).with("backdrop"))
        .fixed_pos(screen.min)
        .order(egui::Order::Middle)
        .interactable(true)
        .show(ctx, |ui| {
            ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter().rect_filled(
                screen.shrink(14.0),
                CornerRadius::same(14),
                Color32::from_black_alpha((if th.is_dark { 110.0 } else { 55.0 } * fade_t) as u8),
            );
        });

    egui::Area::new(egui::Id::new(id))
        .anchor(egui::Align2::CENTER_CENTER, Vec2::new(0.0, (1.0 - fade_t) * 10.0))
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            let shadow_slot = ui.painter().add(egui::Shape::Noop);
            let bg_slot = ui.painter().add(egui::Shape::Noop);
            let resp = egui::Frame::new()
                .fill(Color32::TRANSPARENT)
                .corner_radius(CornerRadius::same(14))
                .inner_margin(Margin::same(18))
                .show(ui, |ui| {
                    ui.set_width(width);
                    add_contents(ui);
                });
            let rect = resp.response.rect;
            let shadow = egui::Shadow {
                offset: [0, 12],
                blur: 32,
                spread: 2,
                color: Color32::from_rgba_unmultiplied(12, 18, 28, if th.is_dark { 130 } else { 72 }),
            };
            ui.painter().set(shadow_slot, shadow.as_shape(rect, CornerRadius::same(14)));
            ui.painter().set(
                bg_slot,
                build_rounded_gradient_shape(rect, 14.0, th.white, th.card_bot),
            );
        });
}

fn settings_file() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Storium").join("settings.json")
}

fn load_settings() -> AppSettings {
    std::fs::read(settings_file())
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_settings(s: &AppSettings) {
    let path = settings_file();
    if let Some(p) = path.parent() {
        let _ = std::fs::create_dir_all(p);
    }
    if let Ok(bytes) = serde_json::to_vec_pretty(s) {
        let _ = std::fs::write(path, bytes);
    }
}

fn detect_local_drives() -> Vec<String> {
    let mut drives = Vec::new();
    for letter in b'C'..=b'Z' {
        let drv = format!("{}:\\", letter as char);
        if Path::new(&drv).exists() {
            drives.push(drv);
        }
    }
    drives
}

fn draw_folder_icon(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0, 12.0), egui::Sense::hover());
    let p = ui.painter();
    let tab = egui::Rect::from_min_size(rect.min, Vec2::new(6.5, 3.0));
    p.rect_filled(tab, CornerRadius::same(1), Color32::from_rgb(230, 182, 62));
    let body = egui::Rect::from_min_size(
        egui::Pos2::new(rect.min.x, rect.min.y + 2.0),
        Vec2::new(14.0, 9.5),
    );
    p.rect_filled(body, CornerRadius::same(2), Color32::from_rgb(245, 201, 86));
}

fn lerp_c(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    Color32::from_rgb(
        (a.r() as f32 + (b.r() as f32 - a.r() as f32) * t) as u8,
        (a.g() as f32 + (b.g() as f32 - a.g() as f32) * t) as u8,
        (a.b() as f32 + (b.b() as f32 - a.b() as f32) * t) as u8,
    )
}

fn apply_theme_style(ctx: &egui::Context, th: &Theme) {
    let mut style = (*ctx.style()).clone();
    style.visuals = if th.is_dark {
        egui::Visuals::dark()
    } else {
        egui::Visuals::light()
    };
    style.visuals.panel_fill = th.app_bg;
    style.visuals.window_fill = th.white;
    style.visuals.window_stroke = Stroke::NONE;
    style.visuals.window_corner_radius = CornerRadius::same(10);
    style.visuals.popup_shadow = egui::Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(12, 18, 28, if th.is_dark { 90 } else { 38 }),
    };
    style.visuals.extreme_bg_color = th.subtle;
    style.visuals.selection.bg_fill = th.mint;
    style.visuals.selection.stroke = Stroke::NONE;
    style.visuals.widgets.inactive.bg_fill = th.white;
    style.visuals.widgets.inactive.weak_bg_fill = th.white;
    style.visuals.widgets.inactive.bg_stroke = Stroke::NONE;
    style.visuals.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, th.text_main);
    style.visuals.widgets.hovered.bg_fill = th.mint;
    style.visuals.widgets.hovered.weak_bg_fill = th.mint;
    style.visuals.widgets.hovered.bg_stroke = Stroke::NONE;
    style.visuals.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, th.teal_dark);
    style.visuals.widgets.active.bg_fill = th.mint;
    style.visuals.widgets.active.weak_bg_fill = th.mint;
    style.visuals.widgets.active.bg_stroke = Stroke::NONE;
    style.visuals.widgets.active.fg_stroke = Stroke::new(1.0_f32, th.teal_dark);
    style.visuals.widgets.noninteractive.bg_stroke = Stroke::NONE;
    style.visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, th.text_main);
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 8.0);
    ctx.set_style(style);
}

fn apply_light_style(ctx: &egui::Context) {
    apply_theme_style(ctx, &Theme::from_t(0.0));
}

fn left_cell(ui: &mut egui::Ui, width: f32, text: RichText) {
    ui.allocate_ui_with_layout(
        Vec2::new(width, 20.0),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(width);
            ui.set_max_width(width);
            ui.add(egui::Label::new(text).truncate());
        },
    );
}

fn load_windows_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let mut loaded = Vec::new();
    for (name, path) in [
        ("segoe_ui", "C:\\Windows\\Fonts\\segoeui.ttf"),
        ("segoe_sym", "C:\\Windows\\Fonts\\seguisym.ttf"),
        ("segoe_emj", "C:\\Windows\\Fonts\\seguiemj.ttf"),
    ] {
        if let Ok(bytes) = std::fs::read(path) {
            fonts.font_data.insert(
                name.to_owned(),
                std::sync::Arc::new(egui::FontData::from_owned(bytes)),
            );
            loaded.push(name.to_owned());
        }
    }
    if !loaded.is_empty() {
        if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
            for name in loaded.into_iter().rev() {
                fam.insert(0, name);
            }
        }
        ctx.set_fonts(fonts);
    }
}

fn soft_card(ui: &mut egui::Ui, th: &Theme, add_contents: impl FnOnce(&mut egui::Ui)) {
    let shadow_slot = ui.painter().add(egui::Shape::Noop);
    let bg_slot = ui.painter().add(egui::Shape::Noop);
    let resp = egui::Frame::new()
        .fill(Color32::TRANSPARENT)
        .corner_radius(CornerRadius::same(11))
        .inner_margin(Margin::same(14))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
    let rect = resp.response.rect;
    let shadow = egui::Shadow {
        offset: [0, 6],
        blur: 20,
        spread: 1,
        color: Color32::from_rgba_unmultiplied(12, 18, 28, if th.is_dark { 75 } else { 34 }),
    };
    ui.painter().set(shadow_slot, shadow.as_shape(rect, CornerRadius::same(11)));
    ui.painter().set(
        bg_slot,
        build_rounded_gradient_shape(rect, 11.0, th.white, th.card_bot),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delete_updates_parents_and_caches_without_rescan() {
        let mut app = StoriumApp::default();
        app.root = Some("C:\\root".into());
        app.selected = Some("C:\\root".into());
        app.entries.insert(
            "C:\\root".into(),
            Entry {
                path: "C:\\root".into(),
                parent: "".into(),
                name: "root".into(),
                size: 1500,
                count: 2,
                dir: true,
                modified: 0,
                category: "Folder".into(),
                error: None,
            },
        );
        app.entries.insert(
            "C:\\root\\sub".into(),
            Entry {
                path: "C:\\root\\sub".into(),
                parent: "C:\\root".into(),
                name: "sub".into(),
                size: 1000,
                count: 1,
                dir: true,
                modified: 0,
                category: "Folder".into(),
                error: None,
            },
        );
        let file = Entry {
            path: "C:\\root\\sub\\big.bin".into(),
            parent: "C:\\root\\sub".into(),
            name: "big.bin".into(),
            size: 1000,
            count: 0,
            dir: false,
            modified: 0,
            category: ".bin".into(),
            error: None,
        };
        app.entries.insert(file.path.clone(), file.clone());
        app.children_index
            .insert("C:\\root".into(), vec!["C:\\root\\sub".into()]);
        app.children_index
            .insert("C:\\root\\sub".into(), vec![file.path.clone()]);

        app.remove_entry_from_model(&file);
        app.rebuild_caches();

        assert!(!app.entries.contains_key("C:\\root\\sub\\big.bin"));
        assert_eq!(app.entries["C:\\root\\sub"].size, 0);
        assert_eq!(app.entries["C:\\root\\sub"].count, 0);
        assert_eq!(app.entries["C:\\root"].size, 500);
        assert_eq!(app.entries["C:\\root"].count, 1);
        assert!(app.cached_types.is_empty());
    }
}
