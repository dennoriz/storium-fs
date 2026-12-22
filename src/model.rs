use chrono::{DateTime, Local, TimeZone};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, Default)]
pub struct Entry {
    pub path: String,
    pub parent: String,
    pub name: String,
    pub size: u64,
    pub count: u64,
    pub dir: bool,
    pub modified: u64,
    pub category: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScanState {
    Idle,
    Scanning,
    Paused,
    Complete,
    CompleteWithSkipped,
    Cancelled,
    Error(String),
}

impl ScanState {
    pub fn is_busy(&self) -> bool {
        matches!(self, ScanState::Scanning | ScanState::Paused)
    }

    pub fn is_partial(&self) -> bool {
        matches!(self, ScanState::CompleteWithSkipped | ScanState::Cancelled)
    }

    pub fn can_save_snapshot(&self) -> bool {
        matches!(self, ScanState::Complete | ScanState::CompleteWithSkipped)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub root: String,
    pub at: u64,
    pub partial: bool,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Added,
    Removed,
    Grown,
    Shrunk,
}

impl DiffKind {
    pub fn label(&self) -> &'static str {
        self.label_lang("en")
    }

    pub fn label_lang(&self, lang: &str) -> &'static str {
        if lang == "id_gaul" {
            match self {
                DiffKind::Added => "ditambah",
                DiffKind::Removed => "dihapus",
                DiffKind::Grown => "membengkak",
                DiffKind::Shrunk => "menyusut",
            }
        } else {
            match self {
                DiffKind::Added => "added",
                DiffKind::Removed => "removed",
                DiffKind::Grown => "grown",
                DiffKind::Shrunk => "shrunk",
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct DiffRow {
    pub path: String,
    pub name: String,
    pub dir: bool,
    pub prev_size: u64,
    pub curr_size: u64,
    pub delta: i128,
    pub kind: DiffKind,
}

#[derive(Clone, Debug)]
pub struct LogSummary {
    pub snapshot_at: u64,
    pub snapshot_partial: bool,
    pub current_partial: bool,
    pub net_change: i128,
    pub added_bytes: u64,
    pub removed_bytes: u64,
    pub files_added: u64,
    pub files_removed: u64,
    pub rows: Vec<DiffRow>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSettings {
    pub dark_mode: bool,
    #[serde(default = "default_lang")]
    pub language: String,
    pub binary_units: bool,
    pub confirm_recycle_bin: bool,
    pub show_count_col: bool,
    pub show_modified_col: bool,
    pub show_size_bars: bool,
    pub treemap_labels: bool,
    pub treemap_gap: f32,
    pub treemap_max_tiles: usize,
    pub skip_symlinks: bool,
    pub exclude_patterns: String,
    #[serde(default)]
    pub onboarding_done: bool,
}

fn default_lang() -> String {
    "en".to_string()
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            dark_mode: false,
            language: default_lang(),
            binary_units: true,
            confirm_recycle_bin: true,
            show_count_col: true,
            show_modified_col: true,
            show_size_bars: false,
            treemap_labels: true,
            treemap_gap: 5.0,
            treemap_max_tiles: 36,
            skip_symlinks: true,
            exclude_patterns: String::new(),
            onboarding_done: false,
        }
    }
}

#[derive(Clone, Debug)]
pub struct DriveInfo {
    pub path: String,
    pub total_bytes: u64,
    pub free_bytes: u64,
}

impl DriveInfo {
    pub fn used_bytes(&self) -> u64 {
        self.total_bytes.saturating_sub(self.free_bytes)
    }

    pub fn used_fraction(&self) -> f32 {
        if self.total_bytes == 0 {
            0.0
        } else {
            (self.used_bytes() as f64 / self.total_bytes as f64) as f32
        }
    }

    pub fn health_label(&self) -> &'static str {
        self.health_label_lang("en")
    }

    pub fn health_label_lang(&self, lang: &str) -> &'static str {
        let used = self.used_fraction();
        if lang == "id_gaul" {
            if used >= 0.90 {
                "Kritis nih"
            } else if used >= 0.75 {
                "Mulai penuh"
            } else {
                "Aman jaya"
            }
        } else if used >= 0.90 {
            "Low space"
        } else if used >= 0.75 {
            "Getting full"
        } else {
            "Healthy"
        }
    }
}

#[cfg(windows)]
pub fn query_drive_space(root: &str) -> Option<(u64, u64)> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            lpDirectoryName: *const u16,
            lpFreeBytesAvailableToCaller: *mut u64,
            lpTotalNumberOfBytes: *mut u64,
            lpTotalNumberOfFreeBytes: *mut u64,
        ) -> i32;
    }
    let wide: Vec<u16> = OsStr::new(root).encode_wide().chain(std::iter::once(0)).collect();
    let mut avail: u64 = 0;
    let mut total: u64 = 0;
    let mut free: u64 = 0;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut avail, &mut total, &mut free) };
    if ok != 0 && total > 0 {
        Some((total, avail))
    } else {
        None
    }
}

#[cfg(not(windows))]
pub fn query_drive_space(_root: &str) -> Option<(u64, u64)> {
    None
}

pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    const MB: f64 = KB * 1024.0;
    const GB: f64 = MB * 1024.0;
    const TB: f64 = GB * 1024.0;

    let b = bytes as f64;
    if b >= TB {
        format!("{:.1} TB", b / TB)
    } else if b >= GB {
        format!("{:.1} GB", b / GB)
    } else if b >= MB {
        format!("{:.1} MB", b / MB)
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{} B", bytes)
    }
}

pub fn format_delta(delta: i128) -> String {
    if delta == 0 {
        return "0 B".to_string();
    }
    let sign = if delta > 0 { "+" } else { "−" };
    let abs = delta.unsigned_abs() as u64;
    format!("{}{}", sign, format_bytes(abs))
}

pub fn format_count(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, ch) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out.chars().rev().collect()
}

pub fn format_modified(unix_secs: u64) -> String {
    if unix_secs == 0 {
        return "—".to_string();
    }
    let Some(dt): Option<DateTime<Local>> = Local.timestamp_opt(unix_secs as i64, 0).single() else {
        return "—".to_string();
    };
    let now = Local::now();
    if dt.date_naive() == now.date_naive() {
        "Today".to_string()
    } else if dt.date_naive() + chrono::Duration::days(1) == now.date_naive() {
        "Yesterday".to_string()
    } else {
        dt.format("%b %d, %Y").to_string()
    }
}

pub fn format_timestamp(unix_secs: u64) -> String {
    if unix_secs == 0 {
        return "Unknown".to_string();
    }
    let Some(dt): Option<DateTime<Local>> = Local.timestamp_opt(unix_secs as i64, 0).single() else {
        return "Unknown".to_string();
    };
    dt.format("%b %d, %Y %H:%M").to_string()
}

pub fn categorize_path(path: &Path, is_dir: bool) -> String {
    if is_dir {
        return "Folder".to_string();
    }
    match path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_lowercase())
        .as_deref()
    {
        Some(ext) if !ext.is_empty() => format!(".{}", ext),
        _ => "No extension".to_string(),
    }
}
