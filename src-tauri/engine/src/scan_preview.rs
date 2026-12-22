use crate::db::{normalize_root_path, IndexDb};
use crate::extractor::{
    check_file_support, is_drive_root, is_excluded_path, is_system_excluded_rel,
    should_skip_system_dirs, FileSupportCheck,
};
use crate::indexer::meta_mtime_ms;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use walkdir::WalkDir;

const MAX_SAMPLES: usize = 100;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanPreviewProgress {
    pub root: String,
    pub scanned: usize,
    pub total_roots: usize,
    pub current_file: String,
    pub running: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct SkipReasonCount {
    pub reason: String,
    pub count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct RootPreviewSummary {
    pub root: String,
    pub scanned: usize,
    pub new_count: usize,
    pub modified_count: usize,
    pub unchanged_count: usize,
    pub deleted_count: usize,
    pub skipped_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ScanPreviewReport {
    pub total_roots: usize,
    pub total_seen: usize,
    pub new_count: usize,
    pub modified_count: usize,
    pub unchanged_count: usize,
    pub deleted_count: usize,
    pub skipped_count: usize,
    pub new_bytes: u64,
    pub sample_new: Vec<String>,
    pub sample_modified: Vec<String>,
    pub sample_deleted: Vec<String>,
    pub skip_reasons: Vec<SkipReasonCount>,
    pub roots: Vec<RootPreviewSummary>,
    pub duration_ms: u64,
    pub cancelled: bool,
}

fn push_sample(samples: &mut Vec<String>, value: String) {
    if samples.len() < MAX_SAMPLES {
        samples.push(value);
    }
}

fn record_skip(
    report: &mut ScanPreviewReport,
    summary: &mut RootPreviewSummary,
    skip_map: &mut HashMap<String, usize>,
    reason: String,
) {
    summary.skipped_count += 1;
    report.skipped_count += 1;
    *skip_map.entry(reason).or_insert(0) += 1;
}

/// İndeksleme yapmadan, mevcut ayarlara göre hangi dosyaların yeni/değişmiş/atanacağını hesaplar.
pub fn preview_index_scan(
    db: &Arc<IndexDb>,
    target_root: Option<&str>,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(ScanPreviewProgress),
) -> Result<ScanPreviewReport, String> {
    let started = Instant::now();
    let settings = db.get_settings()?;
    let max_bytes = settings.max_file_size_mb.max(1) * 1024 * 1024;

    let roots: Vec<String> = db
        .list_roots()?
        .into_iter()
        .filter(|r| r.enabled)
        .filter(|r| match target_root {
            Some(t) => r.path.eq_ignore_ascii_case(&normalize_root_path(t)),
            None => true,
        })
        .map(|r| r.path)
        .collect();

    let total_roots = roots.len();
    let mut report = ScanPreviewReport {
        total_roots,
        ..Default::default()
    };

    on_progress(ScanPreviewProgress {
        root: String::new(),
        scanned: 0,
        total_roots,
        current_file: String::new(),
        running: true,
        message: if total_roots == 0 {
            "Önizlenecek etkin klasör yok".to_string()
        } else {
            format!("{total_roots} kök için tarama önizlemesi hazırlanıyor...")
        },
    });

    if roots.is_empty() {
        report.duration_ms = started.elapsed().as_millis() as u64;
        on_progress(ScanPreviewProgress {
            root: String::new(),
            scanned: 0,
            total_roots,
            current_file: String::new(),
            running: false,
            message: "Önizlenecek etkin klasör yok".to_string(),
        });
        return Ok(report);
    }

    let mut skip_map: HashMap<String, usize> = HashMap::new();
    let mut last_emit = Instant::now();

    for root_path in &roots {
        if cancel.load(Ordering::Relaxed) {
            report.cancelled = true;
            break;
        }
        let root = Path::new(root_path);
        if !root.exists() {
            continue;
        }

        let existing = db.snapshot_root_files(root_path)?;
        let existing_audit = db.snapshot_root_audit(root_path)?;
        let mut seen: HashSet<String> = HashSet::new();
        let skip_system_for_root = should_skip_system_dirs(&settings) && is_drive_root(root);
        let mut summary = RootPreviewSummary {
            root: root_path.clone(),
            ..Default::default()
        };

        let walker = WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|entry| {
                if entry.depth() == 0 {
                    return true;
                }
                let rel = entry.path().strip_prefix(root).unwrap_or(entry.path());
                if skip_system_for_root && is_system_excluded_rel(rel) {
                    return false;
                }
                !is_excluded_path(rel, &settings)
            });

        for entry in walker.flatten() {
            if cancel.load(Ordering::Relaxed) {
                report.cancelled = true;
                break;
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let p = entry.path();
            let rel = p.strip_prefix(root).unwrap_or(p);
            if skip_system_for_root && is_system_excluded_rel(rel) {
                continue;
            }
            let full = p.to_string_lossy().to_string();
            let key = full.to_lowercase();
            seen.insert(key.clone());
            summary.scanned += 1;
            report.total_seen += 1;

            let meta = match entry.metadata() {
                Ok(m) => m,
                Err(e) => {
                    record_skip(
                        &mut report,
                        &mut summary,
                        &mut skip_map,
                        format!("Dosya bilgisi okunamadı: {e}"),
                    );
                    continue;
                }
            };
            let size = meta.len();
            let last_modify = meta_mtime_ms(&meta);

            if is_excluded_path(rel, &settings) {
                record_skip(
                    &mut report,
                    &mut summary,
                    &mut skip_map,
                    "Hariç tutulan klasör/yol kuralı".to_string(),
                );
                continue;
            }
            let (_, _category) = match check_file_support(p, &settings) {
                FileSupportCheck::Supported { ext, category } => (ext, category),
                FileSupportCheck::Unsupported { reason, .. } => {
                    record_skip(&mut report, &mut summary, &mut skip_map, reason);
                    continue;
                }
            };
            if size == 0 {
                record_skip(
                    &mut report,
                    &mut summary,
                    &mut skip_map,
                    "Boş dosya (0 B)".to_string(),
                );
                continue;
            }
            if size > max_bytes {
                record_skip(
                    &mut report,
                    &mut summary,
                    &mut skip_map,
                    format!(
                        "Maksimum boyut sınırını aşıyor (>{} MB)",
                        settings.max_file_size_mb
                    ),
                );
                continue;
            }

            if let Some(prev) = existing.get(&key) {
                if prev.last_modify == last_modify && prev.size == size {
                    summary.unchanged_count += 1;
                    report.unchanged_count += 1;
                } else {
                    summary.modified_count += 1;
                    report.modified_count += 1;
                    report.new_bytes += size;
                    push_sample(&mut report.sample_modified, full.clone());
                }
            } else if let Some(audit) = existing_audit.get(&key) {
                if audit.last_modify == last_modify
                    && audit.size == size
                    && audit.status != "indexed"
                {
                    record_skip(
                        &mut report,
                        &mut summary,
                        &mut skip_map,
                        audit.reason.clone(),
                    );
                } else {
                    summary.new_count += 1;
                    report.new_count += 1;
                    report.new_bytes += size;
                    push_sample(&mut report.sample_new, full.clone());
                }
            } else {
                summary.new_count += 1;
                report.new_count += 1;
                report.new_bytes += size;
                push_sample(&mut report.sample_new, full.clone());
            }

            if last_emit.elapsed() >= Duration::from_millis(120) {
                last_emit = Instant::now();
                on_progress(ScanPreviewProgress {
                    root: root_path.clone(),
                    scanned: report.total_seen,
                    total_roots,
                    current_file: full,
                    running: true,
                    message: format!(
                        "Taranacaklar inceleniyor: {} dosya ({} yeni, {} değişmiş)",
                        report.total_seen, report.new_count, report.modified_count
                    ),
                });
            }
        }

        for key in existing.keys() {
            if !seen.contains(key) {
                summary.deleted_count += 1;
                report.deleted_count += 1;
                push_sample(&mut report.sample_deleted, key.clone());
            }
        }
        report.roots.push(summary);
    }

    report.skip_reasons = skip_map
        .into_iter()
        .map(|(reason, count)| SkipReasonCount { reason, count })
        .collect();
    report
        .skip_reasons
        .sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.reason.cmp(&b.reason)));
    report.duration_ms = started.elapsed().as_millis() as u64;

    let message = if report.cancelled {
        format!(
            "Tarama önizlemesi iptal edildi ({} dosya incelendi)",
            report.total_seen
        )
    } else {
        format!(
            "Önizleme tamamlandı: {} yeni, {} değişmiş, {} silinmiş",
            report.new_count, report.modified_count, report.deleted_count
        )
    };
    on_progress(ScanPreviewProgress {
        root: String::new(),
        scanned: report.total_seen,
        total_roots,
        current_file: String::new(),
        running: false,
        message,
    });

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{FileUpsert, IndexDb};
    use std::time::UNIX_EPOCH;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("mimoscan_preview_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn preview_classifies_new_modified_unchanged_deleted_and_skipped() {
        let root = temp_dir("basic");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("new.txt"), "yeni dosya").unwrap();
        std::fs::write(root.join("changed.txt"), "guncel icerik").unwrap();
        std::fs::write(root.join("same.txt"), "ayni icerik").unwrap();
        std::fs::write(root.join("sub").join("removed.txt"), "silinecek").unwrap();
        std::fs::write(root.join("empty.txt"), "").unwrap();
        std::fs::write(root.join("image.bin"), [0u8, 1, 2]).unwrap();

        let mut db_path = std::env::temp_dir();
        db_path.push(format!("mimoscan_preview_db_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&db_path);
        let db = Arc::new(IndexDb::open(db_path.clone()).unwrap());
        let root_str = root.to_string_lossy().to_string();
        db.add_root(&root_str).unwrap();
        db.upsert_batch(&[
            FileUpsert {
                path: root.join("changed.txt").to_string_lossy().to_string(),
                name: "changed.txt".into(),
                dir: root_str.clone(),
                ext: "txt".into(),
                category: "text".into(),
                size: 1,
                last_modify: 1,
                created_at: 1,
                line_count: 1,
                encoding: "UTF-8".into(),
                text: "eski".into(),
            },
            FileUpsert {
                path: root.join("same.txt").to_string_lossy().to_string(),
                name: "same.txt".into(),
                dir: root_str.clone(),
                ext: "txt".into(),
                category: "text".into(),
                size: 11,
                last_modify: std::fs::metadata(root.join("same.txt"))
                    .unwrap()
                    .modified()
                    .unwrap()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64,
                created_at: 1,
                line_count: 1,
                encoding: "UTF-8".into(),
                text: "ayni icerik".into(),
            },
            FileUpsert {
                path: root
                    .join("sub")
                    .join("removed.txt")
                    .to_string_lossy()
                    .to_string(),
                name: "removed.txt".into(),
                dir: root.join("sub").to_string_lossy().to_string(),
                ext: "txt".into(),
                category: "text".into(),
                size: 9,
                last_modify: 1,
                created_at: 1,
                line_count: 1,
                encoding: "UTF-8".into(),
                text: "silinecek".into(),
            },
        ])
        .unwrap();
        // Diskten silinmiş ama indekste kayıtlı dosyayı simüle et
        std::fs::remove_file(root.join("sub").join("removed.txt")).unwrap();

        let cancel = AtomicBool::new(false);
        let report = preview_index_scan(&db, None, &cancel, &|_| {}).unwrap();
        assert!(!report.cancelled);
        assert_eq!(report.new_count, 1, "new.txt");
        assert_eq!(report.modified_count, 1, "changed.txt");
        assert_eq!(report.unchanged_count, 1, "same.txt");
        assert_eq!(report.deleted_count, 1, "removed.txt");
        assert_eq!(report.skipped_count, 2, "empty.txt + image.bin");
        assert!(report.sample_new.iter().any(|p| p.ends_with("new.txt")));
        assert!(report
            .sample_deleted
            .iter()
            .any(|p| p.ends_with("removed.txt")));

        let cancel2 = AtomicBool::new(true);
        let cancelled_report = preview_index_scan(&db, None, &cancel2, &|_| {}).unwrap();
        assert!(cancelled_report.cancelled);

        drop(db);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_dir_all(&root);
    }
}
