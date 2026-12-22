use super::*;
use rusqlite::backup::Backup;
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityReport {
    pub ok: bool,
    pub messages: Vec<String>,
    pub db_bytes: u64,
    pub indexed_files: i64,
    pub fts_files: i64,
    pub raw_files: i64,
    pub missing_fts: i64,
    pub missing_raw: i64,
    pub orphan_fts: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OptimizeResult {
    pub before_bytes: u64,
    pub after_bytes: u64,
    pub freed_bytes: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupResult {
    pub path: String,
    pub bytes: u64,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    pub valid: bool,
    pub file_bytes: u64,
    pub indexed_files: i64,
    pub root_count: i64,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreResult {
    pub restored_files: i64,
    pub restored_roots: i64,
    pub safety_backup_path: Option<String>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearResult {
    pub cleared_files: i64,
    pub safety_backup_path: Option<String>,
}

/// Bir yedek .db dosyasının MimoScan indeksi olarak kullanılabilir olup olmadığını doğrular.
pub fn validate_backup_file(path: &Path) -> Result<BackupInfo, String> {
    if !path.exists() {
        return Err(format!("Yedek dosyası bulunamadı: {}", path.display()));
    }
    let bytes = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if bytes == 0 {
        return Err("Yedek dosyası boş (0 B).".to_string());
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .map_err(|e| format!("Yedek dosyası açılamadı: {e}"))?;
    let _ = conn.busy_timeout(Duration::from_secs(5));

    let checks: Vec<String> = {
        let mut stmt = conn
            .prepare("PRAGMA integrity_check")
            .map_err(|e| format!("SQLite dosyası değil veya bozuk: {e}"))?;
        let rows = stmt
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        rows.filter_map(Result::ok).collect()
    };
    if !(checks.len() == 1 && checks[0].eq_ignore_ascii_case("ok")) {
        let detail = checks.join("; ");
        return Ok(BackupInfo {
            valid: false,
            file_bytes: bytes,
            indexed_files: 0,
            root_count: 0,
            message: format!("Yedeğin bütünlük kontrolü başarısız: {detail}"),
        });
    }

    for table in ["files", "files_dic", "files_raw", "index_roots", "settings"] {
        let exists: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type IN ('table','view') AND name = ?1",
                params![table],
                |r| r.get(0),
            )
            .unwrap_or(0);
        if exists == 0 {
            return Ok(BackupInfo {
                valid: false,
                file_bytes: bytes,
                indexed_files: 0,
                root_count: 0,
                message: format!("Bu dosya MimoScan indeksi değil (eksik tablo: {table})."),
            });
        }
    }

    let indexed_files: i64 = conn
        .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
        .unwrap_or(0);
    let root_count: i64 = conn
        .query_row("SELECT COUNT(*) FROM index_roots", [], |r| r.get(0))
        .unwrap_or(0);

    Ok(BackupInfo {
        valid: true,
        file_bytes: bytes,
        indexed_files,
        root_count,
        message: "Yedek geçerli.".to_string(),
    })
}

impl IndexDb {
    fn total_db_bytes(&self) -> u64 {
        let mut total = std::fs::metadata(&self.db_path)
            .map(|m| m.len())
            .unwrap_or(0);
        let Some(name) = self
            .db_path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
        else {
            return total;
        };
        for suffix in ["-wal", "-shm"] {
            let side = self.db_path.with_file_name(format!("{name}{suffix}"));
            total += std::fs::metadata(side).map(|m| m.len()).unwrap_or(0);
        }
        total
    }

    /// SQLite bütünlük kontrolü + FTS5 kontrolü + tablo tutarlılık sayımları.
    pub fn check_integrity(&self) -> Result<IntegrityReport, String> {
        let mut messages: Vec<String> = Vec::new();
        let mut ok = true;

        let conn = self.conn.lock().map_err(|e| e.to_string())?;

        // 1) SQLite integrity_check
        let checks: Vec<String> = {
            let mut stmt = conn
                .prepare("PRAGMA integrity_check")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        if !(checks.len() == 1 && checks[0].eq_ignore_ascii_case("ok")) {
            ok = false;
            for m in checks {
                if !m.eq_ignore_ascii_case("ok") {
                    messages.push(format!("SQLite integrity_check: {m}"));
                }
            }
        }

        // 2) FTS5 iç bütünlük kontrolü
        if let Err(e) = conn.execute(
            "INSERT INTO files_dic(files_dic) VALUES('integrity-check')",
            [],
        ) {
            ok = false;
            messages.push(format!("FTS5 integrity-check: {e}"));
        }

        let count_sql =
            |sql: &str| -> i64 { conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap_or(0) };

        let indexed_files = count_sql("SELECT COUNT(*) FROM files");
        let fts_files = count_sql("SELECT COUNT(*) FROM files_dic");
        let raw_files = count_sql("SELECT COUNT(*) FROM files_raw");
        let missing_fts = count_sql(
            "SELECT COUNT(*) FROM files f
             WHERE NOT EXISTS (SELECT 1 FROM files_dic d WHERE d.rowid = f.fid)",
        );
        let missing_raw = count_sql(
            "SELECT COUNT(*) FROM files f
             WHERE NOT EXISTS (SELECT 1 FROM files_raw r WHERE r.fid = f.fid)",
        );
        let orphan_fts = count_sql(
            "SELECT COUNT(*) FROM files_dic d
             WHERE NOT EXISTS (SELECT 1 FROM files f WHERE f.fid = d.rowid)",
        );

        if missing_fts > 0 {
            ok = false;
            messages.push(format!("files_dic içinde eksik kayıt: {missing_fts} dosya"));
        }
        if missing_raw > 0 {
            ok = false;
            messages.push(format!("files_raw içinde eksik kayıt: {missing_raw} dosya"));
        }
        if orphan_fts > 0 {
            ok = false;
            messages.push(format!(
                "files tablosunda karşılığı olmayan FTS kaydı: {orphan_fts}"
            ));
        }

        drop(conn);
        let db_bytes = self.get_db_file_size().max(0) as u64;

        Ok(IntegrityReport {
            ok,
            messages,
            db_bytes,
            indexed_files,
            fts_files,
            raw_files,
            missing_fts,
            missing_raw,
            orphan_fts,
        })
    }

    /// FTS5 segmentlerini birleştirir, istatistikleri günceller ve VACUUM ile dosyayı sıkıştırır.
    pub fn optimize_index(&self) -> Result<OptimizeResult, String> {
        let started = Instant::now();
        let before_bytes = self.total_db_bytes();
        {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
            conn.execute("INSERT INTO files_dic(files_dic) VALUES('optimize')", [])
                .map_err(|e| format!("FTS5 optimize başarısız: {e}"))?;
            conn.execute_batch("PRAGMA optimize; VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")
                .map_err(|e| format!("VACUUM/optimize başarısız: {e}"))?;
        }
        let after_bytes = self.total_db_bytes();
        Ok(OptimizeResult {
            before_bytes,
            after_bytes,
            freed_bytes: before_bytes.saturating_sub(after_bytes),
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// Tutarlı bir SQLite yedeğini hedef dosyaya oluşturur (VACUUM INTO).
    pub fn backup_to(&self, dest: &Path) -> Result<BackupResult, String> {
        let started = Instant::now();
        let dest_lower = dest.to_string_lossy().to_lowercase();
        let live_lower = self.db_path.to_string_lossy().to_lowercase();
        if dest_lower == live_lower {
            return Err("Yedek hedefi aktif veritabanı dosyası olamaz.".to_string());
        }
        if let Some(parent) = dest.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| format!("Yedek klasörü oluşturulamadı: {e}"))?;
            }
        }
        if dest.exists() {
            std::fs::remove_file(dest)
                .map_err(|e| format!("Eski yedek dosyası silinemedi: {e}"))?;
        }
        let dest_str = dest.to_string_lossy().to_string();
        {
            let conn = self.conn.lock().map_err(|e| e.to_string())?;
            conn.execute("VACUUM INTO ?1", params![dest_str])
                .map_err(|e| format!("Yedek oluşturulamadı: {e}"))?;
        }
        let bytes = std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0);
        Ok(BackupResult {
            path: dest_str,
            bytes,
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }

    fn safety_backup_path(&self, label: &str) -> Option<PathBuf> {
        let dir = self.db_path.parent()?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        Some(dir.join(format!("auto-backup-{label}-{stamp}.db")))
    }

    /// Geçerli bir yedekten canlı indeksi geri yükler. Önce mevcut indeksin güvenlik yedeğini alır.
    pub fn restore_from_backup(&self, backup: &Path) -> Result<RestoreResult, String> {
        let started = Instant::now();
        let info = validate_backup_file(backup)?;
        if !info.valid {
            return Err(info.message);
        }

        let safety_path = self.safety_backup_path("before-restore");
        let safety_str = match &safety_path {
            Some(p) => {
                self.backup_to(p)?;
                Some(p.to_string_lossy().to_string())
            }
            None => None,
        };

        let src = Connection::open_with_flags(
            backup,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| format!("Yedek dosyası açılamadı: {e}"))?;
        {
            let mut dst = self.conn.lock().map_err(|e| e.to_string())?;
            {
                let backup_api = Backup::new(&src, &mut dst)
                    .map_err(|e| format!("Geri yükleme başlatılamadı: {e}"))?;
                backup_api
                    .run_to_completion(256, Duration::from_millis(0), None)
                    .map_err(|e| format!("Geri yükleme tamamlanamadı: {e}"))?;
            }
            let _ = dst.execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA synchronous = NORMAL;
                 PRAGMA temp_store = MEMORY;
                 PRAGMA foreign_keys = ON;",
            );
            Self::run_migrations(&mut dst)?;
        }
        self.checkpoint_wal();
        let (restored_files, _, restored_roots) = self.get_stats()?;
        Ok(RestoreResult {
            restored_files,
            restored_roots,
            safety_backup_path: safety_str,
            duration_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// İndekslenmiş tüm dosya/veri kayıtlarını temizler; kökler ve ayarlar korunur.
    pub fn clear_indexed_data(&self) -> Result<ClearResult, String> {
        let safety_path = self.safety_backup_path("before-rebuild");
        let safety_str = match &safety_path {
            Some(p) => match self.backup_to(p) {
                Ok(_) => Some(p.to_string_lossy().to_string()),
                Err(_) => None,
            },
            None => None,
        };
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let cleared: i64 = tx
            .query_row("SELECT COUNT(*) FROM files", [], |r| r.get(0))
            .unwrap_or(0);
        tx.execute_batch(
            "DELETE FROM files_dic;
             DELETE FROM files_raw;
             DELETE FROM files;
             DELETE FROM file_audit;
             DELETE FROM sqlite_sequence WHERE name = 'files';",
        )
        .map_err(|e| format!("İndeks temizlenemedi: {e}"))?;
        tx.commit().map_err(|e| e.to_string())?;
        let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
        Ok(ClearResult {
            cleared_files: cleared,
            safety_backup_path: safety_str,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_path(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("mimoscan_maint_{name}_{}.db", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    fn upsert_demo(db: &IndexDb, path: &str, text: &str) {
        db.upsert_batch(&[FileUpsert {
            path: path.into(),
            name: "demo.txt".into(),
            dir: "C:\\demo".into(),
            ext: "txt".into(),
            category: "text".into(),
            size: text.len() as u64,
            last_modify: 1_700_000_000_000,
            created_at: 1_699_000_000_000,
            line_count: 1,
            encoding: "UTF-8".into(),
            text: text.into(),
        }])
        .unwrap();
    }

    #[test]
    fn integrity_optimize_and_backup_work() {
        let db_path = temp_path("main");
        let backup_path = temp_path("backup");
        let db = IndexDb::open(db_path.clone()).unwrap();
        upsert_demo(&db, "C:\\demo\\a.txt", "merhaba dunya benzersizkelime");
        upsert_demo(&db, "C:\\demo\\b.txt", "ikinci dosya icerigi");

        let report = db.check_integrity().unwrap();
        assert!(report.ok, "integrity messages: {:?}", report.messages);
        assert_eq!(report.indexed_files, 2);
        assert_eq!(report.fts_files, 2);
        assert_eq!(report.raw_files, 2);
        assert_eq!(report.missing_fts, 0);
        assert_eq!(report.missing_raw, 0);
        assert_eq!(report.orphan_fts, 0);

        let opt = db.optimize_index().unwrap();
        assert!(opt.after_bytes > 0);
        assert!(opt.after_bytes <= opt.before_bytes);

        let backup = db.backup_to(&backup_path).unwrap();
        assert!(backup.bytes > 0);
        assert!(backup_path.exists());

        // Yedek gerçekten açılabilir ve veriyi içeriyor olmalı
        let restored = IndexDb::open(backup_path.clone()).unwrap();
        let res = restored
            .search(&SearchRequest {
                query: "benzersizkelime".into(),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(res.total_hits, 1);

        // Aktif DB'nin üzerine yedek alınması engellenmeli
        assert!(db.backup_to(&db_path).is_err());

        drop(restored);
        drop(db);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&backup_path);
    }

    #[test]
    fn restore_and_clear_roundtrip_preserves_roots_and_backup_state() {
        let db_path = temp_path("restore_main");
        let backup_path = temp_path("restore_backup");
        let db = IndexDb::open(db_path.clone()).unwrap();
        db.add_root("C:\\demo").unwrap();
        upsert_demo(&db, "C:\\demo\\a.txt", "ilk surum benzersizbir");

        let info = validate_backup_file(&backup_path);
        assert!(info.is_err(), "olmayan yedek hata vermeli");

        let backup = db.backup_to(&backup_path).unwrap();
        assert!(backup.bytes > 0);
        let vinfo = validate_backup_file(&backup_path).unwrap();
        assert!(vinfo.valid);
        assert_eq!(vinfo.indexed_files, 1);
        assert_eq!(vinfo.root_count, 1);

        // Yedek alındıktan sonra veriyi değiştir ve indeksi temizle
        upsert_demo(&db, "C:\\demo\\b.txt", "ikinci surum benzersiziki");
        let clear = db.clear_indexed_data().unwrap();
        assert_eq!(clear.cleared_files, 2);
        assert_eq!(db.get_stats().unwrap().0, 0);
        assert_eq!(db.list_roots().unwrap().len(), 1, "kökler korunmalı");

        // Yedekten geri yükle: yalnızca ilk dosya geri gelmeli
        let restored = db.restore_from_backup(&backup_path).unwrap();
        assert_eq!(restored.restored_files, 1);
        assert_eq!(restored.restored_roots, 1);
        assert!(restored.safety_backup_path.is_some());

        let hit_old = db
            .search(&SearchRequest {
                query: "benzersizbir".into(),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hit_old.total_hits, 1);
        let hit_new = db
            .search(&SearchRequest {
                query: "benzersiziki".into(),
                limit: 10,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(hit_new.total_hits, 0);

        // Geçersiz (indeks olmayan) dosya reddedilmeli
        let junk_path = temp_path("junk");
        std::fs::write(&junk_path, b"bu bir veritabani degil").unwrap();
        let junk_validate = validate_backup_file(&junk_path);
        assert!(junk_validate.is_err() || !junk_validate.unwrap().valid);
        assert!(db.restore_from_backup(&junk_path).is_err());

        drop(db);
        let _ = std::fs::remove_file(&db_path);
        let _ = std::fs::remove_file(&backup_path);
        let _ = std::fs::remove_file(&junk_path);
    }
}
