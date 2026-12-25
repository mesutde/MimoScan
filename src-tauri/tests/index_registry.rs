use mimoscan_lib::index_registry::IndexRegistry;
use std::path::PathBuf;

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

    // Aynı isim (büyük/küçük harf duyarsız), boş veya çok uzun isim reddedilir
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
    assert_eq!(reg.get(&work.id).unwrap().total_bytes, 3456);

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

#[test]
fn rebuilds_registry_from_existing_index_folders_when_json_is_corrupt() {
    let dir = temp_dir("recover");
    let mut reg = IndexRegistry::load_or_init(&dir).unwrap();
    let a = reg.create("Okul").unwrap();
    std::fs::create_dir_all(reg.index_dir(&a.id)).unwrap();
    std::fs::write(reg.index_dir(&a.id).join("index.db"), b"db").unwrap();
    drop(reg);

    std::fs::write(dir.join("indexes.json"), b"{bozuk json").unwrap();
    let reg = IndexRegistry::load_or_init(&dir).unwrap();
    assert_eq!(reg.active_id(), "default");
    let names: Vec<String> = reg.entries().iter().map(|e| e.name.clone()).collect();
    assert!(names.contains(&"Genel".to_string()));
    assert!(names.contains(&a.id));
    assert!(dir.join("indexes.json.bak").exists());
    let _ = std::fs::remove_dir_all(&dir);
}
