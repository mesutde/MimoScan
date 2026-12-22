use super::*;

impl IndexDb {
    pub fn list_roots(&self) -> Result<Vec<IndexRoot>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let mut stmt = conn
            .prepare("SELECT id, path, enabled, last_sync FROM index_roots ORDER BY id ASC")
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)? != 0,
                    row.get::<_, Option<i64>>(3)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut roots = Vec::new();
        for item in rows {
            let (id, path, enabled, last_sync) = item.map_err(|e| e.to_string())?;
            let prefix_like = format!("{}%", escape_like(&normalize_dir_prefix(&path)));
            let exact_path = path.trim_end_matches(['\\', '/']).to_string();
            let (file_count, total_bytes): (i64, i64) = conn
                .query_row(
                    "SELECT COUNT(*), COALESCE(SUM(size), 0) FROM files
                     WHERE path LIKE ?1 ESCAPE '^' OR dir = ?2 COLLATE NOCASE",
                    params![prefix_like, exact_path],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap_or((0, 0));

            roots.push(IndexRoot {
                id,
                path,
                enabled,
                last_sync,
                file_count,
                total_bytes,
            });
        }
        Ok(roots)
    }

    pub fn add_root(&self, path: &str) -> Result<IndexRoot, String> {
        let normalized = normalize_root_path(path);
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "INSERT INTO index_roots(path, enabled) VALUES (?1, 1)
             ON CONFLICT(path) DO UPDATE SET enabled = 1",
            params![normalized],
        )
        .map_err(|e| e.to_string())?;

        let (id, p, enabled, last_sync): (i64, String, i64, Option<i64>) = conn
        .query_row(
            "SELECT id, path, enabled, last_sync FROM index_roots WHERE path = ?1 COLLATE NOCASE",
            params![normalized],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .map_err(|e| e.to_string())?;

        Ok(IndexRoot {
            id,
            path: p,
            enabled: enabled != 0,
            last_sync,
            file_count: 0,
            total_bytes: 0,
        })
    }

    pub fn toggle_root(&self, id: i64, enabled: bool) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        conn.execute(
            "UPDATE index_roots SET enabled = ?1 WHERE id = ?2",
            params![if enabled { 1 } else { 0 }, id],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn remove_root(&self, id: i64) -> Result<usize, String> {
        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let path: Option<String> = conn
            .query_row(
                "SELECT path FROM index_roots WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())?;

        let Some(root_path) = path else {
            return Ok(0);
        };

        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let prefix_like = format!("{}%", escape_like(&normalize_dir_prefix(&root_path)));
        let exact_dir = root_path.trim_end_matches(['\\', '/']).to_string();

        // Bu kök kaldırılırken, altında kayıtlı başka bir kök varsa (iç içe kökler)
        // o kökün dosyaları ve denetim kayıtları korunmalıdır.
        let other_roots: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT path FROM index_roots WHERE id != ?1")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![id], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        let preserved_prefixes = build_preserved_prefixes(&other_roots);

        let candidate_files: Vec<(i64, String)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT fid, path FROM files
                     WHERE path LIKE ?1 ESCAPE '^' OR dir = ?2 COLLATE NOCASE",
                )
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![prefix_like, exact_dir], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                })
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };

        let mut removed = 0usize;
        for (fid, file_path) in candidate_files {
            if path_matches_any_prefix(&file_path, &preserved_prefixes) {
                continue;
            }
            tx.execute("DELETE FROM files_dic WHERE rowid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM files_raw WHERE fid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
            tx.execute("DELETE FROM files WHERE fid = ?1", params![fid])
                .map_err(|e| e.to_string())?;
            removed += 1;
        }

        let candidate_audit: Vec<String> = {
            let mut stmt = tx
                .prepare("SELECT path FROM file_audit WHERE path LIKE ?1 ESCAPE '^'")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map(params![prefix_like], |r| r.get::<_, String>(0))
                .map_err(|e| e.to_string())?;
            rows.filter_map(Result::ok).collect()
        };
        for audit_path in candidate_audit {
            if path_matches_any_prefix(&audit_path, &preserved_prefixes) {
                continue;
            }
            tx.execute(
                "DELETE FROM file_audit WHERE path = ?1",
                params![audit_path],
            )
            .map_err(|e| e.to_string())?;
        }

        tx.execute("DELETE FROM index_roots WHERE id = ?1", params![id])
            .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(removed)
    }

    /// İptal edilen toplu sürücü taraması için geri alma:
    /// Bu işlemde yeni eklenen sürücü köklerini ve bu kökler altında indekslenen
    /// dosyaları siler; ancak önceden var olan köklerin (preserved_roots) altındaki
    /// kayıtlara dokunmaz.
    pub fn rollback_added_roots(
        &self,
        added_roots: &[String],
        preserved_roots: &[String],
    ) -> Result<(usize, usize), String> {
        let added: Vec<String> = added_roots
            .iter()
            .map(|p| normalize_root_path(p))
            .filter(|p| !p.is_empty())
            .collect();
        if added.is_empty() {
            return Ok((0, 0));
        }

        let preserved_prefixes = build_preserved_prefixes(preserved_roots);

        let mut conn = self.conn.lock().map_err(|e| e.to_string())?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        let mut removed_files = 0usize;
        let mut removed_roots = 0usize;

        for root in &added {
            let prefix_like = format!("{}%", escape_like(&normalize_dir_prefix(root)));

            let candidate_files: Vec<(i64, String)> = {
                let mut stmt = tx
                    .prepare("SELECT fid, path FROM files WHERE path LIKE ?1 ESCAPE '^'")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![prefix_like], |r| {
                        Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
                    })
                    .map_err(|e| e.to_string())?;
                rows.filter_map(Result::ok).collect()
            };

            for (fid, path) in candidate_files {
                if path_matches_any_prefix(&path, &preserved_prefixes) {
                    continue;
                }
                tx.execute("DELETE FROM files_dic WHERE rowid = ?1", params![fid])
                    .map_err(|e| e.to_string())?;
                tx.execute("DELETE FROM files_raw WHERE fid = ?1", params![fid])
                    .map_err(|e| e.to_string())?;
                tx.execute("DELETE FROM files WHERE fid = ?1", params![fid])
                    .map_err(|e| e.to_string())?;
                removed_files += 1;
            }

            let candidate_audit: Vec<String> = {
                let mut stmt = tx
                    .prepare("SELECT path FROM file_audit WHERE path LIKE ?1 ESCAPE '^'")
                    .map_err(|e| e.to_string())?;
                let rows = stmt
                    .query_map(params![prefix_like], |r| r.get::<_, String>(0))
                    .map_err(|e| e.to_string())?;
                rows.filter_map(Result::ok).collect()
            };
            for path in candidate_audit {
                if path_matches_any_prefix(&path, &preserved_prefixes) {
                    continue;
                }
                tx.execute("DELETE FROM file_audit WHERE path = ?1", params![path])
                    .map_err(|e| e.to_string())?;
            }

            let deleted = tx
                .execute(
                    "DELETE FROM index_roots WHERE path = ?1 COLLATE NOCASE",
                    params![root],
                )
                .map_err(|e| e.to_string())?;
            removed_roots += deleted;
        }

        tx.commit().map_err(|e| e.to_string())?;
        Ok((removed_roots, removed_files))
    }

    pub fn mark_root_synced(&self, root_path: &str) -> Result<(), String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let now = chrono::Utc::now().timestamp_millis();
        conn.execute(
            "UPDATE index_roots SET last_sync = ?1 WHERE path = ?2 COLLATE NOCASE",
            params![now, normalize_root_path(root_path)],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn snapshot_root_files(
        &self,
        root_path: &str,
    ) -> Result<HashMap<String, ExistingFileMeta>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let prefix_like = format!("{}%", escape_like(&normalize_dir_prefix(root_path)));
        let exact_dir = root_path.trim_end_matches(['\\', '/']).to_string();

        let mut stmt = conn
            .prepare(
                "SELECT fid, path, last_modify, size FROM files
                 WHERE path LIKE ?1 ESCAPE '^' OR dir = ?2 COLLATE NOCASE",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![prefix_like, exact_dir], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)? as u64,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut map = HashMap::new();
        for row in rows {
            let (fid, path, last_modify, size) = row.map_err(|e| e.to_string())?;
            map.insert(
                path.to_lowercase(),
                ExistingFileMeta {
                    fid,
                    last_modify,
                    size,
                },
            );
        }
        Ok(map)
    }

    pub fn snapshot_root_audit(
        &self,
        root_path: &str,
    ) -> Result<HashMap<String, ExistingAuditMeta>, String> {
        let conn = self.conn.lock().map_err(|e| e.to_string())?;
        let prefix_like = format!("{}%", escape_like(&normalize_dir_prefix(root_path)));

        let mut stmt = conn
            .prepare(
                "SELECT path, status, reason, size, last_modify, ocr_used
                 FROM file_audit
                 WHERE path LIKE ?1 ESCAPE '^'",
            )
            .map_err(|e| e.to_string())?;

        let rows = stmt
            .query_map(params![prefix_like], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, i64>(3)? as u64,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)? != 0,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut map = HashMap::new();
        for row in rows {
            let (path, status, reason, size, last_modify, ocr_used) =
                row.map_err(|e| e.to_string())?;
            map.insert(
                path.to_lowercase(),
                ExistingAuditMeta {
                    status,
                    reason,
                    size,
                    last_modify,
                    ocr_used,
                },
            );
        }
        Ok(map)
    }
}

fn build_preserved_prefixes(roots: &[String]) -> Vec<String> {
    roots
        .iter()
        .filter(|p| !p.trim().is_empty())
        .map(|p| normalize_dir_prefix(p).to_lowercase())
        .collect()
}

fn path_matches_any_prefix(path: &str, prefixes: &[String]) -> bool {
    let lower = path.to_lowercase();
    prefixes.iter().any(|pref| lower.starts_with(pref))
}
