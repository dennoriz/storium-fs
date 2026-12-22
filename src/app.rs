use crate::icons::{IconKind, compact_icon_button, icon, icon_button};
use crate::model::{
    AppSettings, DiffKind, DriveInfo, Entry, LogSummary, ScanState, Snapshot, format_bytes,
    format_count, format_delta, format_modified, format_timestamp, query_drive_space,
};
use crate::safety::{CleanupCategory, classify_cleanup_file, evaluate_safety_lang};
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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum SortColumn {
    Name,
    Size,
    Items,
    Modified,
}

struct DeleteOutcome {
    deleted: Vec<Entry>,
    last_err: Option<String>,
    permanent: bool,
}

fn tr<'a>(lang: &str, en: &'a str, id_gaul: &'a str) -> &'a str {
    if lang == "id_gaul" {
        id_gaul
    } else {
        en
    }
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
    selected_items: HashSet<String>,
    selection_anchor: Option<usize>,
    entries: HashMap<String, Entry>,
    children_index: HashMap<String, Vec<String>>,
    expanded_dirs: HashSet<String>,
    filter_text: String,

    scan_state: ScanState,
    scan_rx: Option<Receiver<ScanMsg>>,
    pick_rx: Option<Receiver<Option<PathBuf>>>,
    snapshot_rx: Option<Receiver<Option<Snapshot>>>,
    delete_rx: Option<Receiver<DeleteOutcome>>,
    delete_in_progress: Option<String>,
    available_drives: Vec<DriveInfo>,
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
    sort_col: SortColumn,
    sort_desc: bool,
    cached_children: Vec<Entry>,
    cached_types: Vec<(String, u64)>,
    types_stack: Vec<String>,
    types_accum: BTreeMap<String, u64>,
    types_computing: bool,

    cleanup_totals: HashMap<CleanupCategory, u64>,
    cleanup_paths: HashMap<CleanupCategory, Vec<String>>,
    active_cleanup: Option<CleanupCategory>,
    show_space_map: bool,

    delete_confirm: Option<(Vec<Entry>, bool)>,
    show_add_modal: bool,
    show_dots_menu: bool,
    show_settings_modal: bool,
    show_about_modal: bool,
    show_onboarding: bool,
    onboarding_step: usize,
    tour_rects: [Option<egui::Rect>; 5],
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
            selected_items: HashSet::new(),
            selection_anchor: None,
            entries: HashMap::new(),
            children_index: HashMap::new(),
            expanded_dirs: HashSet::new(),
            filter_text: String::new(),
            scan_state: ScanState::Idle,
            scan_rx: None,
            pick_rx: None,
            snapshot_rx: None,
            delete_rx: None,
            delete_in_progress: None,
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
            sort_col: SortColumn::Size,
            sort_desc: true,
            cached_children: Vec::new(),
            cached_types: Vec::new(),
            types_stack: Vec::new(),
            types_accum: BTreeMap::new(),
            types_computing: false,
            cleanup_totals: HashMap::new(),
            cleanup_paths: HashMap::new(),
            active_cleanup: None,
            show_space_map: true,
            delete_confirm: None,
            show_add_modal: false,
            show_dots_menu: false,
            show_settings_modal: false,
            show_about_modal: false,
            show_onboarding: false,
            onboarding_step: 0,
            tour_rects: [None; 5],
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
            app.modal_selected.insert(first_drv.path.clone());
        }
        if let Some(pg) = initial_page {
            app.page = pg;
        }
        match initial_modal.as_deref() {
            Some("add") => app.show_add_modal = true,
            Some("settings") => app.show_settings_modal = true,
            Some("about") => app.show_about_modal = true,
            Some("onboarding") => {
                app.show_onboarding = true;
                app.onboarding_step = 0;
            }
            _ => {}
        }
        app.screenshot_out = screenshot_out;
        app.auto_save_snapshot = auto_save_snapshot;
        if let Some(p) = path {
            if p.exists() {
                app.begin_scan_many(vec![p], ctx);
            }
        } else if initial_modal.is_none()
            && !app.settings.onboarding_done
            && app.screenshot_out.is_none()
        {
            app.show_onboarding = true;
            app.onboarding_step = 0;
        }
        app
    }

    fn begin_scan(&mut self, path: PathBuf, ctx: &egui::Context) {
        self.begin_scan_many(vec![path], ctx);
    }

    fn begin_scan_many(&mut self, paths: Vec<PathBuf>, ctx: &egui::Context) {
        let valid: Vec<PathBuf> = paths.into_iter().filter(|p| p.exists()).collect();
        if valid.is_empty() {
            self.scan_state = ScanState::Error(
                tr(&self.settings.language, "No valid folder or drive selected", "Gak ada folder atau drive yang valid nih")
                    .to_string(),
            );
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
            let vroot = format!("{} ({})", tr(&self.settings.language, "Selected", "Dipilih"), names.join(", "));
            (vroot.clone(), Some(vroot))
        };

        self.root = Some(root_str.clone());
        self.selected = Some(root_str.clone());
        self.focused = Some(root_str.clone());
        self.selected_items.clear();
        self.selection_anchor = None;
        self.entries.clear();
        self.children_index.clear();
        self.expanded_dirs.clear();
        self.expanded_dirs.insert(root_str.clone());
        self.filter_text.clear();
        self.cached_children.clear();
        self.cached_types.clear();
        self.cleanup_totals.clear();
        self.cleanup_paths.clear();
        self.active_cleanup = None;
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

    fn poll_delete(&mut self) {
        let Some(rx) = self.delete_rx.take() else {
            return;
        };
        match rx.try_recv() {
            Ok(outcome) => {
                let count = outcome.deleted.len();
                self.remove_entries_from_model(&outcome.deleted);
                self.selected_items.clear();
                self.selection_anchor = None;
                self.delete_in_progress = None;
                let lang = &self.settings.language;
                self.status_note = Some(if let Some(err) = outcome.last_err {
                    if count > 0 {
                        format!("{} {}; error: {}", tr(lang, "Deleted", "Kehapus"), count, err)
                    } else {
                        format!("{}: {}", tr(lang, "Delete failed", "Gagal hapus"), err)
                    }
                } else if outcome.permanent {
                    format!("{} {} {}", tr(lang, "Permanently deleted", "Kelar hapus permanen"), count, tr(lang, "item(s)", "item"))
                } else {
                    format!("{} {} {}", tr(lang, "Moved to Recycle Bin:", "Masuk Recycle Bin:"), count, tr(lang, "item(s)", "item"))
                });
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.delete_rx = Some(rx);
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.delete_in_progress = None;
            }
        }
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
                        if let Some(cat) = classify_cleanup_file(&e) {
                            *self.cleanup_totals.entry(cat).or_default() += size;
                            self.cleanup_paths.entry(cat).or_default().push(path.clone());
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

    fn sort_entries(entries: &mut [Entry], col: SortColumn, desc: bool) {
        entries.sort_by(|a, b| {
            let ord = match col {
                SortColumn::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                SortColumn::Size => a.size.cmp(&b.size).then_with(|| a.name.cmp(&b.name)),
                SortColumn::Items => a.count.cmp(&b.count).then_with(|| a.size.cmp(&b.size)),
                SortColumn::Modified => a.modified.cmp(&b.modified).then_with(|| a.size.cmp(&b.size)),
            };
            if desc { ord.reverse() } else { ord }
        });
    }

    fn toggle_sort(&mut self, col: SortColumn) {
        if self.sort_col == col {
            self.sort_desc = !self.sort_desc;
        } else {
            self.sort_col = col;
            self.sort_desc = !matches!(col, SortColumn::Name);
        }
        Self::sort_entries(&mut self.cached_children, self.sort_col, self.sort_desc);
    }

    fn build_breadcrumbs(&self) -> Vec<(String, String)> {
        let Some(root) = &self.root else {
            return Vec::new();
        };
        let sel = self.selected.as_deref().unwrap_or(root);
        let label_for_root = |r: &str| -> String {
            if r.ends_with('\\') && r.len() <= 3 {
                r.to_string()
            } else {
                Path::new(r)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| r.to_string())
            }
        };

        let mut crumbs = vec![(label_for_root(root), root.clone())];
        if sel == root {
            return crumbs;
        }

        let sel_low = sel.to_lowercase();
        let root_low = root.to_lowercase();
        if sel_low.starts_with(&root_low) {
            let rest = sel[root.len()..].trim_start_matches('\\');
            let mut acc = root.trim_end_matches('\\').to_string();
            for seg in rest.split('\\').filter(|s| !s.is_empty()) {
                acc.push('\\');
                acc.push_str(seg);
                crumbs.push((seg.to_string(), acc.clone()));
            }
            return crumbs;
        }

        // Virtual multi-root: match selected against one of scan_roots
        if let Some(sr) = self.scan_roots.iter().find(|p| {
            let s = p.to_string_lossy().to_lowercase();
            sel_low.starts_with(&s)
        }) {
            let sr_str = sr.to_string_lossy().to_string();
            crumbs.push((label_for_root(&sr_str), sr_str.clone()));
            let rest = sel[sr_str.len()..].trim_start_matches('\\');
            let mut acc = sr_str.trim_end_matches('\\').to_string();
            for seg in rest.split('\\').filter(|s| !s.is_empty()) {
                acc.push('\\');
                acc.push_str(seg);
                crumbs.push((seg.to_string(), acc.clone()));
            }
        } else {
            crumbs.push((sel.to_string(), sel.to_string()));
        }
        crumbs
    }

    fn collect_delete_targets(&self) -> Vec<Entry> {
        if self.selected_items.len() > 1 {
            self.selected_items
                .iter()
                .filter_map(|p| self.entries.get(p).cloned())
                .filter(|e| Some(&e.path) != self.root.as_ref())
                .collect()
        } else if let Some(focus_path) = &self.focused {
            self.entries
                .get(focus_path)
                .filter(|e| Some(&e.path) != self.root.as_ref())
                .cloned()
                .into_iter()
                .collect()
        } else {
            Vec::new()
        }
    }

    fn rebuild_caches(&mut self, ctx: &egui::Context) {
        if self.dirty {
            let throttled = self.scan_state == ScanState::Scanning
                && self.last_cache_rebuild.elapsed() < std::time::Duration::from_millis(320);
            if !throttled {
                self.dirty = false;
                self.last_cache_rebuild = Instant::now();

                let Some(sel) = &self.selected else {
                    self.cached_children.clear();
                    self.cached_types.clear();
                    self.types_stack.clear();
                    self.types_accum.clear();
                    self.types_computing = false;
                    return;
                };

                // Fast O(direct_children) or Cleanup Category filter update (0ms navigation)
                let filter = self.filter_text.trim().to_lowercase();
                let mut children: Vec<Entry> = if let Some(cat) = self.active_cleanup {
                    self.cleanup_paths
                        .get(&cat)
                        .map(|paths| {
                            paths
                                .iter()
                                .filter_map(|p| self.entries.get(p))
                                .filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter))
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default()
                } else {
                    self.children_index
                        .get(sel)
                        .map(|paths| {
                            paths
                                .iter()
                                .filter_map(|p| self.entries.get(p))
                                .filter(|e| filter.is_empty() || e.name.to_lowercase().contains(&filter))
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default()
                };
                Self::sort_entries(&mut children, self.sort_col, self.sort_desc);
                self.cached_children = children;

                // Start incremental time-sliced File types calculation
                self.types_stack.clear();
                self.types_stack.push(sel.clone());
                self.types_accum.clear();
                self.types_computing = true;
            }
        }

        // Process File types in 4ms time slices so UI never hangs when entering huge folders
        if self.types_computing {
            let budget = Instant::now();
            while let Some(dir_path) = self.types_stack.pop() {
                if let Some(child_paths) = self.children_index.get(&dir_path) {
                    for cp in child_paths {
                        if let Some(e) = self.entries.get(cp) {
                            if e.dir {
                                self.types_stack.push(e.path.clone());
                            } else {
                                *self.types_accum.entry(e.category.clone()).or_default() += e.size;
                            }
                        }
                    }
                }
                if budget.elapsed() >= std::time::Duration::from_millis(4) {
                    break;
                }
            }
            if self.types_stack.is_empty() {
                self.types_computing = false;
                let mut types: Vec<(String, u64)> =
                    std::mem::take(&mut self.types_accum).into_iter().collect();
                types.sort_by(|a, b| b.1.cmp(&a.1));
                types.truncate(8);
                self.cached_types = types;
            } else {
                ctx.request_repaint();
            }
        }
    }

    fn select_folder(&mut self, path: String) {
        if self.entries.get(&path).is_some_and(|e| e.dir) {
            self.active_cleanup = None;
            self.selected = Some(path.clone());
            self.focused = Some(path.clone());
            self.selected_items.clear();
            self.selection_anchor = None;
            self.expanded_dirs.insert(path);
            self.last_cache_rebuild = Instant::now() - std::time::Duration::from_secs(1);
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
                    self.selected_items.clear();
                    self.selection_anchor = None;
                    self.last_cache_rebuild = Instant::now() - std::time::Duration::from_secs(1);
                    self.dirty = true;
                }
            }
        }
    }

    fn save_snapshot(&mut self) {
        let Some(root) = &self.root else { return };
        if !self.scan_state.can_save_snapshot() {
            self.status_note = Some(
                tr(&self.settings.language, "Finish a scan before saving a snapshot.", "Kelarin scan dulu sebelum simpan snapshot.")
                    .to_string(),
            );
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
                self.status_note = Some(
                    tr(&self.settings.language, "Snapshot saved", "Snapshot kesimpan").to_string(),
                );
            }
            Err(err) => {
                self.status_note = Some(err);
            }
        }
    }

    fn execute_delete(&mut self, target: Entry) {
        if self.scan_state.is_busy() {
            self.status_note = Some(
                tr(&self.settings.language, "Pause or finish scan before deleting.", "Jeda atau kelarin scan dulu sebelum hapus.")
                    .to_string(),
            );
            return;
        }
        match trash::delete(&target.path) {
            Ok(()) => {
                self.remove_entry_from_model(&target);
                self.status_note = Some(format!(
                    "{} {}",
                    tr(&self.settings.language, "Moved to Recycle Bin:", "Masuk Recycle Bin:"),
                    target.name
                ));
            }
            Err(err) => {
                self.status_note = Some(format!(
                    "{}: {}",
                    tr(&self.settings.language, "Delete failed", "Gagal hapus"),
                    err
                ));
            }
        }
    }

    fn remove_entry_from_model(&mut self, target: &Entry) {
        self.remove_entries_from_model(std::slice::from_ref(target));
    }

    fn remove_entries_from_model(&mut self, targets: &[Entry]) {
        if targets.is_empty() {
            return;
        }
        let mut removed_paths: HashSet<String> = HashSet::new();
        for target in targets {
            let removed_size = target.size;
            let removed_count = if target.dir {
                // Traverse subtree via children_index in O(subtree) instead of scanning all entries
                let mut stack = vec![target.path.clone()];
                let mut count = 0_u64;
                while let Some(cur) = stack.pop() {
                    if !removed_paths.insert(cur.clone()) {
                        continue;
                    }
                    count += 1;
                    if let Some(children) = self.children_index.remove(&cur) {
                        stack.extend(children);
                    }
                    if let Some(removed_entry) = self.entries.remove(&cur) {
                        if let Some(cat) = classify_cleanup_file(&removed_entry) {
                            if let Some(tot) = self.cleanup_totals.get_mut(&cat) {
                                *tot = tot.saturating_sub(removed_entry.size);
                            }
                        }
                    }
                }
                count
            } else {
                if removed_paths.insert(target.path.clone()) {
                    if let Some(removed_entry) = self.entries.remove(&target.path) {
                        if let Some(cat) = classify_cleanup_file(&removed_entry) {
                            if let Some(tot) = self.cleanup_totals.get_mut(&cat) {
                                *tot = tot.saturating_sub(removed_entry.size);
                            }
                        }
                    }
                }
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
        }

        // Single-pass retain across cleanup_paths instead of O(N*M)
        if !removed_paths.is_empty() {
            for list in self.cleanup_paths.values_mut() {
                list.retain(|p| !removed_paths.contains(p));
            }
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
        let lang = &self.settings.language;
        match &self.scan_state {
            ScanState::Idle => tr(lang, "Ready", "Siap").to_string(),
            ScanState::Scanning => format!(
                "{} · {} item",
                tr(lang, "Scanning", "Lagi scan"),
                format_count(self.entries.len() as u64)
            ),
            ScanState::Paused => format!(
                "{} · {} item",
                tr(lang, "Paused", "Dijeda"),
                format_count(self.entries.len() as u64)
            ),
            ScanState::Complete => format!(
                "{} · {} item",
                tr(lang, "Scan complete", "Scan kelar"),
                format_count(self.entries.len() as u64)
            ),
            ScanState::CompleteWithSkipped => format!(
                "{} · {} {} ({})",
                tr(lang, "Scan complete", "Scan kelar"),
                format_count(self.skipped_count),
                tr(lang, "skipped", "dilewatin"),
                tr(lang, "partial", "parsial")
            ),
            ScanState::Cancelled => tr(lang, "Stopped · partial results", "Berhenti · hasil parsial").to_string(),
            ScanState::Error(e) => format!("Error · {}", e),
        }
    }
}

impl eframe::App for StoriumApp {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        Color32::TRANSPARENT.to_normalized_gamma_f32()
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.cancel.store(true, Ordering::Relaxed);
        // Exit immediately without spending seconds dropping millions of HashMap entries on main thread
        std::process::exit(0);
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_picker(ctx);
        self.poll_snapshot();
        self.poll_delete();
        self.poll_scanner();
        self.rebuild_caches(ctx);

        if self.scan_state == ScanState::Scanning {
            ctx.request_repaint_after(std::time::Duration::from_millis(120));
        }

        // Global Delete / Shift+Delete shortcuts on Overview
        let modal_open = self.show_add_modal
            || self.show_settings_modal
            || self.show_about_modal
            || self.delete_confirm.is_some()
            || self.delete_in_progress.is_some();
        if !modal_open && self.page == Page::Overview && !ctx.wants_keyboard_input() {
            let (del_pressed, shift_held) =
                ctx.input(|i| (i.key_pressed(egui::Key::Delete), i.modifiers.shift));
            if del_pressed && !self.scan_state.is_busy() {
                let targets = self.collect_delete_targets();
                if !targets.is_empty() {
                    if shift_held {
                        self.delete_confirm = Some((targets, true));
                    } else if self.settings.confirm_recycle_bin {
                        self.delete_confirm = Some((targets, false));
                    } else {
                        self.execute_delete_many(targets);
                    }
                }
            }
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
        let outer_radius = CornerRadius::ZERO;
        let inner_rect = ctx.screen_rect();

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::ZERO))
            .show(ctx, |ui| {
                ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner_rect), |ui| {
                    ui.set_clip_rect(inner_rect);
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
                                        self.cancel.store(true, Ordering::Relaxed);
                                        if self.screenshot_out.is_some() {
                                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                        } else {
                                            std::process::exit(0);
                                        }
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
                                                        let lang = self.settings.language.clone();
                                                        ui.spacing_mut().item_spacing.y = 2.0;
                                                        let can_save = self.scan_state.can_save_snapshot();
                                                        if menu_btn(ui, &th, tr(&lang, "Save snapshot", "Simpan snapshot"), can_save, false).clicked() {
                                                            self.save_snapshot();
                                                            self.show_dots_menu = false;
                                                        }
                                                        let dm_label = if self.settings.dark_mode {
                                                            tr(&lang, "Light mode", "Mode Terang")
                                                        } else {
                                                            tr(&lang, "Dark mode", "Mode Gelap")
                                                        };
                                                        if menu_btn(ui, &th, dm_label, true, false).clicked() {
                                                            self.settings.dark_mode = !self.settings.dark_mode;
                                                            save_settings(&self.settings);
                                                            self.show_dots_menu = false;
                                                        }
                                                        menu_divider(ui, &th);
                                                        if menu_btn(ui, &th, tr(&lang, "Settings...", "Pengaturan..."), true, false).clicked() {
                                                            self.show_settings_modal = true;
                                                            self.show_dots_menu = false;
                                                        }
                                                        if menu_btn(ui, &th, tr(&lang, "About Storium", "Tentang Storium"), true, false).clicked() {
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
                                        let menu_rect = menu_resp.response.rect;
                                        let pointer_in_menu = ctx.input(|i| {
                                            i.pointer
                                                .interact_pos()
                                                .is_some_and(|p| menu_rect.contains(p) || dots_rect.contains(p))
                                        });
                                        if ctx.input(|i| i.pointer.any_pressed()) && !pointer_in_menu {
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
                                    let lang = &self.settings.language;
                                    let log_label = tr(lang, "Log", "Catatan");
                                    let ov_label = tr(lang, "Overview", "Ringkasan");
                                    let log_g = ui.painter().layout_no_wrap(log_label.into(), egui::FontId::proportional(12.5), log_col);
                                    let ov_g = ui.painter().layout_no_wrap(ov_label.into(), egui::FontId::proportional(12.5), ov_col);
                                    ui.painter().galley(log_rect.center() - log_g.size() * 0.5, log_g, log_col);
                                    ui.painter().galley(ov_rect.center() - ov_g.size() * 0.5, ov_g, ov_col);
                                    if log_resp.clicked() {
                                        self.page = Page::Log;
                                    }
                                    if ov_resp.clicked() {
                                        self.page = Page::Overview;
                                    }
                                }).response.rect;
                                self.tour_rects[4] = Some(right_rect.expand2(Vec2::new(6.0, 4.0)));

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
                                let lang = &self.settings.language;
                                let left_text = if let Some(note) = &self.status_note {
                                    note.clone()
                                } else if self.scan_state == ScanState::Scanning {
                                    tr(lang, "Scan running in background", "Scan jalan di belakang layar").to_string()
                                } else {
                                    self.status_label()
                                };
                                ui.label(RichText::new(left_text).size(11.5).color(th.text_muted));

                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    let skip_text = if self.skipped_count > 0 {
                                        let reason = self
                                            .main_skip_reason
                                            .as_deref()
                                            .unwrap_or(tr(lang, "Access/symlink", "Akses/symlink"));
                                        format!(
                                            "{} {} ({})",
                                            format_count(self.skipped_count),
                                            tr(lang, "items skipped", "item dilewatin"),
                                            reason
                                        )
                                    } else if self.root.is_some() {
                                        tr(lang, "0 items skipped", "0 item dilewatin").to_string()
                                    } else {
                                        tr(lang, "No location selected", "Belum ada lokasi dipilih").to_string()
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
                let lang = self.settings.language.clone();
                ui.label(
                    RichText::new(tr(&lang, "Select locations to scan", "Pilih lokasi buat di-scan"))
                        .size(16.0)
                        .strong()
                        .color(th.text_main),
                );
                ui.label(
                    RichText::new(tr(&lang, "Choose one or more local disks, or add custom folders.", "Pilih satu atau lebih disk lokal, atau tambahin folder sendiri."))
                        .size(12.0)
                        .color(th.text_muted),
                );
                ui.add_space(10.0);

                let drives = self.available_drives.clone();
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    for drv in &drives {
                        let mut checked = self.modal_selected.contains(&drv.path);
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
                                        RichText::new(format!(
                                            "{} ({}) · {} {}",
                                            tr(&lang, "Local Disk", "Disk Lokal"),
                                            drv.path.trim_end_matches('\\'),
                                            tr(&lang, "free", "sisa"),
                                            format_bytes(drv.free_bytes)
                                        ))
                                        .size(13.0)
                                        .color(th.text_main),
                                    )
                                    .changed()
                                {
                                    if checked {
                                        self.modal_selected.insert(drv.path.clone());
                                    } else {
                                        self.modal_selected.remove(&drv.path);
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
                if icon_button(
                    ui,
                    IconKind::Plus,
                    tr(&lang, "Browse custom folder...", "Cari folder lain..."),
                    th.subtle,
                    th.text_main,
                )
                .clicked()
                {
                    self.open_folder_picker(ctx);
                }

                ui.add_space(12.0);
                let count = self.modal_selected.len();
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let scan_btn = egui::Button::new(
                            RichText::new(format!("{} ({})", tr(&lang, "Scan", "Mulai Scan"), count))
                                .color(Color32::WHITE),
                        )
                        .fill(if count > 0 { th.teal } else { th.text_muted })
                        .min_size(Vec2::new(92.0, 32.0))
                        .corner_radius(CornerRadius::same(8));
                        if ui.add_enabled(count > 0, scan_btn).clicked() {
                            let mut chosen: Vec<PathBuf> = self
                                .available_drives
                                .iter()
                                .filter(|d| self.modal_selected.contains(&d.path))
                                .map(|d| PathBuf::from(&d.path))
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
                            RichText::new(tr(&lang, "Cancel", "Batal")).color(th.text_main),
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
                let lang = self.settings.language.clone();
                ui.label(
                    RichText::new(tr(&lang, "Settings", "Pengaturan"))
                        .size(16.5)
                        .strong()
                        .color(th.text_main),
                );
                ui.add_space(8.0);

                egui::Frame::new()
                    .fill(th.subtle)
                    .corner_radius(CornerRadius::same(9))
                    .inner_margin(Margin::same(3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            for (tab, label) in [
                                (SettingsTab::General, tr(&lang, "General", "Umum")),
                                (SettingsTab::TreeList, tr(&lang, "Tree & List", "Pohon & Daftar")),
                                (SettingsTab::Treemap, tr(&lang, "Treemap", "Peta Kotak")),
                                (SettingsTab::Filtering, tr(&lang, "Filtering", "Filter")),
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
                                tr(&self.settings.language, "Dark mode", "Mode gelap"),
                            )
                            .changed()
                        {
                            save_settings(&self.settings);
                        }
                        ui.checkbox(
                            &mut self.settings.confirm_recycle_bin,
                            tr(
                                &self.settings.language,
                                "Confirm before moving items to Recycle Bin",
                                "Tanya dulu sebelum buang ke Recycle Bin",
                            ),
                        );
                        ui.checkbox(
                            &mut self.settings.binary_units,
                            tr(
                                &self.settings.language,
                                "Use binary size units (1024-based KB/MB/GB)",
                                "Pake satuan biner (1024 KB/MB/GB)",
                            ),
                        );
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(tr(&self.settings.language, "Language:", "Bahasa:"))
                                    .size(13.0)
                                    .color(th.text_main),
                            );
                            let cur_label = if self.settings.language == "id_gaul" {
                                "Indonesia (Gaul)"
                            } else {
                                "English"
                            };
                            let (l_rect, l_resp) = ui.allocate_exact_size(
                                Vec2::new(165.0, 30.0),
                                egui::Sense::click(),
                            );
                            let l_bg = if l_resp.hovered() { th.mint } else { th.subtle };
                            ui.painter().rect_filled(l_rect, CornerRadius::same(7), l_bg);
                            let g = ui.painter().layout_no_wrap(
                                cur_label.to_string(),
                                egui::FontId::proportional(12.5),
                                th.text_main,
                            );
                            ui.painter().galley(
                                egui::Pos2::new(l_rect.left() + 10.0, l_rect.center().y - g.size().y * 0.5),
                                g,
                                th.text_main,
                            );
                            crate::icons::draw_icon(
                                ui.painter(),
                                egui::Rect::from_center_size(
                                    egui::Pos2::new(l_rect.right() - 14.0, l_rect.center().y),
                                    Vec2::splat(10.0),
                                ),
                                IconKind::ChevronDown,
                                th.text_muted,
                            );
                            let lang_pop = ui.make_persistent_id("settings_lang_popup");
                            if l_resp.clicked() {
                                ui.memory_mut(|m| m.toggle_popup(lang_pop));
                            }
                            egui::popup_below_widget(
                                ui,
                                lang_pop,
                                &l_resp,
                                egui::PopupCloseBehavior::CloseOnClick,
                                |ui| {
                                    ui.set_width(155.0);
                                    ui.spacing_mut().item_spacing.y = 2.0;
                                    if menu_btn(ui, &th, "English", true, false).clicked() {
                                        self.settings.language = "en".to_string();
                                        save_settings(&self.settings);
                                    }
                                    if menu_btn(ui, &th, "Indonesia (Gaul)", true, false).clicked() {
                                        self.settings.language = "id_gaul".to_string();
                                        save_settings(&self.settings);
                                    }
                                },
                            );
                        });
                        ui.add_space(10.0);
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr(&lang, "Replay onboarding tutorial", "Putar ulang tutorial"))
                                        .size(12.5)
                                        .color(th.teal_dark),
                                )
                                .fill(th.mint)
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .clicked()
                        {
                            self.show_settings_modal = false;
                            self.page = Page::Overview;
                            self.onboarding_step = 0;
                            self.show_onboarding = true;
                        }
                    }
                    SettingsTab::TreeList => {
                        ui.checkbox(
                            &mut self.settings.show_count_col,
                            tr(&lang, "Show Items count column in Largest items", "Tampilin kolom Jumlah Item di Item Paling Gede"),
                        );
                        ui.checkbox(
                            &mut self.settings.show_modified_col,
                            tr(&lang, "Show Modified date column in Largest items", "Tampilin kolom Tanggal Ubah di Item Paling Gede"),
                        );
                        ui.checkbox(
                            &mut self.settings.show_size_bars,
                            tr(&lang, "Show relative size bar graphs in Largest items", "Tampilin bar ukuran relatif di Item Paling Gede"),
                        );
                    }
                    SettingsTab::Treemap => {
                        ui.checkbox(
                            &mut self.settings.treemap_labels,
                            tr(&lang, "Show labels inside large treemap tiles", "Tampilin label di dalam kotak treemap gede"),
                        );
                        ui.horizontal(|ui| {
                            ui.label(tr(&lang, "Tile spacing (px):", "Jarak antar kotak (px):"));
                            ui.add(egui::Slider::new(&mut self.settings.treemap_gap, 2.0..=10.0));
                        });
                        ui.horizontal(|ui| {
                            ui.label(tr(&lang, "Max tiles displayed:", "Maksimal kotak ditampilin:"));
                            ui.add(egui::Slider::new(&mut self.settings.treemap_max_tiles, 12..=64));
                        });
                    }
                    SettingsTab::Filtering => {
                        ui.checkbox(
                            &mut self.settings.skip_symlinks,
                            tr(&lang, "Skip symlinks and junctions (prevents scan loops)", "Lewatin symlink & junction (biar gak muter-muter)"),
                        );
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(tr(&lang, "Exclude filename patterns (comma-separated):", "Kecualikan pola nama file (pisahin pake koma):"))
                                .size(12.5)
                                .color(th.text_main),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut self.settings.exclude_patterns)
                                .hint_text(tr(&lang, "e.g. *.tmp, ~$*", "contoh: *.tmp, ~$*"))
                                .desired_width(ui.available_width()),
                        );
                    }
                }

                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(tr(&lang, "Save", "Simpan")).color(Color32::WHITE))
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
                                egui::Button::new(RichText::new(tr(&lang, "Cancel", "Batal")).color(th.text_main))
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
                let lang = &self.settings.language;
                ui.horizontal(|ui| {
                    icon(ui, 20.0, IconKind::StoriumLogo, th.teal);
                    ui.label(RichText::new("Storium").size(17.0).strong().color(th.text_main));
                    ui.label(RichText::new("v0.3.0").size(12.0).color(th.text_muted));
                });
                ui.add_space(6.0);
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Native Rust desktop disk usage analyzer for Windows.",
                        "Aplikasi analisis pemakaian disk desktop native Rust buat Windows.",
                    ))
                        .size(13.0)
                        .color(th.text_main),
                );
                ui.add_space(4.0);
                ui.label(
                    RichText::new(tr(
                        lang,
                        "Non-blocking background scanner, interactive squarified treemap, Recycle Bin cleanup without full rescan, and snapshot Log comparison.",
                        "Scanner di background anti-lemot, peta ruang treemap interaktif, bersih-bersih ke Recycle Bin tanpa rescan ulang, dan perbandingan Catatan snapshot.",
                    ))
                        .size(12.0)
                        .color(th.text_muted),
                );
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(tr(lang, "Close", "Tutup")).color(Color32::WHITE))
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

        // Confirmation modal for Recycle Bin or Permanent Delete (single or multi-select)
        if let Some((targets, permanent)) = self.delete_confirm.clone() {
            modal_overlay(ctx, &th, "delete_confirm_modal", 370.0, |ui| {
                let lang = self.settings.language.clone();
                let total_sz: u64 = targets.iter().map(|t| t.size).sum();
                let title = if targets.len() == 1 {
                    let t = &targets[0];
                    if permanent {
                        format!("{} \"{}\"?", tr(&lang, "Permanently delete", "Hapus permanen"), t.name)
                    } else {
                        format!(
                            "{} \"{}\" {}?",
                            tr(&lang, "Move", "Buang"),
                            t.name,
                            tr(&lang, "to the Recycle Bin", "ke Recycle Bin")
                        )
                    }
                } else if permanent {
                    format!("{} {} item?", tr(&lang, "Permanently delete", "Hapus permanen"), targets.len())
                } else {
                    format!(
                        "{} {} {}?",
                        tr(&lang, "Move", "Buang"),
                        targets.len(),
                        tr(&lang, "items to the Recycle Bin", "item ke Recycle Bin")
                    )
                };
                ui.label(
                    RichText::new(title)
                        .size(14.5)
                        .strong()
                        .color(if permanent { th.text_warm } else { th.text_main }),
                );
                ui.add_space(4.0);
                let desc = if targets.len() == 1 {
                    if permanent {
                        format!(
                            "{} · {} ({})",
                            format_bytes(total_sz),
                            targets[0].path,
                            tr(&lang, "Cannot be undone", "Gak bisa dibalikin!")
                        )
                    } else {
                        format!("{} · {}", format_bytes(total_sz), targets[0].path)
                    }
                } else if permanent {
                    format!(
                        "{}: {} ({})",
                        tr(&lang, "Total size", "Total ukuran"),
                        format_bytes(total_sz),
                        tr(&lang, "Cannot be undone", "Gak bisa dibalikin!")
                    )
                } else {
                    format!("{}: {}", tr(&lang, "Total size", "Total ukuran"), format_bytes(total_sz))
                };
                ui.label(
                    RichText::new(desc)
                        .size(12.0)
                        .color(th.text_muted),
                );
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let btn_text = if permanent {
                            tr(&lang, "Delete permanently", "Hapus permanen")
                        } else {
                            tr(&lang, "Move to Recycle Bin", "Buang ke Recycle Bin")
                        };
                        let confirm = egui::Button::new(
                            RichText::new(btn_text).color(Color32::WHITE),
                        )
                        .fill(th.text_warm)
                        .min_size(Vec2::new(140.0, 32.0))
                        .corner_radius(CornerRadius::same(8));
                        if ui.add(confirm).clicked() {
                            self.delete_confirm = None;
                            if permanent {
                                self.execute_permanent_delete_many(targets);
                            } else {
                                self.execute_delete_many(targets);
                            }
                            ctx.request_repaint();
                        }
                        let cancel = egui::Button::new(tr(&lang, "Cancel", "Batal"))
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

        // Delete in-progress fluid spinner overlay (rendered AFTER confirm modal so it shows on the click frame!)
        if let Some(msg) = self.delete_in_progress.clone() {
            ctx.request_repaint();
            modal_overlay(ctx, &th, "delete_loading_modal", 300.0, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(6.0);
                    draw_fluid_spinner(ui, &th, 20.0);
                    ui.add_space(12.0);
                    ui.label(RichText::new(msg).size(13.5).strong().color(th.text_main));
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new(tr(
                            &self.settings.language,
                            "Updating disk usage...",
                            "Bentar ya, lagi bersih-bersih...",
                        ))
                        .size(11.5)
                        .color(th.text_muted),
                    );
                    ui.add_space(6.0);
                });
            });
        }

        if self.show_onboarding {
            self.render_onboarding_overlay(ctx, &th);
        }
    }
}

impl StoriumApp {
    fn render_onboarding_overlay(&mut self, ctx: &egui::Context, th: &Theme) {
        let lang = self.settings.language.clone();
        if self.onboarding_step == 0 {
            modal_overlay(ctx, th, "onboarding_welcome_modal", 430.0, |ui| {
                ui.horizontal(|ui| {
                    icon(ui, 22.0, IconKind::StoriumLogo, th.teal);
                    ui.label(
                        RichText::new(tr(&lang, "Welcome to Storium!", "Halo, selamat datang di Storium!"))
                            .size(17.5)
                            .strong()
                            .color(th.text_main),
                    );
                });
                ui.add_space(10.0);
                ui.label(
                    RichText::new(tr(&lang, "Choose your language:", "Pilih bahasa dulu yuk:"))
                        .size(12.5)
                        .color(th.text_muted),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let is_id = self.settings.language == "id_gaul";
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("Indonesia (Gaul)")
                                    .size(13.0)
                                    .color(if is_id { Color32::WHITE } else { th.text_main }),
                            )
                            .fill(if is_id { th.teal } else { th.subtle })
                            .min_size(Vec2::new(140.0, 32.0))
                            .corner_radius(CornerRadius::same(8)),
                        )
                        .clicked()
                    {
                        self.settings.language = "id_gaul".to_string();
                        save_settings(&self.settings);
                    }
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new("English")
                                    .size(13.0)
                                    .color(if !is_id { Color32::WHITE } else { th.text_main }),
                            )
                            .fill(if !is_id { th.teal } else { th.subtle })
                            .min_size(Vec2::new(110.0, 32.0))
                            .corner_radius(CornerRadius::same(8)),
                        )
                        .clicked()
                    {
                        self.settings.language = "en".to_string();
                        save_settings(&self.settings);
                    }
                });

                ui.add_space(12.0);
                ui.label(
                    RichText::new(tr(
                        &self.settings.language,
                        "Storium helps you find what's eating your disk space, check delete safety ratings, and clean up fast without full rescans.",
                        "Storium bantu kamu nemuin folder/file yang bikin penuh, ngecek skor keamanan sebelum hapus, sampai bersih-bersih cepat tanpa rescan ulang.",
                    ))
                    .size(13.0)
                    .color(th.text_main),
                );
                ui.add_space(16.0);

                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(tr(&self.settings.language, "Skip tutorial", "Lewati tutorial"))
                                    .color(th.text_muted),
                            )
                            .fill(th.subtle)
                            .min_size(Vec2::new(112.0, 34.0))
                            .corner_radius(CornerRadius::same(8)),
                        )
                        .clicked()
                    {
                        self.settings.onboarding_done = true;
                        save_settings(&self.settings);
                        self.show_onboarding = false;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new(tr(&self.settings.language, "Continue ->", "Lanjutkan ->"))
                                        .color(Color32::WHITE),
                                )
                                .fill(th.teal)
                                .min_size(Vec2::new(118.0, 34.0))
                                .corner_radius(CornerRadius::same(8)),
                            )
                            .clicked()
                        {
                            self.page = Page::Overview;
                            self.onboarding_step = 1;
                        }
                    });
                });
            });
            return;
        }

        // Spotlight tour steps 1..=5
        let step = self.onboarding_step.clamp(1, 5);
        let screen = ctx.screen_rect();
        let target = self.tour_rects[step - 1]
            .unwrap_or_else(|| egui::Rect::from_center_size(screen.center(), Vec2::new(320.0, 120.0)))
            .intersect(screen);
        let spot = target.expand(4.0).intersect(screen);
        let dim = Color32::from_rgba_unmultiplied(8, 14, 20, 145);

        // Dim 4 strips around the spotlight so the highlighted UI stays crisp
        egui::Area::new(egui::Id::new("onboarding_spotlight_dim"))
            .fixed_pos(screen.min)
            .order(egui::Order::Middle)
            .show(ctx, |ui| {
                ui.set_min_size(screen.size());
                let p = ui.painter();
                if spot.top() > screen.top() {
                    p.rect_filled(
                        egui::Rect::from_min_max(screen.min, egui::Pos2::new(screen.right(), spot.top())),
                        CornerRadius::ZERO,
                        dim,
                    );
                }
                if spot.bottom() < screen.bottom() {
                    p.rect_filled(
                        egui::Rect::from_min_max(egui::Pos2::new(screen.left(), spot.bottom()), screen.max),
                        CornerRadius::ZERO,
                        dim,
                    );
                }
                if spot.left() > screen.left() {
                    p.rect_filled(
                        egui::Rect::from_min_max(
                            egui::Pos2::new(screen.left(), spot.top()),
                            egui::Pos2::new(spot.left(), spot.bottom()),
                        ),
                        CornerRadius::ZERO,
                        dim,
                    );
                }
                if spot.right() < screen.right() {
                    p.rect_filled(
                        egui::Rect::from_min_max(
                            egui::Pos2::new(spot.right(), spot.top()),
                            egui::Pos2::new(screen.right(), spot.bottom()),
                        ),
                        CornerRadius::ZERO,
                        dim,
                    );
                }
                p.rect_stroke(
                    spot,
                    CornerRadius::same(12),
                    Stroke::new(2.5_f32, th.teal),
                    egui::StrokeKind::Outside,
                );
            });

        let (title, body) = match step {
            1 => (
                tr(&lang, "1. Pick Drive & Add Folders", "1. Pilih Drive & Tambah Folder"),
                tr(
                    &lang,
                    "Pick any local drive from the dropdown, click Add folder to scan multiple disks/folders at once, or click folder segments in the path bar to jump back fast.",
                    "Pilih drive dari dropdown, klik Tambah folder buat scan beberapa disk/folder sekaligus, atau klik segmen path di bar atas buat loncat folder cepat.",
                ),
            ),
            2 => (
                tr(&lang, "2. Drives & Smart Cleanup", "2. Daftar Drive & Bersih-bersih Cepat"),
                tr(
                    &lang,
                    "Monitor free space and drive health at a glance, then use Smart cleanup categories (Temp & Cache, Dev/Build, Archives) to filter junk instantly.",
                    "Pantau sisa ruang & kesehatan tiap drive, lalu pake kategori Bersih-bersih Cepat (Sampah & Cache, Sisa Build, Arsip) buat nyaring file sampah.",
                ),
            ),
            3 => (
                tr(&lang, "3. Largest Items & Space Map", "3. Item Paling Gede & Peta Ruang"),
                tr(
                    &lang,
                    "Click column headers (Name, Size, Items, Modified) to sort, Shift/Ctrl-click to multi-select, right-click for actions, and hover tiles in the Space map.",
                    "Klik header kolom (Nama, Ukuran, Item, Diubah) buat ngurutin, tahan Shift/Ctrl buat pilih banyak, klik kanan buat menu cepat, dan arahin kursor ke Peta Ruang.",
                ),
            ),
            4 => (
                tr(&lang, "4. File Types & Safety Rating", "4. Tipe File & Skor Keamanan"),
                tr(
                    &lang,
                    "See dominant file extensions plus safety pills (SAFE, CAUTION, SYSTEM) before sending items to Recycle Bin or pressing Shift+Del to delete permanently.",
                    "Liat ekstensi file paling gede plus pill keamanan (AMAN, HATI-HATI, SISTEM) sebelum buang ke Recycle Bin atau tekan Shift+Del buat hapus permanen.",
                ),
            ),
            _ => (
                tr(&lang, "5. Snapshot Log & Settings", "5. Catatan Snapshot & Pengaturan"),
                tr(
                    &lang,
                    "Switch to Log to compare folder growth against a saved snapshot, or open ... to toggle Dark mode, Language, and Settings. Ready for your first scan?",
                    "Buka tab Catatan buat bandingin folder yang membengkak sama snapshot, atau klik ... buat atur Mode Gelap, Bahasa, dan Pengaturan. Siap scan pertama?",
                ),
            ),
        };

        let card_w = 350.0_f32;
        let card_h_est = 175.0_f32;
        let desired_pos = match step {
            1 => egui::Pos2::new(spot.center().x - card_w * 0.5, spot.bottom() + 12.0),
            2 => egui::Pos2::new(spot.right() + 14.0, spot.top() + 24.0),
            3 => egui::Pos2::new(spot.center().x - card_w * 0.5, spot.top() + 24.0),
            4 => egui::Pos2::new(spot.left() - card_w - 14.0, spot.top() + 24.0),
            _ => egui::Pos2::new(spot.right() - card_w, spot.bottom() + 12.0),
        };
        let clamped_pos = egui::Pos2::new(
            desired_pos.x.clamp(screen.left() + 16.0, (screen.right() - card_w - 16.0).max(16.0)),
            desired_pos.y.clamp(screen.top() + 16.0, (screen.bottom() - card_h_est - 16.0).max(16.0)),
        );

        egui::Area::new(egui::Id::new("onboarding_coachmark_card"))
            .fixed_pos(clamped_pos)
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let shadow_slot = ui.painter().add(egui::Shape::Noop);
                let frame_resp = egui::Frame::new()
                    .fill(th.white)
                    .corner_radius(CornerRadius::same(14))
                    .inner_margin(Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(card_w - 36.0);
                        ui.horizontal(|ui| {
                            egui::Frame::new()
                                .fill(th.mint)
                                .corner_radius(CornerRadius::same(6))
                                .inner_margin(Margin::symmetric(8, 2))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(format!("{} / 5", step))
                                            .size(11.0)
                                            .strong()
                                            .color(th.teal_dark),
                                    );
                                });
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(tr(&lang, "Skip", "Lewati"))
                                                .size(11.5)
                                                .color(th.text_muted),
                                        )
                                        .fill(Color32::TRANSPARENT),
                                    )
                                    .clicked()
                                {
                                    self.settings.onboarding_done = true;
                                    save_settings(&self.settings);
                                    self.show_onboarding = false;
                                }
                            });
                        });

                        ui.add_space(6.0);
                        ui.label(RichText::new(title).size(15.0).strong().color(th.text_main));
                        ui.add_space(6.0);
                        ui.label(RichText::new(body).size(12.5).color(th.text_muted));
                        ui.add_space(14.0);

                        ui.horizontal(|ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(tr(&lang, "<- Back", "<- Kembali"))
                                            .size(12.0)
                                            .color(th.text_main),
                                    )
                                    .fill(th.subtle)
                                    .min_size(Vec2::new(82.0, 30.0))
                                    .corner_radius(CornerRadius::same(8)),
                                )
                                .clicked()
                            {
                                self.onboarding_step = step - 1;
                            }

                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if step < 5 {
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(tr(&lang, "Next ->", "Lanjut ->"))
                                                    .size(12.5)
                                                    .color(Color32::WHITE),
                                            )
                                            .fill(th.teal)
                                            .min_size(Vec2::new(92.0, 30.0))
                                            .corner_radius(CornerRadius::same(8)),
                                        )
                                        .clicked()
                                    {
                                        self.onboarding_step = step + 1;
                                    }
                                } else if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(tr(
                                                &lang,
                                                "Start First Scan!",
                                                "Ayo Mulai Scan Pertama!",
                                            ))
                                            .size(12.5)
                                            .color(Color32::WHITE),
                                        )
                                        .fill(th.teal)
                                        .min_size(Vec2::new(160.0, 32.0))
                                        .corner_radius(CornerRadius::same(8)),
                                    )
                                    .clicked()
                                {
                                    self.settings.onboarding_done = true;
                                    save_settings(&self.settings);
                                    self.show_onboarding = false;
                                    self.show_add_modal = true;
                                }
                            });
                        });
                    });
                let rect = frame_resp.response.rect;
                ui.painter().set(
                    shadow_slot,
                    egui::Shape::from(
                        egui::epaint::Shadow {
                            offset: [0, 8],
                            blur: 24,
                            spread: 2,
                            color: Color32::from_rgba_unmultiplied(10, 18, 26, if th.is_dark { 150 } else { 55 }),
                        }
                        .as_shape(rect, CornerRadius::same(14)),
                    ),
                );
            });
    }

    fn render_overview(&mut self, parent_ui: &mut egui::Ui, ctx: &egui::Context, th: &Theme) {
        // Scan Bar
        egui::TopBottomPanel::top("scanbar")
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(Color32::TRANSPARENT).inner_margin(Margin::symmetric(22, 12)))
            .show_inside(parent_ui, |ui| {
                let bar_bg_rect = ui.max_rect().expand2(Vec2::new(22.0, 12.0));
                self.tour_rects[0] = Some(ui.max_rect().expand2(Vec2::new(8.0, 4.0)));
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
                                let label = format!(
                                    "Drive {} ({} {})",
                                    drv.path.trim_end_matches('\\'),
                                    tr(&self.settings.language, "free", "sisa"),
                                    format_bytes(drv.free_bytes)
                                );
                                if ui
                                    .add(
                                        egui::Button::new(RichText::new(label).size(13.0).color(th.text_main))
                                            .fill(Color32::TRANSPARENT)
                                            .min_size(Vec2::new(ui.available_width(), 30.0))
                                            .corner_radius(CornerRadius::same(6)),
                                    )
                                    .clicked()
                                {
                                    picked_drive = Some(PathBuf::from(&drv.path));
                                }
                            }
                            if !drives.is_empty() {
                                ui.separator();
                            }
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(tr(&self.settings.language, "Browse folder...", "Cari folder..."))
                                            .size(13.0)
                                            .color(th.teal_dark),
                                    )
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

                    // Path pill with clickable folder breadcrumbs (34px height, 8px radius)
                    let pill_w = (ui.available_width() - 280.0).max(160.0);
                    let (pill_rect, _) =
                        ui.allocate_exact_size(Vec2::new(pill_w, 34.0), egui::Sense::hover());
                    ui.painter().rect_filled(pill_rect, CornerRadius::same(8), th.subtle);
                    let crumbs = self.build_breadcrumbs();
                    let mut clicked_crumb: Option<String> = None;
                    if crumbs.is_empty() {
                        let path_text = tr(
                            &self.settings.language,
                            "No folder selected — click Add folder to start scanning",
                            "Belum ada folder — klik Tambah folder buat mulai scan",
                        )
                        .to_string();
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
                    } else {
                        let shown_size = self
                            .selected
                            .as_ref()
                            .and_then(|s| self.entries.get(s))
                            .map(|e| e.size)
                            .unwrap_or_else(|| self.total_scanned_size());
                        let mut inner_ui = ui.new_child(
                            egui::UiBuilder::new()
                                .max_rect(pill_rect.shrink2(Vec2::new(10.0, 2.0)))
                                .layout(egui::Layout::left_to_right(egui::Align::Center)),
                        );
                        inner_ui.set_clip_rect(pill_rect.shrink(4.0));
                        inner_ui.spacing_mut().item_spacing.x = 3.0;
                        let total_crumbs = crumbs.len();
                        for (idx, (label, full_path)) in crumbs.into_iter().enumerate() {
                            if idx > 0 {
                                inner_ui.label(
                                    RichText::new("›").size(13.0).color(th.text_muted),
                                );
                            }
                            let is_last = idx + 1 == total_crumbs;
                            let text = if is_last {
                                RichText::new(label).size(12.5).strong().color(th.text_main)
                            } else {
                                RichText::new(label).size(12.5).color(th.text_muted)
                            };
                            let btn = egui::Button::new(text)
                                .fill(Color32::TRANSPARENT)
                                .corner_radius(CornerRadius::same(5))
                                .min_size(Vec2::new(0.0, 22.0));
                            let resp = inner_ui.add(btn);
                            if !is_last && resp.hovered() {
                                let underline_y = resp.rect.bottom() - 2.0;
                                inner_ui.painter().line_segment(
                                    [
                                        egui::Pos2::new(resp.rect.left() + 4.0, underline_y),
                                        egui::Pos2::new(resp.rect.right() - 4.0, underline_y),
                                    ],
                                    Stroke::new(1.0_f32, th.teal_dark),
                                );
                            }
                            if resp
                                .on_hover_cursor(if is_last {
                                    egui::CursorIcon::Default
                                } else {
                                    egui::CursorIcon::PointingHand
                                })
                                .clicked()
                                && !is_last
                            {
                                clicked_crumb = Some(full_path);
                            }
                        }
                        inner_ui.label(
                            RichText::new(format!("·  {}", format_bytes(shown_size)))
                                .size(12.0)
                                .color(th.text_muted),
                        );
                    }
                    if let Some(target) = clicked_crumb {
                        self.select_folder(target);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.scan_state.is_busy() {
                            if ui
                                .add(
                                    egui::Button::new(RichText::new(tr(&self.settings.language, "Cancel", "Batal")).color(th.text_main))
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
                                if is_paused {
                                    tr(&self.settings.language, "Resume", "Lanjut")
                                } else {
                                    tr(&self.settings.language, "Pause", "Jeda")
                                },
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
                                tr(&self.settings.language, "Rescan", "Scan ulang"),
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
                            tr(&self.settings.language, "Add folder", "Tambah folder"),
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

        // Left Column: Drives & Smart Cleanup Categories (repurposed from redundant tree)
        egui::SidePanel::left("folders_pane")
            .exact_width(245.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(16)))
            .show_inside(parent_ui, |ui| {
                self.tour_rects[1] = Some(ui.max_rect().expand(4.0));
                ui.label(
                    RichText::new(tr(&self.settings.language, "Overview", "Ringkasan"))
                        .size(11.5)
                        .color(th.text_muted),
                );
                ui.add_space(8.0);

                let lang = self.settings.language.clone();
                let total_size = self.total_scanned_size();
                let sub = match self.scan_state {
                    ScanState::Idle => tr(&lang, "no scan yet", "belum ada scan"),
                    ScanState::Scanning | ScanState::Paused => tr(&lang, "scanned so far", "ke-scan sejauh ini"),
                    ScanState::Complete => tr(&lang, "total size", "ukuran total"),
                    ScanState::CompleteWithSkipped | ScanState::Cancelled => tr(&lang, "partial results", "hasil parsial"),
                    ScanState::Error(_) => tr(&lang, "scan error", "error scan"),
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

                ui.add_space(12.0);
                egui::ScrollArea::vertical()
                    .id_salt("left_overview_scroll")
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(tr(&self.settings.language, "Drives", "Daftar Drive"))
                                .size(11.5)
                                .color(th.text_muted),
                        );
                        ui.add_space(6.0);

                        let drives = self.available_drives.clone();
                        let mut scan_drive: Option<PathBuf> = None;
                        for drv in &drives {
                            let is_active = self.scan_roots.iter().any(|r| r == Path::new(&drv.path));
                            let used_frac = drv.used_fraction();
                            let health_col = if used_frac >= 0.90 {
                                Color32::from_rgb(212, 82, 78)
                            } else if used_frac >= 0.75 {
                                Color32::from_rgb(198, 152, 92)
                            } else {
                                th.teal
                            };
                            let resp = egui::Frame::new()
                                .fill(if is_active { th.mint } else { Color32::TRANSPARENT })
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(Margin::symmetric(8, 6))
                                .show(ui, |ui| {
                                    ui.set_min_width(ui.available_width());
                                    ui.horizontal(|ui| {
                                        ui.label(
                                            RichText::new("●")
                                                .size(8.5)
                                                .color(health_col),
                                        );
                                        ui.label(
                                            RichText::new(format!("Drive {}", drv.path.trim_end_matches('\\')))
                                                .size(12.5)
                                                .strong()
                                                .color(if is_active { th.teal_dark } else { th.text_main }),
                                        );
                                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                            ui.label(
                                                RichText::new(format!(
                                                    "{} {}",
                                                    format_bytes(drv.free_bytes),
                                                    tr(&lang, "free", "sisa")
                                                ))
                                                    .size(11.0)
                                                    .color(th.text_muted),
                                            );
                                        });
                                    });
                                    ui.add_space(3.0);
                                    let (bar_r, _) = ui.allocate_exact_size(
                                        Vec2::new(ui.available_width(), 3.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(bar_r, CornerRadius::same(2), th.subtle);
                                    let fill_w = (bar_r.width() * used_frac).clamp(0.0, bar_r.width());
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(bar_r.min, Vec2::new(fill_w, bar_r.height())),
                                        CornerRadius::same(2),
                                        health_col,
                                    );
                                })
                                .response
                                .interact(egui::Sense::click())
                                .on_hover_text(format!(
                                    "{} ({})\n{} {} {}\n{}: {} ({:.0}% {})",
                                    tr(&lang, "Local Disk", "Disk Lokal"),
                                    drv.path.trim_end_matches('\\'),
                                    format_bytes(drv.free_bytes),
                                    tr(&lang, "free of", "sisa dari"),
                                    format_bytes(drv.total_bytes),
                                    tr(&lang, "Health", "Kesehatan"),
                                    drv.health_label_lang(&lang),
                                    used_frac * 100.0,
                                    tr(&lang, "used", "kepake")
                                ));
                            if resp.clicked() && !self.scan_state.is_busy() {
                                scan_drive = Some(PathBuf::from(&drv.path));
                            }
                        }
                        if let Some(p) = scan_drive {
                            self.begin_scan(p, ctx);
                        }

                        ui.add_space(12.0);
                        ui.label(
                            RichText::new(tr(&self.settings.language, "Smart cleanup", "Bersih-bersih Cepat"))
                                .size(11.5)
                                .color(th.text_muted),
                        );
                        ui.add_space(6.0);

                        if self.root.is_none() {
                            ui.label(
                                RichText::new(tr(&lang, "Scan a drive to detect cleanup categories", "Scan drive dulu buat deteksi kategori bersih-bersih"))
                                    .size(12.0)
                                    .color(th.text_muted),
                            );
                        } else {
                            for cat in CleanupCategory::ALL {
                                let tot = self.cleanup_totals.get(&cat).copied().unwrap_or(0);
                                let is_cat_active = self.active_cleanup == Some(cat);
                                let dot_col = cat.safety().color();
                                let resp = egui::Frame::new()
                                    .fill(if is_cat_active { th.mint } else { Color32::TRANSPARENT })
                                    .corner_radius(CornerRadius::same(7))
                                    .inner_margin(Margin::symmetric(8, 6))
                                    .show(ui, |ui| {
                                        ui.set_min_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(RichText::new("●").size(9.0).color(dot_col));
                                            ui.add(
                                                egui::Label::new(
                                                    RichText::new(cat.title_lang(&lang))
                                                        .size(12.5)
                                                        .color(if is_cat_active { th.teal_dark } else { th.text_main }),
                                                )
                                                .truncate(),
                                            );
                                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                                ui.label(
                                                    RichText::new(format_bytes(tot))
                                                        .size(11.5)
                                                        .color(th.text_muted),
                                                );
                                            });
                                        });
                                    })
                                    .response
                                    .interact(egui::Sense::click());
                                if resp.clicked() {
                                    if is_cat_active {
                                        self.active_cleanup = None;
                                    } else {
                                        self.active_cleanup = Some(cat);
                                    }
                                    self.last_cache_rebuild = Instant::now() - std::time::Duration::from_secs(1);
                                    self.dirty = true;
                                }
                            }
                        }

                        if self.scan_state.is_busy() {
                            ui.add_space(12.0);
                            soft_card(ui, th, |ui| {
                                ui.label(
                                    RichText::new(tr(&lang, "Currently scanning", "Lagi nge-scan"))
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
            });

        // Right Column: File types & Selection (scrollable so card never clips at bottom)
        egui::SidePanel::right("details_pane")
            .exact_width(240.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(16)))
            .show_inside(parent_ui, |ui| {
                self.tour_rects[3] = Some(ui.max_rect().expand(4.0));
                egui::ScrollArea::vertical()
                    .id_salt("right_details_scroll")
                    .show(ui, |ui| {
                        let lang = self.settings.language.clone();
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr(&lang, "File types", "Tipe file")).size(11.5).color(th.text_muted));
                            if self.types_computing {
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    draw_loading_dots(ui, th);
                                });
                            }
                        });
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
                            RichText::new(tr(&lang, "No files in this folder", "Gak ada file di folder ini"))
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
                            RichText::new(tr(&lang, "No folder selected", "Belum ada folder dipilih"))
                                .size(11.5)
                                .color(th.text_muted),
                        );
                    });
                }

                ui.add_space(16.0);

                // Selection detail card (multi-select aware)
                if self.selected_items.len() > 1 {
                    let selected_entries: Vec<Entry> = self
                        .selected_items
                        .iter()
                        .filter_map(|p| self.entries.get(p).cloned())
                        .collect();
                    let sum_size: u64 = selected_entries.iter().map(|e| e.size).sum();
                    soft_card(ui, th, |ui| {
                        ui.label(
                            RichText::new(format!(
                                "{} {}",
                                selected_entries.len(),
                                tr(&lang, "items selected", "item dipilih")
                            ))
                                .size(13.5)
                                .strong()
                                .color(th.text_main),
                        );
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("Total: {}", format_bytes(sum_size)))
                                .size(12.5)
                                .color(th.teal_dark),
                        );
                        ui.add_space(10.0);
                        let can_delete = !self.scan_state.is_busy() && !selected_entries.is_empty();
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    can_delete,
                                    egui::Button::new(RichText::new("Recycle Bin").size(12.0).color(th.text_warm))
                                        .fill(th.subtle)
                                        .corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                if self.settings.confirm_recycle_bin {
                                    self.delete_confirm = Some((selected_entries.clone(), false));
                                } else {
                                    self.execute_delete_many(selected_entries.clone());
                                }
                            }
                            if ui
                                .add_enabled(
                                    can_delete,
                                    egui::Button::new(RichText::new(tr(&lang, "Clear", "Bersihin")).size(12.0).color(th.text_muted))
                                        .fill(th.subtle)
                                        .corner_radius(CornerRadius::same(7)),
                                )
                                .clicked()
                            {
                                self.selected_items.clear();
                                self.selection_anchor = None;
                            }
                        });
                        ui.add_space(6.0);
                        if ui
                            .add_enabled(
                                can_delete,
                                egui::Button::new(
                                    RichText::new(tr(&lang, "Delete permanently", "Hapus permanen"))
                                        .size(11.5)
                                        .color(if can_delete { th.text_warm } else { th.text_muted }),
                                )
                                .fill(th.subtle)
                                .min_size(Vec2::new(ui.available_width(), 26.0))
                                .corner_radius(CornerRadius::same(7)),
                            )
                            .clicked()
                        {
                            self.delete_confirm = Some((selected_entries, true));
                        }
                    });
                } else if let Some(focus_path) = &self.focused {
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
                            let safety = evaluate_safety_lang(&item, &lang);
                            ui.add_space(6.0);
                            safety_pill(ui, &safety, &lang);
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(safety.reason)
                                        .size(11.0)
                                        .color(th.text_muted),
                                )
                                .wrap(),
                            );
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new(tr(&lang, "Open", "Buka")).size(12.0).color(th.text_main),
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
                                    RichText::new(tr(&lang, "Delete", "Hapus"))
                                        .size(12.0)
                                        .color(if can_delete { th.text_warm } else { th.text_muted }),
                                )
                                .fill(th.subtle)
                                .corner_radius(CornerRadius::same(7));
                                if ui.add_enabled(can_delete, del_btn).clicked() {
                                    if self.settings.confirm_recycle_bin {
                                        self.delete_confirm = Some((vec![item.clone()], false));
                                    } else {
                                        self.execute_delete_many(vec![item.clone()]);
                                    }
                                }
                            });
                            let can_delete = !self.scan_state.is_busy()
                                && Some(&item.path) != self.root.as_ref();
                            ui.add_space(6.0);
                            let perm_btn = egui::Button::new(
                                RichText::new(tr(&lang, "Delete permanently", "Hapus permanen"))
                                    .size(11.5)
                                    .color(if can_delete { th.text_warm } else { th.text_muted }),
                            )
                            .fill(th.subtle)
                            .min_size(Vec2::new(ui.available_width(), 26.0))
                            .corner_radius(CornerRadius::same(7));
                            if ui.add_enabled(can_delete, perm_btn).clicked() {
                                self.delete_confirm = Some((vec![item], true));
                            }
                        });
                    }
                }
                    });
            });

        // Center Column: Largest items + Space map
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(18)))
            .show_inside(parent_ui, |ui| {
                self.tour_rects[2] = Some(ui.max_rect().expand(4.0));
                // Largest items header
                ui.horizontal(|ui| {
                    let lang = self.settings.language.clone();
                    let list_title = if let Some(cat) = self.active_cleanup {
                        cat.title_lang(&lang).to_string()
                    } else {
                        tr(&lang, "Largest items", "Item Paling Gede").to_string()
                    };
                    ui.label(
                        RichText::new(list_title)
                            .size(14.5)
                            .strong()
                            .color(th.text_main),
                    );
                    if self.active_cleanup.is_some() {
                        if ui
                            .add(
                                egui::Button::new(RichText::new(tr(&lang, "Clear filter", "Hapus filter")).size(11.5).color(th.teal_dark))
                                    .fill(th.mint)
                                    .min_size(Vec2::new(72.0, 24.0))
                                    .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            self.active_cleanup = None;
                            self.last_cache_rebuild = Instant::now() - std::time::Duration::from_secs(1);
                            self.dirty = true;
                        }
                    } else if self.selected.is_some() && self.selected != self.root {
                        if compact_icon_button(ui, IconKind::UpArrow, tr(&lang, "Up", "Naik"), th.white, th.text_main).clicked() {
                            self.go_up();
                        }
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let sort_name = match self.sort_col {
                            SortColumn::Name => tr(&lang, "Name", "Nama"),
                            SortColumn::Size => tr(&lang, "Size", "Ukuran"),
                            SortColumn::Items => tr(&lang, "Items", "Item"),
                            SortColumn::Modified => tr(&lang, "Modified", "Diubah"),
                        };
                        let arrow = if self.sort_desc { "↓" } else { "↑" };
                        ui.label(
                            RichText::new(format!("{} {}", sort_name, arrow))
                                .size(12.0)
                                .color(th.text_muted),
                        );
                        let filter_res = ui.add(
                            egui::TextEdit::singleline(&mut self.filter_text)
                                .hint_text(tr(&lang, "Filter folder...", "Filter folder..."))
                                .desired_width(140.0),
                        );
                        if filter_res.changed() {
                            self.dirty = true;
                        }
                    });
                });

                ui.add_space(8.0);

                // Table header (clickable columns to sort)
                let avail_w = ui.available_width();
                let name_w = (avail_w * 0.44).max(140.0);
                let size_w = (avail_w * 0.17).max(70.0);
                let items_w = (avail_w * 0.15).max(60.0);
                let mod_w = (avail_w * 0.16).max(75.0);

                let lang = self.settings.language.clone();
                let mut clicked_sort: Option<SortColumn> = None;
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    if sort_header_cell(
                        ui,
                        name_w - 8.0,
                        tr(&lang, "Name", "Nama"),
                        self.sort_col == SortColumn::Name,
                        self.sort_desc,
                        th,
                    ) {
                        clicked_sort = Some(SortColumn::Name);
                    }
                    if sort_header_cell(
                        ui,
                        size_w,
                        tr(&lang, "Size", "Ukuran"),
                        self.sort_col == SortColumn::Size,
                        self.sort_desc,
                        th,
                    ) {
                        clicked_sort = Some(SortColumn::Size);
                    }
                    if sort_header_cell(
                        ui,
                        items_w,
                        tr(&lang, "Items", "Item"),
                        self.sort_col == SortColumn::Items,
                        self.sort_desc,
                        th,
                    ) {
                        clicked_sort = Some(SortColumn::Items);
                    }
                    if sort_header_cell(
                        ui,
                        mod_w,
                        tr(&lang, "Modified", "Diubah"),
                        self.sort_col == SortColumn::Modified,
                        self.sort_desc,
                        th,
                    ) {
                        clicked_sort = Some(SortColumn::Modified);
                    }
                });
                if let Some(col) = clicked_sort {
                    self.toggle_sort(col);
                }

                let map_reserved_h = if self.show_space_map { 205.0 } else { 34.0 };
                let table_h = (ui.available_height() - map_reserved_h).max(120.0);
                let mut open_folder: Option<String> = None;
                let mut focus_item: Option<String> = None;

                let row_count = self.cached_children.len().min(200);
                let mut clicked_row: Option<(usize, String)> = None;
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
                                    RichText::new(tr(
                                        &lang,
                                        "Choose a folder to analyze disk usage",
                                        "Pilih folder buat analisis pemakaian disk",
                                    ))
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
                                    RichText::new(tr(
                                        &lang,
                                        "No matching items in this folder",
                                        "Gak ada item yang cocok di folder ini",
                                    ))
                                        .size(12.5)
                                        .color(th.text_muted),
                                );
                            });
                            return;
                        }

                        for idx in 0..row_count {
                            let item = self.cached_children[idx].clone();
                            let is_focused = self.selected_items.contains(&item.path)
                                || (self.selected_items.is_empty()
                                    && self.focused.as_deref() == Some(&item.path));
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

                            let safety = evaluate_safety_lang(&item, &lang);
                            resp.clone().on_hover_ui(|ui| {
                                ui.set_max_width(280.0);
                                ui.label(RichText::new(&item.path).size(11.5).color(th.text_main));
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    safety_pill(ui, &safety, &lang);
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(safety.reason)
                                                .size(11.5)
                                                .color(th.text_muted),
                                        )
                                        .wrap(),
                                    );
                                });
                            });
                            if resp.clicked() {
                                clicked_row = Some((idx, item.path.clone()));
                            }
                            if resp.double_clicked() && item.dir {
                                open_folder = Some(item.path.clone());
                            }
                            let item_clone = item.clone();
                            resp.context_menu(|ui| {
                                if !self.selected_items.contains(&item_clone.path) {
                                    self.selected_items.clear();
                                    self.selected_items.insert(item_clone.path.clone());
                                    self.selection_anchor = Some(idx);
                                }
                                self.focused = Some(item_clone.path.clone());
                                self.item_context_menu(ui, ctx, &item_clone, th);
                            });

                            if idx + 1 < row_count {
                                list_row_divider(ui, th, avail_w);
                            }
                        }
                    });

                ui.add_space(14.0);

                // Space map header (compact + collapsible so Largest items gets main focus)
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(tr(&self.settings.language, "Space map", "Peta Ruang"))
                            .size(14.0)
                            .strong()
                            .color(th.text_main),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let toggle_label = if self.show_space_map {
                            tr(&self.settings.language, "Hide", "Sembunyiin")
                        } else {
                            tr(&self.settings.language, "Show", "Tampilin")
                        };
                        if ui
                            .add(
                                egui::Button::new(RichText::new(toggle_label).size(11.5).color(th.text_muted))
                                    .fill(th.subtle)
                                    .min_size(Vec2::new(46.0, 22.0))
                                    .corner_radius(CornerRadius::same(6)),
                            )
                            .clicked()
                        {
                            self.show_space_map = !self.show_space_map;
                        }
                        ui.label(
                            RichText::new(tr(&self.settings.language, "Treemap", "Peta Kotak"))
                                .size(12.0)
                                .color(th.text_muted),
                        );
                    });
                });
                if self.show_space_map {
                    ui.add_space(6.0);

                    // Compact Treemap area (175px)
                    let map_h = ui.available_height().clamp(140.0, 178.0);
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
                                tr(
                                    &self.settings.language,
                                    "Space map will appear after scanning",
                                    "Peta ruang bakal muncul kelar scan",
                                )
                            } else {
                                tr(
                                    &self.settings.language,
                                    "No sized items to display",
                                    "Gak ada item berukuran buat ditampilin",
                                )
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
                            let lang = self.settings.language.clone();
                            let safety = self
                                .entries
                                .get(&tile.item.path)
                                .map(|e| evaluate_safety_lang(e, &lang));
                            resp.clone().on_hover_ui(|ui| {
                                ui.set_max_width(280.0);
                                let sub = if tile.item.dir {
                                    format!(
                                        "{} ({:.1}%) · {} item",
                                        format_bytes(tile.item.size),
                                        pct,
                                        format_count(tile.item.count)
                                    )
                                } else {
                                    format!("{} ({:.1}%)", format_bytes(tile.item.size), pct)
                                };
                                ui.label(RichText::new(&tile.item.name).size(12.5).strong().color(th.text_main));
                                ui.label(RichText::new(sub).size(11.5).color(th.text_muted));
                                if let Some(s) = &safety {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| {
                                        safety_pill(ui, s, &lang);
                                        ui.add(
                                            egui::Label::new(
                                                RichText::new(&s.reason)
                                                    .size(11.5)
                                                    .color(th.text_muted),
                                            )
                                            .wrap(),
                                        );
                                    });
                                }
                            });

                            if resp.clicked() {
                                focus_item = Some(tile.item.path.clone());
                            }
                            if resp.double_clicked() && tile.item.dir {
                                open_folder = Some(tile.item.path.clone());
                            }
                            if let Some(entry_clone) = self.entries.get(&tile.item.path).cloned() {
                                resp.context_menu(|ui| {
                                    self.focused = Some(entry_clone.path.clone());
                                    self.item_context_menu(ui, ctx, &entry_clone, th);
                                });
                            }
                        }
                    }
                }

                if let Some((idx, path)) = clicked_row {
                    let mods = ctx.input(|i| i.modifiers);
                    self.handle_row_click(idx, path, mods.shift, mods.ctrl || mods.command);
                }
                if let Some(p) = focus_item {
                    self.selected_items.clear();
                    self.selected_items.insert(p.clone());
                    self.focused = Some(p);
                }
                if let Some(p) = open_folder {
                    self.select_folder(p);
                }
            });
    }

    fn item_context_menu(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &egui::Context,
        item: &Entry,
        th: &Theme,
    ) {
        let lang = self.settings.language.clone();
        ui.set_width(176.0);
        ui.spacing_mut().item_spacing.y = 2.0;
        if item.dir && self.selected.as_deref() != Some(&item.path) {
            if menu_btn(ui, th, tr(&lang, "Open folder", "Buka folder"), true, false).clicked() {
                self.select_folder(item.path.clone());
                ui.close_menu();
            }
        }
        if menu_btn(ui, th, tr(&lang, "Open in Explorer", "Buka di Explorer"), true, false).clicked() {
            Self::open_in_explorer(item);
            ui.close_menu();
        }
        if menu_btn(ui, th, tr(&lang, "Command Prompt here", "Buka CMD di sini"), true, false).clicked() {
            let target_dir = if item.dir {
                item.path.as_str()
            } else {
                item.parent.as_str()
            };
            if !target_dir.is_empty() {
                let _ = std::process::Command::new("cmd.exe")
                    .args(["/C", "start", "cmd.exe", "/K", &format!("cd /d \"{}\"", target_dir)])
                    .spawn();
            }
            ui.close_menu();
        }
        if menu_btn(ui, th, tr(&lang, "Copy path", "Salin path"), true, false).clicked() {
            ctx.copy_text(item.path.clone());
            self.status_note = Some(format!("{}: {}", tr(&lang, "Copied", "Kesalin"), item.path));
            ui.close_menu();
        }

        let can_delete = !self.scan_state.is_busy() && Some(&item.path) != self.root.as_ref();
        menu_divider(ui, th);
        let multi_targets: Vec<Entry> = if self.selected_items.len() > 1 {
            self.selected_items
                .iter()
                .filter_map(|p| self.entries.get(p).cloned())
                .filter(|e| Some(&e.path) != self.root.as_ref())
                .collect()
        } else {
            vec![item.clone()]
        };
        let recycle_lbl = if multi_targets.len() > 1 {
            format!(
                "{} {} {}",
                tr(&lang, "Move", "Buang"),
                multi_targets.len(),
                tr(&lang, "items to Recycle Bin", "item ke Recycle Bin")
            )
        } else {
            tr(&lang, "Move to Recycle Bin", "Buang ke Recycle Bin").to_string()
        };
        let perm_lbl = if multi_targets.len() > 1 {
            format!(
                "{} {} {}",
                tr(&lang, "Delete", "Hapus"),
                multi_targets.len(),
                tr(&lang, "items permanently", "item permanen")
            )
        } else {
            tr(&lang, "Delete permanently", "Hapus permanen").to_string()
        };
        if menu_btn(ui, th, &recycle_lbl, can_delete, false).clicked() {
            if self.settings.confirm_recycle_bin {
                self.delete_confirm = Some((multi_targets.clone(), false));
            } else {
                self.execute_delete_many(multi_targets.clone());
            }
            ui.close_menu();
        }
        if menu_btn(ui, th, &perm_lbl, can_delete, true).clicked() {
            self.delete_confirm = Some((multi_targets, true));
            ui.close_menu();
        }
    }

    fn handle_row_click(&mut self, idx: usize, path: String, shift: bool, ctrl: bool) {
        let row_count = self.cached_children.len().min(200);
        if shift && ctrl {
            let anchor = self
                .selection_anchor
                .unwrap_or(idx)
                .min(row_count.saturating_sub(1));
            let (lo, hi) = if anchor <= idx {
                (anchor, idx)
            } else {
                (idx, anchor)
            };
            for i in lo..=hi {
                if let Some(it) = self.cached_children.get(i) {
                    self.selected_items.insert(it.path.clone());
                }
            }
            self.focused = Some(path);
        } else if shift {
            self.selected_items.clear();
            let anchor = self
                .selection_anchor
                .unwrap_or(idx)
                .min(row_count.saturating_sub(1));
            let (lo, hi) = if anchor <= idx {
                (anchor, idx)
            } else {
                (idx, anchor)
            };
            for i in lo..=hi {
                if let Some(it) = self.cached_children.get(i) {
                    self.selected_items.insert(it.path.clone());
                }
            }
            self.focused = Some(path);
        } else if ctrl {
            if self.selected_items.contains(&path) {
                self.selected_items.remove(&path);
            } else {
                self.selected_items.insert(path.clone());
            }
            self.selection_anchor = Some(idx);
            self.focused = Some(path);
        } else {
            self.selected_items.clear();
            self.selected_items.insert(path.clone());
            self.selection_anchor = Some(idx);
            self.focused = Some(path);
        }
    }

    fn execute_delete_many(&mut self, targets: Vec<Entry>) {
        if self.scan_state.is_busy() {
            self.status_note = Some(
                tr(&self.settings.language, "Pause or finish scan before deleting.", "Jeda atau kelarin scan dulu sebelum hapus.")
                    .to_string(),
            );
            return;
        }
        if self.delete_rx.is_some() || targets.is_empty() {
            return;
        }
        let label = if targets.len() == 1 {
            format!(
                "{} {}...",
                tr(&self.settings.language, "Moving", "Memindahkan"),
                targets[0].name
            )
        } else {
            format!(
                "{} {} items...",
                tr(&self.settings.language, "Moving", "Memindahkan"),
                targets.len()
            )
        };
        self.delete_in_progress = Some(label);
        let (tx, rx) = std::sync::mpsc::channel();
        self.delete_rx = Some(rx);
        std::thread::spawn(move || {
            let mut deleted = Vec::new();
            let mut last_err = None;
            for target in targets {
                match trash::delete(&target.path) {
                    Ok(()) => deleted.push(target),
                    Err(err) => last_err = Some(err.to_string()),
                }
            }
            let _ = tx.send(DeleteOutcome {
                deleted,
                last_err,
                permanent: false,
            });
        });
    }

    fn execute_permanent_delete_many(&mut self, targets: Vec<Entry>) {
        if self.scan_state.is_busy() {
            self.status_note = Some(
                tr(&self.settings.language, "Pause or finish scan before deleting.", "Jeda atau kelarin scan dulu sebelum hapus.")
                    .to_string(),
            );
            return;
        }
        if self.delete_rx.is_some() || targets.is_empty() {
            return;
        }
        let label = if targets.len() == 1 {
            format!(
                "{} {}...",
                tr(&self.settings.language, "Deleting", "Ngehapus"),
                targets[0].name
            )
        } else {
            format!(
                "{} {} items...",
                tr(&self.settings.language, "Deleting", "Ngehapus"),
                targets.len()
            )
        };
        self.delete_in_progress = Some(label);
        let (tx, rx) = std::sync::mpsc::channel();
        self.delete_rx = Some(rx);
        std::thread::spawn(move || {
            let mut deleted = Vec::new();
            let mut last_err = None;
            for target in targets {
                let res = if target.dir {
                    std::fs::remove_dir_all(&target.path)
                } else {
                    std::fs::remove_file(&target.path)
                };
                match res {
                    Ok(()) => deleted.push(target),
                    Err(err) => last_err = Some(err.to_string()),
                }
            }
            let _ = tx.send(DeleteOutcome {
                deleted,
                last_err,
                permanent: true,
            });
        });
    }

    fn render_tree_node(
        &mut self,
        ui: &mut egui::Ui,
        path: &str,
        depth: usize,
        th: &Theme,
        ctx: &egui::Context,
    ) {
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
        resp.context_menu(|ui| {
            self.focused = Some(entry.path.clone());
            self.item_context_menu(ui, ctx, &entry, th);
        });

        if is_expanded {
            for child in child_dirs.into_iter().take(40) {
                self.render_tree_node(ui, &child.path, depth + 1, th, ctx);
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
                let lang = self.settings.language.clone();
                ui.label(
                    RichText::new(tr(&lang, "Selected change", "Perubahan dipilih"))
                        .size(13.0)
                        .strong()
                        .color(th.text_main),
                );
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
                                    row.kind.label_lang(&lang),
                                    format_delta(row.delta)
                                ))
                                .size(12.0)
                                .strong()
                                .color(if row.delta >= 0 { th.text_warm } else { th.teal_dark }),
                            );
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr(&lang, "Current size", "Ukuran sekarang")).size(12.0).color(th.text_muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format_bytes(row.curr_size)).size(12.0).strong().color(th.text_main));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr(&lang, "Previous size", "Ukuran sebelumnya")).size(12.0).color(th.text_muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format_bytes(row.prev_size)).size(12.0).color(th.text_muted));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr(&lang, "Files added", "File ditambah")).size(12.0).color(th.text_muted));
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.label(RichText::new(format_count(log.files_added)).size(12.0).color(th.text_muted));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(tr(&lang, "Files removed", "File dihapus")).size(12.0).color(th.text_muted));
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
                                    RichText::new(tr(&lang, "Largest additions", "Tambahan paling gede"))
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
                        ui.label(RichText::new(tr(&lang, "No selection", "Belum ada dipilih")).size(13.0).color(th.text_muted));
                    });
                }
            });

        // Main Log area
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(th.app_bg).inner_margin(Margin::same(22)))
            .show_inside(parent_ui, |ui| {
                let lang = self.settings.language.clone();
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(RichText::new(tr(&lang, "Log", "Catatan")).size(22.0).strong().color(th.text_main));
                        let sub = match &self.root {
                            Some(r) => format!(
                                "{} · {}",
                                tr(&lang, "Since previous snapshot", "Sejak snapshot sebelumnya"),
                                r
                            ),
                            None => tr(&lang, "Scan a folder to compare with a saved snapshot", "Scan folder buat dibandingin sama snapshot tersimpan").to_string(),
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
                            RichText::new(tr(
                                &lang,
                                "Save a snapshot, then scan the same location again.",
                                "Simpan snapshot dulu, terus scan lokasi yang sama lagi.",
                            ))
                                .size(14.0)
                                .color(th.text_main),
                        );
                        ui.add_space(8.0);
                        if self.scan_state.can_save_snapshot() {
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(tr(&lang, "Save snapshot", "Simpan snapshot")).color(Color32::WHITE),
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
                                RichText::new(tr(
                                    &lang,
                                    "Partial results — this comparison is based on an incomplete or skipped-item scan.",
                                    "Hasil parsial — perbandingan ini berdasarkan scan yang belum kelar atau ada item dilewatin.",
                                ))
                                    .size(12.0)
                                    .color(th.text_warm),
                            );
                        });
                    ui.add_space(12.0);
                }

                // 3 Stat Cards
                ui.columns(3, |cols| {
                    soft_card(&mut cols[0], th, |ui| {
                        ui.label(RichText::new(tr(&lang, "Net change", "Perubahan bersih")).size(11.5).color(th.text_muted));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format_delta(log.net_change))
                                .size(21.0)
                                .strong()
                                .color(if log.net_change >= 0 { th.text_warm } else { th.teal_dark }),
                        );
                    });
                    soft_card(&mut cols[1], th, |ui| {
                        ui.label(RichText::new(tr(&lang, "Added", "Ditambah")).size(11.5).color(th.text_muted));
                        ui.add_space(4.0);
                        ui.label(
                            RichText::new(format!("+{}", format_bytes(log.added_bytes)))
                                .size(21.0)
                                .strong()
                                .color(th.text_main),
                        );
                    });
                    soft_card(&mut cols[2], th, |ui| {
                        ui.label(RichText::new(tr(&lang, "Removed", "Dihapus")).size(11.5).color(th.text_muted));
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
                ui.label(RichText::new(tr(&lang, "Biggest changes", "Perubahan paling gede")).size(14.5).strong().color(th.text_main));
                ui.add_space(8.0);

                if log.rows.is_empty() {
                    soft_card(ui, th, |ui| {
                        ui.label(
                            RichText::new(tr(
                                &lang,
                                "No size changes detected since the saved snapshot.",
                                "Gak ada perubahan ukuran sejak snapshot terakhir.",
                            ))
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
                    left_cell(ui, delta_w, RichText::new(tr(&lang, "Delta", "Selisih")).size(11.5).color(th.text_muted));
                    left_cell(ui, now_w, RichText::new(tr(&lang, "Now", "Sekarang")).size(11.5).color(th.text_muted));
                    left_cell(ui, kind_w, RichText::new(tr(&lang, "Change", "Perubahan")).size(11.5).color(th.text_muted));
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
                        if idx + 1 < log.rows.len() {
                            list_row_divider(ui, th, avail_w);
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
                screen,
                CornerRadius::ZERO,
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

fn detect_local_drives() -> Vec<DriveInfo> {
    let mut drives = Vec::new();
    for letter in b'C'..=b'Z' {
        let drv = format!("{}:\\", letter as char);
        if let Some((total_bytes, free_bytes)) = query_drive_space(&drv) {
            drives.push(DriveInfo {
                path: drv,
                total_bytes,
                free_bytes,
            });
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
    style.interaction.selectable_labels = false;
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

fn sort_header_cell(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    active: bool,
    desc: bool,
    th: &Theme,
) -> bool {
    let text = if active {
        format!("{} {}", label, if desc { "↓" } else { "↑" })
    } else {
        label.to_string()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 22.0), egui::Sense::click());
    let color = if active {
        th.teal_dark
    } else if resp.hovered() {
        th.text_main
    } else {
        th.text_muted
    };
    let rt = RichText::new(text).size(11.5);
    let rt = if active { rt.strong() } else { rt };
    let galley = ui.painter().layout_no_wrap(
        rt.text().to_string(),
        egui::FontId::proportional(11.5),
        color,
    );
    ui.painter().with_clip_rect(rect).galley(
        egui::Pos2::new(rect.left(), rect.center().y - galley.size().y * 0.5),
        galley,
        color,
    );
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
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

fn safety_pill(ui: &mut egui::Ui, safety: &crate::safety::SafetyInfo, lang: &str) {
    let fg = safety.level.color();
    let bg = Color32::from_rgba_unmultiplied(fg.r(), fg.g(), fg.b(), 34);
    egui::Frame::new()
        .fill(bg)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(7, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(safety.level.badge_lang(lang))
                    .size(10.5)
                    .strong()
                    .color(fg),
            );
        });
}

fn draw_fluid_spinner(ui: &mut egui::Ui, th: &Theme, radius: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(radius * 2.4), egui::Sense::hover());
    let c = rect.center();
    let t = ui.input(|i| i.time) as f32;
    let p = ui.painter();

    // Subtle track ring
    p.circle_stroke(
        c,
        radius,
        Stroke::new(3.0_f32, th.subtle),
    );

    // Fluid rotating & breathing arc
    let base_angle = t * 4.4;
    let arc_span = 1.6 + 1.1 * (t * 2.7).sin();
    let segs = 28usize;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = base_angle + (i as f32 / segs as f32) * arc_span;
        pts.push(egui::Pos2::new(c.x + radius * a.cos(), c.y + radius * a.sin()));
    }
    p.add(egui::Shape::line(pts, Stroke::new(3.2_f32, th.teal)));
}

fn draw_loading_dots(ui: &mut egui::Ui, th: &Theme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(28.0, 12.0), egui::Sense::hover());
    let t = ui.input(|i| i.time);
    let phase = ((t * 3.2) as usize) % 4; // 0, 1, 2, 3 filled dots
    let p = ui.painter();
    for i in 0..3 {
        let cx = rect.left() + 5.0 + (i as f32) * 8.0;
        let cy = rect.center().y;
        let filled = i < phase;
        if filled {
            p.circle_filled(egui::Pos2::new(cx, cy), 2.8, th.teal);
        } else {
            p.circle_stroke(
                egui::Pos2::new(cx, cy),
                2.6,
                Stroke::new(1.1_f32, th.text_muted.gamma_multiply(0.55)),
            );
        }
    }
}

fn list_row_divider(ui: &mut egui::Ui, th: &Theme, width: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 2.0), egui::Sense::hover());
    let col = if th.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 14)
    } else {
        Color32::from_rgba_unmultiplied(39, 54, 74, 14)
    };
    ui.painter().line_segment(
        [
            egui::Pos2::new(rect.left() + 8.0, rect.center().y),
            egui::Pos2::new(rect.right() - 8.0, rect.center().y),
        ],
        Stroke::new(1.0_f32, col),
    );
}

fn menu_btn(
    ui: &mut egui::Ui,
    th: &Theme,
    label: &str,
    enabled: bool,
    danger: bool,
) -> egui::Response {
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 28.0), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, CornerRadius::same(6), th.mint);
    }
    let col = if !enabled {
        th.text_muted.gamma_multiply(0.55)
    } else if danger {
        th.text_warm
    } else if resp.hovered() {
        th.teal_dark
    } else {
        th.text_main
    };
    let galley = ui.painter().layout_no_wrap(label.to_string(), egui::FontId::proportional(12.5), col);
    let pos = egui::Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y * 0.5);
    ui.painter().galley(pos, galley, col);
    resp
}

fn menu_divider(ui: &mut egui::Ui, th: &Theme) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), egui::Sense::hover());
    let y = rect.center().y;
    let line_col = if th.is_dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 24)
    } else {
        Color32::from_rgba_unmultiplied(39, 54, 74, 24)
    };
    ui.painter().line_segment(
        [egui::Pos2::new(rect.left() + 8.0, y), egui::Pos2::new(rect.right() - 8.0, y)],
        Stroke::new(1.0_f32, line_col),
    );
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
        app.rebuild_caches(&egui::Context::default());

        assert!(!app.entries.contains_key("C:\\root\\sub\\big.bin"));
        assert_eq!(app.entries["C:\\root\\sub"].size, 0);
        assert_eq!(app.entries["C:\\root\\sub"].count, 0);
        assert_eq!(app.entries["C:\\root"].size, 500);
        assert_eq!(app.entries["C:\\root"].count, 1);
        assert!(app.cached_types.is_empty());
    }

    #[test]
    fn multi_select_click_ctrl_shift_and_ctrl_shift() {
        let mut app = StoriumApp::default();
        app.scan_state = ScanState::Scanning; // works even while scanning
        for i in 0..5 {
            app.cached_children.push(Entry {
                path: format!("C:\\root\\f{}", i),
                parent: "C:\\root".into(),
                name: format!("f{}", i),
                size: (5 - i as u64) * 100,
                count: 0,
                dir: false,
                modified: 0,
                category: ".bin".into(),
                error: None,
            });
        }

        // Normal click row 0
        app.handle_row_click(0, "C:\\root\\f0".into(), false, false);
        assert_eq!(app.selected_items.len(), 1);

        // Shift+Click row 2 -> selects 0, 1, 2
        app.handle_row_click(2, "C:\\root\\f2".into(), true, false);
        assert_eq!(app.selected_items.len(), 3);
        assert!(app.selected_items.contains("C:\\root\\f1"));

        // Ctrl+Click row 4 -> adds 4 (now 0, 1, 2, 4) and sets anchor=4
        app.handle_row_click(4, "C:\\root\\f4".into(), false, true);
        assert_eq!(app.selected_items.len(), 4);

        // Ctrl+Click row 1 -> toggles 1 off (now 0, 2, 4) and sets anchor=1
        app.handle_row_click(1, "C:\\root\\f1".into(), false, true);
        assert_eq!(app.selected_items.len(), 3);
        assert!(!app.selected_items.contains("C:\\root\\f1"));

        // Ctrl+Shift+Click row 3 -> adds range 1..=3 while keeping 0 and 4 (now 0,1,2,3,4)
        app.handle_row_click(3, "C:\\root\\f3".into(), true, true);
        assert_eq!(app.selected_items.len(), 5);
    }

    #[test]
    fn sort_columns_toggle_ascending_and_descending() {
        let mut app = StoriumApp::default();
        app.cached_children = vec![
            Entry {
                path: "C:\\b".into(),
                parent: "C:\\".into(),
                name: "Beta".into(),
                size: 100,
                count: 5,
                dir: true,
                modified: 20,
                category: "Folder".into(),
                error: None,
            },
            Entry {
                path: "C:\\a".into(),
                parent: "C:\\".into(),
                name: "alpha".into(),
                size: 300,
                count: 1,
                dir: false,
                modified: 10,
                category: ".bin".into(),
                error: None,
            },
        ];

        // Default is Size desc -> alpha (300) first
        app.toggle_sort(SortColumn::Size); // toggle to Size asc -> Beta (100) first
        assert!(!app.sort_desc);
        assert_eq!(app.cached_children[0].name, "Beta");

        // Switch to Name -> defaults to asc -> alpha first
        app.toggle_sort(SortColumn::Name);
        assert!(!app.sort_desc);
        assert_eq!(app.cached_children[0].name, "alpha");

        // Toggle Name -> desc -> Beta first
        app.toggle_sort(SortColumn::Name);
        assert!(app.sort_desc);
        assert_eq!(app.cached_children[0].name, "Beta");

        // Switch to Items -> defaults to desc -> Beta (5) first
        app.toggle_sort(SortColumn::Items);
        assert!(app.sort_desc);
        assert_eq!(app.cached_children[0].name, "Beta");
    }

    #[test]
    fn breadcrumbs_split_subfolders_from_root() {
        let mut app = StoriumApp::default();
        app.root = Some("C:\\".into());
        app.selected = Some("C:\\Users\\User\\AppData".into());
        let crumbs = app.build_breadcrumbs();
        assert_eq!(
            crumbs,
            vec![
                ("C:\\".into(), "C:\\".into()),
                ("Users".into(), "C:\\Users".into()),
                ("User".into(), "C:\\Users\\User".into()),
                ("AppData".into(), "C:\\Users\\User\\AppData".into()),
            ]
        );
    }
}
