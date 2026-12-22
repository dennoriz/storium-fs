use crate::model::Entry;
use eframe::egui::Color32;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SafetyLevel {
    Safe,
    Caution,
    Risky,
    System,
    Inspect,
}

impl SafetyLevel {
    pub fn badge(&self) -> &'static str {
        self.badge_lang("en")
    }

    pub fn badge_lang(&self, lang: &str) -> &'static str {
        if lang == "id_gaul" {
            match self {
                SafetyLevel::Safe => "AMAN",
                SafetyLevel::Caution => "HATI-HATI",
                SafetyLevel::Risky => "RISKAN",
                SafetyLevel::System => "SISTEM",
                SafetyLevel::Inspect => "CEK DULU",
            }
        } else {
            match self {
                SafetyLevel::Safe => "SAFE",
                SafetyLevel::Caution => "CAUTION",
                SafetyLevel::Risky => "RISKY",
                SafetyLevel::System => "SYSTEM",
                SafetyLevel::Inspect => "INSPECT",
            }
        }
    }

    pub fn color(&self) -> Color32 {
        match self {
            SafetyLevel::Safe => Color32::from_rgb(56, 148, 129),
            SafetyLevel::Caution => Color32::from_rgb(198, 152, 92),
            SafetyLevel::Risky => Color32::from_rgb(196, 114, 78),
            SafetyLevel::System => Color32::from_rgb(212, 82, 78),
            SafetyLevel::Inspect => Color32::from_rgb(132, 142, 152),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CleanupCategory {
    TempCache,
    DevBuild,
    CrashLogs,
    Archives,
}

impl CleanupCategory {
    pub const ALL: [CleanupCategory; 4] = [
        CleanupCategory::TempCache,
        CleanupCategory::DevBuild,
        CleanupCategory::CrashLogs,
        CleanupCategory::Archives,
    ];

    pub fn title(&self) -> &'static str {
        self.title_lang("en")
    }

    pub fn title_lang(&self, lang: &str) -> &'static str {
        if lang == "id_gaul" {
            match self {
                CleanupCategory::TempCache => "Sampah & Cache",
                CleanupCategory::DevBuild => "Sisa Build / Dev",
                CleanupCategory::CrashLogs => "Crash Dump & Log",
                CleanupCategory::Archives => "Arsip & Installer",
            }
        } else {
            match self {
                CleanupCategory::TempCache => "Temp & Cache",
                CleanupCategory::DevBuild => "Dev / Build Artifacts",
                CleanupCategory::CrashLogs => "Crash Dumps & Logs",
                CleanupCategory::Archives => "Archives & Installers",
            }
        }
    }

    pub fn safety(&self) -> SafetyLevel {
        match self {
            CleanupCategory::TempCache | CleanupCategory::CrashLogs => SafetyLevel::Safe,
            CleanupCategory::DevBuild | CleanupCategory::Archives => SafetyLevel::Caution,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SafetyInfo {
    pub level: SafetyLevel,
    pub reason: String,
}

#[derive(Deserialize)]
struct RawRule {
    level: String,
    #[serde(default)]
    category: Option<String>,
    match_type: String,
    pattern: String,
    #[serde(default)]
    extra: Option<String>,
    reason: String,
}

struct CompiledRule {
    level: SafetyLevel,
    category: Option<CleanupCategory>,
    match_type: MatchType,
    pattern: String,
    extra: Option<String>,
    reason: String,
}

enum MatchType {
    NameEq,
    PathContains,
    Ext,
}

fn parse_rules(json_str: &str) -> Vec<CompiledRule> {
    let Ok(raws) = serde_json::from_str::<Vec<RawRule>>(json_str) else {
        return Vec::new();
    };
    raws.into_iter()
        .filter_map(|r| {
            let level = match r.level.as_str() {
                "system" => SafetyLevel::System,
                "safe" => SafetyLevel::Safe,
                "caution" => SafetyLevel::Caution,
                "risky" => SafetyLevel::Risky,
                _ => SafetyLevel::Inspect,
            };
            let category = r.category.as_deref().and_then(|c| match c {
                "temp_cache" => Some(CleanupCategory::TempCache),
                "dev_build" => Some(CleanupCategory::DevBuild),
                "crash_logs" => Some(CleanupCategory::CrashLogs),
                "archives" => Some(CleanupCategory::Archives),
                _ => None,
            });
            let match_type = match r.match_type.as_str() {
                "name_eq" => MatchType::NameEq,
                "path_contains" => MatchType::PathContains,
                "ext" => MatchType::Ext,
                _ => return None,
            };
            Some(CompiledRule {
                level,
                category,
                match_type,
                pattern: r.pattern.to_lowercase(),
                extra: r.extra.map(|e| e.to_lowercase()),
                reason: r.reason,
            })
        })
        .collect()
}

fn rules() -> &'static [CompiledRule] {
    static RULES: OnceLock<Vec<CompiledRule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let mut all = parse_rules(include_str!("../assets/safety_rules.json"));
        // Optional user-supplied external overrides at %LOCALAPPDATA%\Storium\safety_rules.json
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            let custom_path = PathBuf::from(local).join("Storium").join("safety_rules.json");
            if let Ok(custom_json) = std::fs::read_to_string(custom_path) {
                let mut custom_rules = parse_rules(&custom_json);
                custom_rules.extend(all);
                all = custom_rules;
            }
        }
        all
    })
}

fn rule_matches(rule: &CompiledRule, p: &str, name: &str, is_dir: bool) -> bool {
    let base_ok = match rule.match_type {
        MatchType::NameEq => name == rule.pattern,
        MatchType::PathContains => p.contains(&rule.pattern),
        MatchType::Ext => !is_dir && name.ends_with(&rule.pattern),
    };
    if !base_ok {
        return false;
    }
    if let Some(extra) = &rule.extra {
        p.contains(extra)
    } else {
        true
    }
}

pub fn evaluate_safety(entry: &Entry) -> SafetyInfo {
    evaluate_safety_lang(entry, "en")
}

pub fn evaluate_safety_lang(entry: &Entry, lang: &str) -> SafetyInfo {
    let p = entry.path.to_lowercase();
    let name = entry.name.to_lowercase();

    for rule in rules() {
        if rule_matches(rule, &p, &name, entry.dir) {
            return SafetyInfo {
                level: rule.level,
                reason: rule.reason.clone(),
            };
        }
    }

    if !entry.dir
        && entry.size >= 10 * 1024 * 1024
        && (name.ends_with(".iso")
            || name.ends_with(".msi")
            || name.ends_with(".zip")
            || name.ends_with(".7z")
            || name.ends_with(".rar")
            || (p.contains("\\downloads\\") && name.ends_with(".exe")))
    {
        return SafetyInfo {
            level: SafetyLevel::Caution,
            reason: if lang == "id_gaul" {
                "File installer atau arsip; pastiin udah gak dipake sebelum dihapus.".to_string()
            } else {
                "Installer or archive; verify you no longer need it before deleting.".to_string()
            },
        };
    }

    SafetyInfo {
        level: SafetyLevel::Inspect,
        reason: if lang == "id_gaul" {
            "Cek dulu isinya sebelum dihapus ya.".to_string()
        } else {
            "Inspect contents before deleting.".to_string()
        },
    }
}

pub fn classify_cleanup_file(entry: &Entry) -> Option<CleanupCategory> {
    if entry.dir {
        return None;
    }
    let p = entry.path.to_lowercase();
    let name = entry.name.to_lowercase();

    for rule in rules() {
        if rule_matches(rule, &p, &name, false) {
            if rule.level == SafetyLevel::System {
                return None;
            }
            if let Some(cat) = rule.category {
                return Some(cat);
            }
        }
    }

    if entry.size >= 10 * 1024 * 1024
        && (name.ends_with(".iso")
            || name.ends_with(".msi")
            || name.ends_with(".zip")
            || name.ends_with(".7z")
            || name.ends_with(".rar")
            || (p.contains("\\downloads\\") && name.ends_with(".exe")))
    {
        return Some(CleanupCategory::Archives);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(path: &str, name: &str, size: u64, dir: bool) -> Entry {
        Entry {
            path: path.into(),
            parent: "".into(),
            name: name.into(),
            size,
            count: 0,
            dir,
            modified: 0,
            category: "".into(),
            error: None,
        }
    }

    #[test]
    fn rulebook_classifies_delivery_opt_system_and_dev() {
        let do_cache = mk(
            "C:\\Windows\\ServiceProfiles\\NetworkService\\AppData\\Local\\Microsoft\\Windows\\DeliveryOptimization\\Cache\\abc\\content.bin",
            "content.bin",
            800_000_000,
            false,
        );
        assert_eq!(evaluate_safety(&do_cache).level, SafetyLevel::Safe);
        assert_eq!(classify_cleanup_file(&do_cache), Some(CleanupCategory::TempCache));

        let sys = mk("C:\\Windows\\System32\\kernel32.dll", "kernel32.dll", 1_000_000, false);
        assert_eq!(evaluate_safety(&sys).level, SafetyLevel::System);
        assert_eq!(classify_cleanup_file(&sys), None);

        let nm = mk("C:\\proj\\node_modules\\pkg\\index.js", "index.js", 5000, false);
        assert_eq!(evaluate_safety(&nm).level, SafetyLevel::Caution);
        assert_eq!(classify_cleanup_file(&nm), Some(CleanupCategory::DevBuild));
    }
}
