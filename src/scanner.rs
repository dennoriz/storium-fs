use crate::model::{Entry, categorize_path};
use eframe::egui;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver},
};
use std::time::{Duration, Instant, UNIX_EPOCH};

pub enum ScanMsg {
    Batch(Vec<Entry>),
    Progress {
        current_dir: String,
        skipped: u64,
        main_reason: Option<String>,
    },
    Done {
        cancelled: bool,
        skipped: u64,
        main_reason: Option<String>,
    },
}

fn record_skip(reasons: &mut HashMap<&'static str, u64>, reason: &'static str) {
    *reasons.entry(reason).or_insert(0) += 1;
}

fn top_reason(reasons: &HashMap<&'static str, u64>) -> Option<String> {
    reasons
        .iter()
        .max_by_key(|(_, count)| *count)
        .map(|(reason, _)| (*reason).to_string())
}

pub fn start_scan(
    paths: Vec<PathBuf>,
    virtual_parent: Option<String>,
    skip_symlinks: bool,
    exclude_patterns: Vec<String>,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
    ctx: egui::Context,
) -> Receiver<ScanMsg> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut batch = Vec::with_capacity(1024);
        let mut skipped: u64 = 0;
        let mut reasons: HashMap<&'static str, u64> = HashMap::new();
        let mut last_send = Instant::now();
        let mut current_dir = paths
            .first()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                paths
                    .first()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default()
            });

        for root_path in &paths {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            for item in walkdir::WalkDir::new(root_path).follow_links(!skip_symlinks) {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                while pause.load(Ordering::Relaxed) && !cancel.load(Ordering::Relaxed) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                if cancel.load(Ordering::Relaxed) {
                    break;
                }

                let entry = match item {
                    Ok(e) => e,
                    Err(err) => {
                        skipped += 1;
                        let reason = if let Some(io_err) = err.io_error() {
                            match io_err.kind() {
                                std::io::ErrorKind::PermissionDenied => "Access denied",
                                std::io::ErrorKind::NotFound => "Not found",
                                _ => "I/O error",
                            }
                        } else {
                            "Walk error"
                        };
                        record_skip(&mut reasons, reason);
                        continue;
                    }
                };

                if skip_symlinks && entry.file_type().is_symlink() {
                    skipped += 1;
                    record_skip(&mut reasons, "Symlink/junction skipped");
                    continue;
                }
                if !exclude_patterns.is_empty() {
                    let fname = entry.file_name().to_string_lossy().to_lowercase();
                    if exclude_patterns.iter().any(|pat| matches_glob(pat, &fname)) {
                        skipped += 1;
                        record_skip(&mut reasons, "Excluded by filter");
                        continue;
                    }
                }

                let meta = match entry.metadata() {
                    Ok(m) => m,
                    Err(err) => {
                        skipped += 1;
                        let reason = if let Some(io_err) = err.io_error() {
                            if io_err.kind() == std::io::ErrorKind::PermissionDenied {
                                "Access denied"
                            } else {
                                "Metadata error"
                            }
                        } else {
                            "Metadata error"
                        };
                        record_skip(&mut reasons, reason);
                        continue;
                    }
                };

                let is_dir = meta.is_dir();
                let entry_path = entry.path();
                if is_dir {
                    if let Some(name) = entry_path.file_name() {
                        let s = name.to_string_lossy();
                        if !s.is_empty() {
                            current_dir = s.to_string();
                        }
                    }
                }

                let path_str = entry_path.to_string_lossy().to_string();
                let parent_str = if entry_path == root_path.as_path() {
                    virtual_parent.clone().unwrap_or_else(|| {
                        entry_path
                            .parent()
                            .map(|p| p.to_string_lossy().to_string())
                            .unwrap_or_default()
                    })
                } else {
                    entry_path
                        .parent()
                        .map(|p| p.to_string_lossy().to_string())
                        .unwrap_or_default()
                };
                let name_str = entry.file_name().to_string_lossy().to_string();
                let name_str = if name_str.is_empty() {
                    path_str.clone()
                } else {
                    name_str
                };

                let modified = meta
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs())
                    .unwrap_or(0);

                batch.push(Entry {
                    path: path_str,
                    parent: parent_str,
                    name: name_str,
                    size: if meta.is_file() { meta.len() } else { 0 },
                    count: 0,
                    dir: is_dir,
                    modified,
                    category: categorize_path(entry_path, is_dir),
                    error: None,
                });

                if batch.len() >= 1024 || last_send.elapsed() >= Duration::from_millis(140) {
                    let _ = tx.send(ScanMsg::Batch(std::mem::take(&mut batch)));
                    let _ = tx.send(ScanMsg::Progress {
                        current_dir: current_dir.clone(),
                        skipped,
                        main_reason: top_reason(&reasons),
                    });
                    ctx.request_repaint();
                    last_send = Instant::now();
                }
            }
        }

        if !batch.is_empty() {
            let _ = tx.send(ScanMsg::Batch(batch));
        }
        let _ = tx.send(ScanMsg::Done {
            cancelled: cancel.load(Ordering::Relaxed),
            skipped,
            main_reason: top_reason(&reasons),
        });
        ctx.request_repaint();
    });
    rx
}

fn matches_glob(pattern: &str, text: &str) -> bool {
    let p = pattern.trim().to_lowercase();
    if p.is_empty() {
        return false;
    }
    if let Some(suffix) = p.strip_prefix('*') {
        text.ends_with(suffix)
    } else if let Some(prefix) = p.strip_suffix('*') {
        text.starts_with(prefix)
    } else {
        text == p
    }
}
