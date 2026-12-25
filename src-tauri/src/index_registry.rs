//! Çoklu index yönetimi: her arama index'i kendi klasöründe ayrı bir SQLite
//! veritabanı olarak tutulur. Bu modül index listesini (`indexes.json`) ve
//! aktif index seçimini yönetir.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const DEFAULT_INDEX_ID: &str = "default";
pub const DEFAULT_INDEX_NAME: &str = "Genel";
const MAX_NAME_CHARS: usize = 40;

/// Türkçe büyük/küçük harf duyarsız karşılaştırma için sadeleştirme (İ→i, I→ı).
fn fold_name(s: &str) -> String {
    s.replace('İ', "i").replace('I', "ı").to_lowercase()
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn default_version() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexEntry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub created_at: i64,
    #[serde(default)]
    pub last_used_at: i64,
    #[serde(default)]
    pub file_count: u64,
    #[serde(default)]
    pub total_bytes: u64,
}

/// Arayüze dönen index bilgisi.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexInfo {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub file_count: u64,
    pub total_bytes: u64,
    pub created_at: i64,
    pub last_used_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegistryFile {
    #[serde(default = "default_version")]
    version: u32,
    #[serde(default)]
    active_id: String,
    #[serde(default)]
    indexes: Vec<IndexEntry>,
}

pub struct IndexRegistry {
    data_dir: PathBuf,
    file_path: PathBuf,
    entries: Vec<IndexEntry>,
    active_id: String,
}

impl IndexRegistry {
    /// Kayıt dosyasını yükler. İlk çalıştırmada eski tek veritabanını (`mimoscan.db`)
    /// "Genel" index'ine taşır; hiç veritabanı yoksa boş bir "Genel" index'i tanımlar.
    pub fn load_or_init(data_dir: &Path) -> Result<Self, String> {
        let file_path = data_dir.join("indexes.json");
        let indexes_root = data_dir.join("indexes");
        std::fs::create_dir_all(&indexes_root)
            .map_err(|e| format!("Index klasörü oluşturulamadı: {e}"))?;

        if file_path.exists() {
            let parsed = std::fs::read_to_string(&file_path)
                .ok()
                .and_then(|raw| serde_json::from_str::<RegistryFile>(&raw).ok());
            match parsed {
                Some(mut rf) if !rf.indexes.is_empty() => {
                    if !rf.indexes.iter().any(|e| e.id == rf.active_id) {
                        rf.active_id = rf
                            .indexes
                            .iter()
                            .max_by_key(|e| e.last_used_at)
                            .map(|e| e.id.clone())
                            .unwrap_or_else(|| rf.indexes[0].id.clone());
                    }
                    let reg = Self {
                        data_dir: data_dir.to_path_buf(),
                        file_path,
                        entries: rf.indexes,
                        active_id: rf.active_id,
                    };
                    let _ = reg.save();
                    return Ok(reg);
                }
                _ => {
                    // Bozuk/boş kayıt dosyası: yedekleyip diskteki index klasörlerinden kurtarmayı dene.
                    let _ = std::fs::rename(&file_path, data_dir.join("indexes.json.bak"));
                }
            }
        }

        // Eski tek veritabanını ilk index ("Genel") klasörüne taşı.
        let legacy = data_dir.join("mimoscan.db");
        let default_dir = indexes_root.join(DEFAULT_INDEX_ID);
        let default_db = default_dir.join("index.db");
        if legacy.exists() && !default_db.exists() {
            std::fs::create_dir_all(&default_dir)
                .map_err(|e| format!("Index klasörü oluşturulamadı: {e}"))?;
            for (src_suffix, dst_name) in [
                ("", "index.db"),
                ("-wal", "index.db-wal"),
                ("-shm", "index.db-shm"),
            ] {
                let src = data_dir.join(format!("mimoscan.db{src_suffix}"));
                if src.exists() {
                    let dst = default_dir.join(dst_name);
                    if std::fs::rename(&src, &dst).is_err() {
                        std::fs::copy(&src, &dst)
                            .map_err(|e| format!("Eski index taşınamadı: {e}"))?;
                        let _ = std::fs::remove_file(&src);
                    }
                }
            }
        }

        let now = now_ms();
        let mut entries = vec![IndexEntry {
            id: DEFAULT_INDEX_ID.to_string(),
            name: DEFAULT_INDEX_NAME.to_string(),
            created_at: now,
            last_used_at: now,
            file_count: 0,
            total_bytes: 0,
        }];

        // Kayıt dosyası yoksa/bozuksa diskte kalmış diğer index klasörlerini de listeye al.
        if let Ok(rd) = std::fs::read_dir(&indexes_root) {
            let mut extras: Vec<String> = rd
                .filter_map(|e| e.ok())
                .filter(|e| e.path().is_dir())
                .filter_map(|e| e.file_name().to_str().map(|s| s.to_string()))
                .filter(|id| {
                    id != DEFAULT_INDEX_ID
                        && !id.starts_with('.')
                        && indexes_root.join(id).join("index.db").exists()
                })
                .collect();
            extras.sort();
            for id in extras {
                entries.push(IndexEntry {
                    name: id.clone(),
                    id,
                    created_at: now,
                    last_used_at: now,
                    file_count: 0,
                    total_bytes: 0,
                });
            }
        }

        let reg = Self {
            data_dir: data_dir.to_path_buf(),
            file_path,
            entries,
            active_id: DEFAULT_INDEX_ID.to_string(),
        };
        reg.save()?;
        Ok(reg)
    }

    fn save(&self) -> Result<(), String> {
        let rf = RegistryFile {
            version: 1,
            active_id: self.active_id.clone(),
            indexes: self.entries.clone(),
        };
        let json = serde_json::to_string_pretty(&rf).map_err(|e| e.to_string())?;
        let tmp = self.file_path.with_extension("json.tmp");
        std::fs::write(&tmp, json)
            .map_err(|e| format!("Index kayıt dosyası yazılamadı: {e}"))?;
        std::fs::rename(&tmp, &self.file_path)
            .map_err(|e| format!("Index kayıt dosyası güncellenemedi: {e}"))?;
        Ok(())
    }

    pub fn active_id(&self) -> &str {
        &self.active_id
    }

    pub fn get(&self, id: &str) -> Option<&IndexEntry> {
        self.entries.iter().find(|e| e.id == id)
    }

    pub fn entries(&self) -> &[IndexEntry] {
        &self.entries
    }

    pub fn index_dir(&self, id: &str) -> PathBuf {
        self.data_dir.join("indexes").join(id)
    }

    pub fn db_path_for(&self, id: &str) -> Option<PathBuf> {
        if self.entries.iter().any(|e| e.id == id) {
            Some(self.index_dir(id).join("index.db"))
        } else {
            None
        }
    }

    pub fn info_list(&self, active_id: &str) -> Vec<IndexInfo> {
        self.entries
            .iter()
            .map(|e| IndexInfo {
                id: e.id.clone(),
                name: e.name.clone(),
                active: e.id == active_id,
                file_count: e.file_count,
                total_bytes: e.total_bytes,
                created_at: e.created_at,
                last_used_at: e.last_used_at,
            })
            .collect()
    }

    fn validate_name(&self, name: &str, ignore_id: Option<&str>) -> Result<(), String> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("Index adı boş olamaz.".to_string());
        }
        if trimmed.chars().count() > MAX_NAME_CHARS {
            return Err(format!(
                "Index adı en fazla {MAX_NAME_CHARS} karakter olabilir."
            ));
        }
        if trimmed.chars().any(|c| c.is_control()) {
            return Err("Index adı geçersiz karakter içeriyor.".to_string());
        }
        if self.entries.iter().any(|e| {
            Some(e.id.as_str()) != ignore_id && fold_name(&e.name) == fold_name(trimmed)
        }) {
            return Err(format!("Bu isimde bir index zaten var: {trimmed}"));
        }
        Ok(())
    }

    fn gen_id(&self) -> String {
        let base = now_ms();
        let mut n = 0u32;
        loop {
            let id = if n == 0 {
                format!("ix{base}")
            } else {
                format!("ix{base}{n}")
            };
            if !self.entries.iter().any(|e| e.id == id) && !self.index_dir(&id).exists() {
                return id;
            }
            n += 1;
        }
    }

    pub fn create(&mut self, name: &str) -> Result<IndexEntry, String> {
        let trimmed = name.trim().to_string();
        self.validate_name(&trimmed, None)?;
        let id = self.gen_id();
        let now = now_ms();
        let entry = IndexEntry {
            id,
            name: trimmed,
            created_at: now,
            last_used_at: now,
            file_count: 0,
            total_bytes: 0,
        };
        self.entries.push(entry.clone());
        if let Err(e) = self.save() {
            self.entries.pop();
            return Err(e);
        }
        Ok(entry)
    }

    pub fn activate(&mut self, id: &str) -> Result<(), String> {
        if self.get(id).is_none() {
            return Err("Index bulunamadı.".to_string());
        }
        self.active_id = id.to_string();
        let now = now_ms();
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.last_used_at = now;
        }
        self.save()
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        if self.entries.len() == before {
            return false;
        }
        if self.active_id == id {
            self.active_id = self
                .entries
                .iter()
                .max_by_key(|e| e.last_used_at)
                .map(|e| e.id.clone())
                .unwrap_or_default();
        }
        let _ = self.save();
        true
    }

    /// Ad doğrulaması yapmadan ad değiştirir (silme sırasında geçici iç kullanım).
    pub fn force_rename(&mut self, id: &str, new_name: &str) -> Result<(), String> {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            e.name = new_name.to_string();
            return self.save();
        }
        Err("Index bulunamadı.".to_string())
    }

    pub fn update_stats(&mut self, id: &str, files: u64, bytes: u64) -> bool {
        if let Some(e) = self.entries.iter_mut().find(|e| e.id == id) {
            if e.file_count != files || e.total_bytes != bytes {
                e.file_count = files;
                e.total_bytes = bytes;
                let _ = self.save();
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(tag: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("mimoscan_registry_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    #[test]
    fn creates_switches_persists_and_removes_indexes() {
        let dir = temp_dir("basic");
        let mut reg = IndexRegistry::load_or_init(&dir).unwrap();
        assert_eq!(reg.active_id(), "default");
        assert_eq!(reg.entries().len(), 1);
        assert_eq!(reg.entries()[0].name, "Genel");

        let work = reg.create("İş").unwrap();
        let temp = reg.create("Geçici").unwrap();
        assert_ne!(work.id, temp.id);
        assert_eq!(reg.entries().len(), 3);

        // Aynı isim (büyük/küçük harf duyarsız) ve boş isim reddedilir
        assert!(reg.create("iş").is_err());
        assert!(reg.create("   ").is_err());
        assert!(reg.create(&"a".repeat(41)).is_err());

        reg.activate(&work.id).unwrap();
        reg.update_stats(&work.id, 12, 3456);
        drop(reg);

        // Yeniden yükleme aktif index'i ve istatistikleri korur
        let mut reg = IndexRegistry::load_or_init(&dir).unwrap();
        assert_eq!(reg.active_id(), work.id);
        let info = reg.info_list(reg.active_id());
        assert!(info.iter().find(|i| i.id == work.id).unwrap().active);
        assert_eq!(reg.get(&work.id).unwrap().file_count, 12);

        assert!(reg.remove(&temp.id));
        assert_eq!(reg.entries().len(), 2);
        // Aktif index silinirse başka bir index'e düşer
        assert!(reg.remove(&work.id));
        assert_eq!(reg.active_id(), "default");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn migrates_legacy_single_database_into_default_index() {
        let dir = temp_dir("legacy");
        std::fs::write(dir.join("mimoscan.db"), b"legacy-db-bytes").unwrap();
        std::fs::write(dir.join("mimoscan.db-wal"), b"wal").unwrap();

        let reg = IndexRegistry::load_or_init(&dir).unwrap();
        assert_eq!(reg.active_id(), "default");
        assert!(!dir.join("mimoscan.db").exists());
        let moved = reg.db_path_for("default").unwrap();
        assert!(moved.exists());
        assert_eq!(std::fs::read(&moved).unwrap(), b"legacy-db-bytes");
        assert!(dir.join("indexes").join("default").join("index.db-wal").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
