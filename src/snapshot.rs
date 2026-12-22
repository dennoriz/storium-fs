use crate::model::{DiffKind, DiffRow, Entry, LogSummary, Snapshot};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;

pub fn snapshot_file(root: &str) -> PathBuf {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    root.trim_end_matches(['\\', '/']).to_lowercase().hash(&mut h);
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    base.join("Storium")
        .join("snapshots")
        .join(format!("{:016x}.json", h.finish()))
}

pub fn load_snapshot(root: &str) -> Option<Snapshot> {
    let path = snapshot_file(root);
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

pub fn save_snapshot_atomic(snapshot: &Snapshot) -> Result<(), String> {
    let dest = snapshot_file(&snapshot.root);
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Create snapshot dir failed: {}", e))?;
    }
    let tmp = dest.with_extension("json.tmp");
    let data = serde_json::to_vec(snapshot).map_err(|e| format!("Serialize snapshot failed: {}", e))?;
    std::fs::write(&tmp, data).map_err(|e| format!("Write temp snapshot failed: {}", e))?;
    std::fs::rename(&tmp, &dest).map_err(|e| format!("Replace snapshot failed: {}", e))?;
    Ok(())
}

pub fn compute_log(
    current: &HashMap<String, Entry>,
    previous: &Snapshot,
    current_partial: bool,
) -> LogSummary {
    let old_map: HashMap<&str, &Entry> = previous.entries.iter().map(|e| (e.path.as_str(), e)).collect();

    let mut added_bytes: u64 = 0;
    let mut removed_bytes: u64 = 0;
    let mut files_added: u64 = 0;
    let mut files_removed: u64 = 0;
    let mut rows: Vec<DiffRow> = Vec::new();

    for entry in current.values() {
        if let Some(old) = old_map.get(entry.path.as_str()) {
            let delta = entry.size as i128 - old.size as i128;
            if !entry.dir {
                if delta > 0 {
                    added_bytes = added_bytes.saturating_add(delta as u64);
                } else if delta < 0 {
                    removed_bytes = removed_bytes.saturating_add((-delta) as u64);
                }
            }
            if delta != 0 {
                let kind = if delta > 0 {
                    DiffKind::Grown
                } else {
                    DiffKind::Shrunk
                };
                rows.push(DiffRow {
                    path: entry.path.clone(),
                    name: entry.name.clone(),
                    dir: entry.dir,
                    prev_size: old.size,
                    curr_size: entry.size,
                    delta,
                    kind,
                });
            }
        } else {
            if !entry.dir {
                added_bytes = added_bytes.saturating_add(entry.size);
                files_added += 1;
            }
            if entry.size > 0 || !entry.dir {
                rows.push(DiffRow {
                    path: entry.path.clone(),
                    name: entry.name.clone(),
                    dir: entry.dir,
                    prev_size: 0,
                    curr_size: entry.size,
                    delta: entry.size as i128,
                    kind: DiffKind::Added,
                });
            }
        }
    }

    for old in &previous.entries {
        if !current.contains_key(&old.path) {
            if !old.dir {
                removed_bytes = removed_bytes.saturating_add(old.size);
                files_removed += 1;
            }
            if old.size > 0 || !old.dir {
                rows.push(DiffRow {
                    path: old.path.clone(),
                    name: old.name.clone(),
                    dir: old.dir,
                    prev_size: old.size,
                    curr_size: 0,
                    delta: -(old.size as i128),
                    kind: DiffKind::Removed,
                });
            }
        }
    }

    rows.sort_by(|a, b| b.delta.abs().cmp(&a.delta.abs()));
    rows.truncate(500);

    let net_change = added_bytes as i128 - removed_bytes as i128;

    LogSummary {
        snapshot_at: previous.at,
        snapshot_partial: previous.partial,
        current_partial,
        net_change,
        added_bytes,
        removed_bytes,
        files_added,
        files_removed,
        rows,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_file(path: &str, parent: &str, name: &str, size: u64) -> Entry {
        Entry {
            path: path.into(),
            parent: parent.into(),
            name: name.into(),
            size,
            count: 0,
            dir: false,
            modified: 1000,
            category: ".bin".into(),
            error: None,
        }
    }

    #[test]
    fn log_detects_added_removed_grown_shrunk() {
        let prev = Snapshot {
            root: "C:\\test".into(),
            at: 100,
            partial: false,
            entries: vec![
                mk_file("C:\\test\\a.bin", "C:\\test", "a.bin", 100),
                mk_file("C:\\test\\b.bin", "C:\\test", "b.bin", 200),
                mk_file("C:\\test\\c.bin", "C:\\test", "c.bin", 300),
            ],
        };
        let mut curr = HashMap::new();
        curr.insert("C:\\test\\a.bin".into(), mk_file("C:\\test\\a.bin", "C:\\test", "a.bin", 150)); // grown +50
        curr.insert("C:\\test\\b.bin".into(), mk_file("C:\\test\\b.bin", "C:\\test", "b.bin", 120)); // shrunk -80
        curr.insert("C:\\test\\d.bin".into(), mk_file("C:\\test\\d.bin", "C:\\test", "d.bin", 400)); // added +400

        let log = compute_log(&curr, &prev, false);
        assert_eq!(log.added_bytes, 450);
        assert_eq!(log.removed_bytes, 380);
        assert_eq!(log.net_change, 70);
        assert_eq!(log.rows[0].kind, DiffKind::Added);
        assert!(log.rows.iter().any(|r| r.kind == DiffKind::Removed && r.name == "c.bin"));
        assert!(log.rows.iter().any(|r| r.kind == DiffKind::Grown && r.name == "a.bin"));
        assert!(log.rows.iter().any(|r| r.kind == DiffKind::Shrunk && r.name == "b.bin"));
    }
}
