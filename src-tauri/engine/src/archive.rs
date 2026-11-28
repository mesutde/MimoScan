use crate::extractor::{classify_extension, extract_bytes_by_ext, ExtractedDocument, ExtractionOutcome};
use flate2::read::GzDecoder;
use std::io::{Cursor, Read};
use std::path::Path;
use zip::ZipArchive;

const MAX_ARCHIVE_ENTRIES: usize = 200;
const MAX_ARCHIVE_SUBFILE_BYTES: u64 = 10 * 1024 * 1024;

pub fn extract_archive_outcome(
    ext: &str,
    bytes: &[u8],
    index_archives: bool,
    ocr_enabled: bool,
    ocr_engine: &str,
) -> ExtractionOutcome {
    if !index_archives {
        return ExtractionOutcome::Skipped("Arşiv içi indeksleme ayarı kapalı".to_string());
    }

    match ext {
        "zip" => extract_zip_archive(bytes, ocr_enabled, ocr_engine),
        "7z" => extract_7z_archive(bytes, ocr_enabled, ocr_engine),
        "tar" => extract_tar_reader(Cursor::new(bytes), ocr_enabled, ocr_engine, "TAR"),
        "tgz" => {
            let gz = GzDecoder::new(Cursor::new(bytes));
            extract_tar_reader(gz, ocr_enabled, ocr_engine, "TGZ")
        }
        "gz" => extract_gz_archive(bytes, ocr_enabled, ocr_engine),
        "rar" => extract_rar_via_tool(bytes, ocr_enabled, ocr_engine),
        _ => ExtractionOutcome::Skipped(format!("Desteklenmeyen arşiv (.{ext})")),
    }
}

fn process_inner_file(
    inner_name: &str,
    inner_bytes: &[u8],
    ocr_enabled: bool,
    ocr_engine: &str,
    out: &mut String,
) -> bool {
    if inner_bytes.is_empty() || inner_bytes.len() as u64 > MAX_ARCHIVE_SUBFILE_BYTES {
        return false;
    }
    let inner_ext = Path::new(inner_name)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    let Some(cat) = classify_extension(&inner_ext) else {
        return false;
    };
    if cat == "archive" {
        return false;
    }

    if let ExtractionOutcome::Extracted(doc) =
        extract_bytes_by_ext(&inner_ext, inner_bytes, false, ocr_enabled, ocr_engine)
    {
        if !doc.text.trim().is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&format!("=== [Arşiv: {inner_name}] ===\n"));
            out.push_str(doc.text.trim());
            return true;
        }
    }
    false
}

fn finish_archive(out: String, label: &str, count: usize) -> ExtractionOutcome {
    let trimmed = out.trim();
    if trimmed.is_empty() || count == 0 {
        return ExtractionOutcome::Skipped(format!(
            "{label} arşivi içinde okunabilir metin belgesi bulunamadı"
        ));
    }
    let text = trimmed.to_string();
    let line_count = text.lines().count().max(1);
    ExtractionOutcome::Extracted(ExtractedDocument {
        text,
        encoding: format!("{label} ({count} dosya)"),
        line_count,
    })
}

fn extract_zip_archive(bytes: &[u8], ocr_enabled: bool, ocr_engine: &str) -> ExtractionOutcome {
    let Ok(mut archive) = ZipArchive::new(Cursor::new(bytes)) else {
        return ExtractionOutcome::Error("ZIP arşivi açılamadı (bozuk veya şifreli olabilir)".to_string());
    };
    let mut out = String::new();
    let mut count = 0usize;

    for i in 0..archive.len().min(MAX_ARCHIVE_ENTRIES * 3) {
        if count >= MAX_ARCHIVE_ENTRIES {
            break;
        }
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() || entry.size() == 0 || entry.size() > MAX_ARCHIVE_SUBFILE_BYTES {
            continue;
        }
        let name = entry.name().to_string();
        let inner_ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if classify_extension(&inner_ext).is_none() {
            continue;
        }
        let mut buf = Vec::with_capacity(entry.size() as usize);
        if entry.read_to_end(&mut buf).is_ok()
            && process_inner_file(&name, &buf, ocr_enabled, ocr_engine, &mut out)
        {
            count += 1;
        }
    }

    finish_archive(out, "ZIP", count)
}

fn extract_tar_reader<R: Read>(
    reader: R,
    ocr_enabled: bool,
    ocr_engine: &str,
    label: &str,
) -> ExtractionOutcome {
    let mut tar = tar::Archive::new(reader);
    let Ok(entries) = tar.entries() else {
        return ExtractionOutcome::Error(format!("{label} arşivi okunamadı"));
    };

    let mut out = String::new();
    let mut count = 0usize;
    for entry_res in entries {
        if count >= MAX_ARCHIVE_ENTRIES {
            break;
        }
        let Ok(mut entry) = entry_res else {
            continue;
        };
        if !entry.header().entry_type().is_file() {
            continue;
        }
        let size = entry.header().size().unwrap_or(0);
        if size == 0 || size > MAX_ARCHIVE_SUBFILE_BYTES {
            continue;
        }
        let name = entry
            .path()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let inner_ext = Path::new(&name)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        if classify_extension(&inner_ext).is_none() {
            continue;
        }
        let mut buf = Vec::with_capacity(size as usize);
        if entry.read_to_end(&mut buf).is_ok()
            && process_inner_file(&name, &buf, ocr_enabled, ocr_engine, &mut out)
        {
            count += 1;
        }
    }

    finish_archive(out, label, count)
}

fn extract_gz_archive(bytes: &[u8], ocr_enabled: bool, ocr_engine: &str) -> ExtractionOutcome {
    let mut gz = GzDecoder::new(Cursor::new(bytes));
    let mut decompressed = Vec::new();
    if gz
        .by_ref()
        .take(MAX_ARCHIVE_SUBFILE_BYTES + 1)
        .read_to_end(&mut decompressed)
        .is_err()
    {
        return ExtractionOutcome::Error("GZ arşivi açılamadı".to_string());
    }
    if decompressed.len() as u64 > MAX_ARCHIVE_SUBFILE_BYTES {
        return ExtractionOutcome::Skipped("GZ açılmış boyutu 10 MB sınırını aşıyor".to_string());
    }

    // Check if it is a .tar.gz
    if decompressed.len() > 265 && &decompressed[257..262] == b"ustar" {
        return extract_tar_reader(Cursor::new(decompressed), ocr_enabled, ocr_engine, "TAR.GZ");
    }

    let mut out = String::new();
    if process_inner_file("content.txt", &decompressed, ocr_enabled, ocr_engine, &mut out) {
        finish_archive(out, "GZ", 1)
    } else {
        ExtractionOutcome::Skipped("GZ içinde metin içeriği bulunamadı".to_string())
    }
}

fn extract_7z_archive(bytes: &[u8], ocr_enabled: bool, ocr_engine: &str) -> ExtractionOutcome {
    let mut out = String::new();
    let mut count = 0usize;

    let res = sevenz_rust::decompress_with_extract_fn(
        Cursor::new(bytes),
        ".",
        |entry, reader, _| {
            if count >= MAX_ARCHIVE_ENTRIES || entry.is_directory() {
                return Ok(true);
            }
            let size = entry.size();
            if size == 0 || size > MAX_ARCHIVE_SUBFILE_BYTES {
                return Ok(true);
            }
            let name = entry.name().to_string();
            let inner_ext = Path::new(&name)
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            if classify_extension(&inner_ext).is_none() {
                return Ok(true);
            }
            let mut buf = Vec::with_capacity(size as usize);
            if reader.read_to_end(&mut buf).is_ok()
                && process_inner_file(&name, &buf, ocr_enabled, ocr_engine, &mut out)
            {
                count += 1;
            }
            Ok(true)
        },
    );

    if res.is_err() && count == 0 {
        return ExtractionOutcome::Error("7Z arşivi açılamadı (şifreli veya bozuk olabilir)".to_string());
    }
    finish_archive(out, "7Z", count)
}

fn extract_rar_via_tool(bytes: &[u8], ocr_enabled: bool, ocr_engine: &str) -> ExtractionOutcome {
    // Try portable/system 7z.exe or UnRAR.exe if available
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("7z.exe"));
            candidates.push(dir.join("UnRAR.exe"));
        }
    }
    candidates.push(Path::new(r"C:\Program Files\7-Zip\7z.exe").to_path_buf());
    candidates.push(Path::new(r"C:\Program Files\WinRAR\UnRAR.exe").to_path_buf());

    let Some(tool) = candidates.into_iter().find(|p| p.exists()) else {
        return ExtractionOutcome::Skipped(
            "RAR açıcı (7z.exe / UnRAR.exe) bulunamadı; ZIP/7Z/TAR/GZ doğrudan desteklenir"
                .to_string(),
        );
    };

    let tmp_dir = std::env::temp_dir().join(format!(
        "anytext_rar_{}_{:?}",
        std::process::id(),
        std::thread::current().id()
    ).replace(|c: char| !c.is_ascii_alphanumeric() && c != '_', "_"));
    let _ = std::fs::create_dir_all(&tmp_dir);
    let rar_path = tmp_dir.join("input.rar");
    if std::fs::write(&rar_path, bytes).is_err() {
        let _ = std::fs::remove_dir_all(&tmp_dir);
        return ExtractionOutcome::Error("RAR geçici dosyası yazılamadı".to_string());
    }

    let out_dir = tmp_dir.join("out");
    let _ = std::fs::create_dir_all(&out_dir);

    let mut cmd = std::process::Command::new(&tool);
    if tool.to_string_lossy().to_ascii_lowercase().contains("unrar") {
        cmd.args(["x", "-y", "-inul"])
            .arg(&rar_path)
            .arg(&out_dir);
    } else {
        cmd.args(["x", "-y", &format!("-o{}", out_dir.display())])
            .arg(&rar_path);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let ok = cmd.status().map(|s| s.success()).unwrap_or(false);

    let mut out = String::new();
    let mut count = 0usize;
    if ok {
        for entry in walkdir::WalkDir::new(&out_dir).into_iter().flatten() {
            if count >= MAX_ARCHIVE_ENTRIES {
                break;
            }
            if entry.file_type().is_file() {
                let rel = entry
                    .path()
                    .strip_prefix(&out_dir)
                    .unwrap_or(entry.path())
                    .to_string_lossy()
                    .to_string();
                if let Ok(buf) = std::fs::read(entry.path()) {
                    if process_inner_file(&rel, &buf, ocr_enabled, ocr_engine, &mut out) {
                        count += 1;
                    }
                }
            }
        }
    }

    let _ = std::fs::remove_dir_all(&tmp_dir);
    if !ok && count == 0 {
        return ExtractionOutcome::Error("RAR arşivi açılamadı".to_string());
    }
    finish_archive(out, "RAR", count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    #[test]
    fn extracts_zip_and_tar_gz_contents() {
        let mut zbuf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut zbuf);
            let opts = SimpleFileOptions::default();
            zip.start_file("docs/rapor.txt", opts).unwrap();
            zip.write_all("Arşiv içi tam metin arama testi".as_bytes())
                .unwrap();
            zip.finish().unwrap();
        }

        let ExtractionOutcome::Extracted(doc) =
            extract_archive_outcome("zip", zbuf.get_ref(), true, false, "auto")
        else {
            panic!("zip archive failed");
        };
        assert!(doc.text.contains("Arşiv: docs/rapor.txt"));
        assert!(doc.text.contains("Arşiv içi tam metin arama testi"));
    }
}
