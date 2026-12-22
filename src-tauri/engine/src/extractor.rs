use crate::archive::extract_archive_outcome;
use crate::models::{AppSettings, OcrConfig};
use crate::office_pdf::extract_office_or_pdf;
use encoding_rs::{UTF_16BE, UTF_16LE, WINDOWS_1254};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::sync::OnceLock;

pub const DEFAULT_EXCLUDED_DIRS: &[&str] = &[
    ".git",
    "node_modules",
    "target",
    "dist",
    "build",
    "__pycache__",
    ".venv",
    "$Recycle.Bin",
    "System Volume Information",
];

pub const DEFAULT_EXCLUDED_EXTS: &[&str] = &[
    "tmp", "temp", "lock", "wal", "shm", "journal", "exe", "dll", "pdb", "obj", "lib", "bin",
    "mp4", "mp3",
];

/// "documents_only" profilinde izin verilen kategoriler.
pub const DOCUMENT_ONLY_CATEGORIES: &[&str] =
    &["pdf", "office", "text", "data", "ebook", "email", "mindmap"];

pub fn should_skip_system_dirs(settings: &AppSettings) -> bool {
    settings.skip_system_dirs
        || matches!(
            settings.exclusion_profile.as_str(),
            "system_safe" | "documents_only"
        )
}

fn profile_is_system_safe(settings: &AppSettings) -> bool {
    matches!(
        settings.exclusion_profile.as_str(),
        "system_safe" | "documents_only"
    )
}

fn profile_is_documents_only(settings: &AppSettings) -> bool {
    settings.exclusion_profile.as_str() == "documents_only"
}

static ARCH_EXCLUDE_REGEX: OnceLock<Regex> = OnceLock::new();

fn arch_exclude_regex() -> &'static Regex {
    ARCH_EXCLUDE_REGEX.get_or_init(|| {
        Regex::new(
            r"(?i)(^|[\\/])[._-]*(temporary|temp|tmp|locks?|pycache|logs?|dumps?|Microsoft|qtCef)(?:[._-][^\\/]*|[0-9]+)?([\\/]|$)",
        )
        .expect("valid exclusion regex")
    })
}

pub fn classify_extension(ext_lower: &str) -> Option<&'static str> {
    match ext_lower {
        "zip" | "7z" | "tar" | "gz" | "tgz" | "rar" => Some("archive"),
        "pdf" => Some("pdf"),
        "doc" | "docx" | "docm" | "dotx" | "odt" | "rtf" | "xls" | "xlsx" | "xlsm" | "xlsb"
        | "ods" | "ppt" | "pptx" | "pptm" | "odp" | "wps" | "wpt" | "et" | "ett" | "dps"
        | "dpt" | "one" | "ofd" | "udf" => Some("office"),
        "eml" => Some("email"),
        "epub" | "mobi" | "azw" | "azw3" | "djvu" | "chm" => Some("ebook"),
        "xmind" | "mmap" | "emmx" | "mm" | "lighten" | "eddx" | "ziw" => Some("mindmap"),
        "png" | "jpg" | "jpeg" | "bmp" | "tif" | "tiff" | "gif" | "webp" => Some("image"),
        "txt" | "md" | "markdown" | "rst" | "adoc" | "log" | "nfo" | "tex" | "latex" | "ltx"
        | "bib" => Some("text"),
        "csv" | "tsv" | "json" | "jsonl" | "ndjson" | "yaml" | "yml" | "toml" | "xml" | "ini"
        | "cfg" | "conf" | "env" | "properties" => Some("data"),
        "rs" | "ts" | "tsx" | "js" | "jsx" | "mjs" | "cjs" | "py" | "pyw" | "go" | "java" | "c"
        | "cpp" | "cc" | "cxx" | "h" | "hpp" | "hh" | "cs" | "php" | "rb" | "swift" | "kt"
        | "kts" | "scala" | "sh" | "bash" | "zsh" | "ps1" | "psm1" | "bat" | "cmd" | "sql"
        | "html" | "htm" | "css" | "scss" | "sass" | "less" | "vue" | "svelte" | "astro"
        | "lua" | "r" | "dart" | "zig" | "ex" | "exs" | "erl" | "hs" | "ml" | "cmake"
        | "makefile" | "gradle" | "tf" | "proto" | "graphql" | "gql" => Some("code"),
        _ => None,
    }
}

pub enum FileSupportCheck {
    Supported { ext: String, category: &'static str },
    Unsupported { ext: String, reason: String },
}

pub fn check_file_support(path: &Path, settings: &AppSettings) -> FileSupportCheck {
    let Some(file_name) = path.file_name().map(|n| n.to_string_lossy()) else {
        return FileSupportCheck::Unsupported {
            ext: String::new(),
            reason: "Geçersiz dosya adı".to_string(),
        };
    };
    let lower_name = file_name.to_ascii_lowercase();

    if lower_name.ends_with(".tmp")
        || lower_name.ends_with(".temp")
        || lower_name.ends_with(".lock")
        || lower_name.ends_with("-wal")
        || lower_name.ends_with("-shm")
        || lower_name.ends_with("-journal")
    {
        return FileSupportCheck::Unsupported {
            ext: path
                .extension()
                .map(|e| e.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default(),
            reason: "Geçici/kilit dosyası (.tmp/.lock/-wal)".to_string(),
        };
    }

    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_else(|| {
            if matches!(
                lower_name.as_str(),
                "makefile" | "dockerfile" | "readme" | "license"
            ) {
                lower_name.clone()
            } else {
                String::new()
            }
        });

    if ext.is_empty() {
        return FileSupportCheck::Unsupported {
            ext,
            reason: "Uzantısız dosya".to_string(),
        };
    }

    let ext_excluded = settings
        .excluded_exts
        .iter()
        .any(|x| x.eq_ignore_ascii_case(&ext))
        || (profile_is_system_safe(settings)
            && DEFAULT_EXCLUDED_EXTS
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&ext)));
    if ext_excluded {
        return FileSupportCheck::Unsupported {
            ext: ext.clone(),
            reason: format!("Hariç tutulan uzantı kuralı (.{ext})"),
        };
    }

    match classify_extension(&ext) {
        Some(category) => {
            if profile_is_documents_only(settings) && !DOCUMENT_ONLY_CATEGORIES.contains(&category)
            {
                return FileSupportCheck::Unsupported {
                    ext,
                    reason: "Hariç tutma profili: Sadece belgeler".to_string(),
                };
            }
            FileSupportCheck::Supported { ext, category }
        }
        None => FileSupportCheck::Unsupported {
            ext: ext.clone(),
            reason: format!("Desteklenmeyen dosya türü (.{ext})"),
        },
    }
}

pub fn is_supported_file(path: &Path, settings: &AppSettings) -> Option<(String, &'static str)> {
    match check_file_support(path, settings) {
        FileSupportCheck::Supported { ext, category } => Some((ext, category)),
        FileSupportCheck::Unsupported { .. } => None,
    }
}

/// "C:\" veya "D:/" gibi bir sürücü kökü mü?
pub fn is_drive_root(path: &Path) -> bool {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches(['\\', '/']);
    let bytes = trimmed.as_bytes();
    bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Sürücü kökü taramasında ilk bileşen sistem klasörü ise atla
/// (C:\Windows, C:\Program Files, C:\ProgramData ...).
pub fn is_system_excluded_rel(path: &Path) -> bool {
    let Some(std::path::Component::Normal(first)) = path.components().next() else {
        return false;
    };
    let name = first.to_string_lossy().to_ascii_lowercase();
    matches!(
        name.as_str(),
        "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "perflogs"
            | "recovery"
            | "msocache"
            | "config.msi"
            | "$windows.~bt"
            | "$windows.~ws"
            | "$winreagent"
            | "onedrivetemp"
            | "documents and settings"
            | "boot"
            | "efi"
    )
}

pub fn is_excluded_path(path: &Path, settings: &AppSettings) -> bool {
    let full = path.to_string_lossy();
    if arch_exclude_regex().is_match(&full) {
        return true;
    }

    let safe_profile = profile_is_system_safe(settings);
    for comp in path.components() {
        if let std::path::Component::Normal(seg) = comp {
            let s = seg.to_string_lossy();
            if settings
                .excluded_dirs
                .iter()
                .any(|d| d.eq_ignore_ascii_case(&s))
                || (safe_profile
                    && DEFAULT_EXCLUDED_DIRS
                        .iter()
                        .any(|d| d.eq_ignore_ascii_case(&s)))
            {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleTestResult {
    pub path: String,
    pub included: bool,
    pub matched_rule: String,
    pub reason: String,
    pub ext: String,
    pub category: Option<String>,
}

/// Bir dosya yolunun mevcut hariç tutma profil/kurallarına göre taranıp taranmayacağını test eder.
pub fn test_path_against_settings(path_str: &str, settings: &AppSettings) -> RuleTestResult {
    let trimmed = path_str.trim();
    let path = Path::new(trimmed);
    let make = |included: bool,
                matched_rule: &str,
                reason: String,
                ext: String,
                category: Option<String>| RuleTestResult {
        path: trimmed.to_string(),
        included,
        matched_rule: matched_rule.to_string(),
        reason,
        ext,
        category,
    };
    let ext_lower = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    if trimmed.is_empty() {
        return make(
            false,
            "empty",
            "Yol boş olamaz.".to_string(),
            ext_lower,
            None,
        );
    }
    if !path.is_absolute() {
        return make(
            false,
            "invalid",
            "Lütfen tam (mutlak) bir dosya yolu girin (örn. C:\\Belgeler\\rapor.pdf).".to_string(),
            ext_lower,
            None,
        );
    }

    let full = path.to_string_lossy();
    if arch_exclude_regex().is_match(&full) {
        return make(
            false,
            "arch_exclude",
            "Geçici/sistem klasörü deseni (temp, logs, Microsoft, qtCef ...)".to_string(),
            ext_lower,
            None,
        );
    }

    // Sürücü kökü taramasında sistem klasörü profili
    if should_skip_system_dirs(settings) {
        let comps: Vec<String> = path
            .components()
            .filter_map(|c| match c {
                std::path::Component::Normal(seg) => {
                    Some(seg.to_string_lossy().to_ascii_lowercase())
                }
                _ => None,
            })
            .collect();
        // C:\Windows\... gibi yollarda ilk normal bileşen sistem klasörü olabilir.
        if let Some(first) = comps.first() {
            if is_system_excluded_rel(Path::new(first)) {
                return make(
                    false,
                    "system_dir",
                    format!("Sistem klasörü (sürücü kökü profili): {first}"),
                    ext_lower,
                    None,
                );
            }
        }
    }

    let safe_profile = profile_is_system_safe(settings);
    for comp in path.components() {
        if let std::path::Component::Normal(seg) = comp {
            let s = seg.to_string_lossy();
            if settings
                .excluded_dirs
                .iter()
                .any(|d| d.eq_ignore_ascii_case(&s))
            {
                return make(
                    false,
                    "excluded_dir",
                    format!("Hariç tutulan klasör: {s}"),
                    ext_lower,
                    None,
                );
            }
            if safe_profile
                && DEFAULT_EXCLUDED_DIRS
                    .iter()
                    .any(|d| d.eq_ignore_ascii_case(&s))
            {
                return make(
                    false,
                    "excluded_dir_profile",
                    format!("Profil gereği hariç tutulan klasör: {s}"),
                    ext_lower,
                    None,
                );
            }
        }
    }

    if let Some(ext) = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
    {
        if settings
            .excluded_exts
            .iter()
            .any(|x| x.eq_ignore_ascii_case(&ext))
        {
            return make(
                false,
                "excluded_ext",
                format!("Hariç tutulan uzantı kuralı (.{ext})"),
                ext,
                None,
            );
        }
        if safe_profile
            && DEFAULT_EXCLUDED_EXTS
                .iter()
                .any(|x| x.eq_ignore_ascii_case(&ext))
        {
            return make(
                false,
                "excluded_ext_profile",
                format!("Profil gereği hariç tutulan uzantı (.{ext})"),
                ext,
                None,
            );
        }
    }

    match check_file_support(path, settings) {
        FileSupportCheck::Supported { ext, category } => make(
            true,
            "included",
            format!("Dahil edilir ({category})"),
            ext,
            Some(category.to_string()),
        ),
        FileSupportCheck::Unsupported { ext, reason } => {
            let rule = if reason.contains("Sadece belgeler") {
                "profile_documents_only"
            } else if reason.contains("Hariç tutulan uzantı") {
                "excluded_ext"
            } else if reason.contains("Geçici/kilit") {
                "temp_lock_file"
            } else if reason.contains("Uzantısız") {
                "no_extension"
            } else {
                "unsupported"
            };
            make(false, rule, reason, ext, None)
        }
    }
}

#[derive(Debug, Clone)]
pub struct ExtractedDocument {
    pub text: String,
    pub encoding: String,
    pub line_count: usize,
}

pub enum ExtractionOutcome {
    Extracted(ExtractedDocument),
    Skipped(String),
    Error(String),
}

pub fn extract_bytes_by_ext(
    ext_lower: &str,
    buf: &[u8],
    index_archives: bool,
    ocr: &OcrConfig,
) -> ExtractionOutcome {
    if buf.is_empty() {
        return ExtractionOutcome::Skipped("Boş dosya (0 B)".to_string());
    }

    let cat = classify_extension(ext_lower);
    if cat == Some("archive") {
        return extract_archive_outcome(ext_lower, buf, index_archives, ocr);
    }

    if matches!(
        cat,
        Some("pdf" | "office" | "email" | "ebook" | "mindmap" | "image")
    ) {
        return extract_office_or_pdf(ext_lower, buf, ocr);
    }

    let (decoded, enc_name) = if buf.starts_with(&[0xEF, 0xBB, 0xBF]) {
        let s = String::from_utf8_lossy(&buf[3..]).into_owned();
        (s, "UTF-8-BOM".to_string())
    } else if buf.starts_with(&[0xFF, 0xFE]) {
        let (cow, _, _) = UTF_16LE.decode(&buf[2..]);
        (cow.into_owned(), "UTF-16LE".to_string())
    } else if buf.starts_with(&[0xFE, 0xFF]) {
        let (cow, _, _) = UTF_16BE.decode(&buf[2..]);
        (cow.into_owned(), "UTF-16BE".to_string())
    } else {
        let probe_len = buf.len().min(8192);
        if let Some((enc_label, utf16_text)) = detect_unbommed_utf16(buf) {
            let normalized = if utf16_text.contains("\r\n") {
                utf16_text.replace("\r\n", "\n")
            } else {
                utf16_text
            };
            let cleaned = repair_turkish_mojibake(normalized);
            if cleaned.trim().is_empty() {
                return ExtractionOutcome::Skipped(
                    "Dosyada metin içeriği yok (sadece boşluk)".to_string(),
                );
            }
            let line_count = cleaned.lines().count().max(1);
            return ExtractionOutcome::Extracted(ExtractedDocument {
                text: cleaned,
                encoding: enc_label.to_string(),
                line_count,
            });
        }
        if buf[..probe_len].contains(&0u8) {
            return ExtractionOutcome::Skipped("İkili (binary) içerik tespit edildi".to_string());
        }

        match std::str::from_utf8(buf) {
            Ok(utf8) => (
                repair_turkish_mojibake(utf8.to_owned()),
                "UTF-8".to_string(),
            ),
            Err(_) => {
                // Always prefer Turkish Windows-1254 (ISO-8859-9) over Windows-1252 so ğ/ş/ı/İ never turn into ð/þ/ý
                let (cow_tr, _, _) = WINDOWS_1254.decode(buf);
                (
                    repair_turkish_mojibake(cow_tr.into_owned()),
                    "Windows-1254".to_string(),
                )
            }
        }
    };

    let normalized = if decoded.contains("\r\n") {
        decoded.replace("\r\n", "\n")
    } else {
        decoded
    };

    if normalized.trim().is_empty() {
        return ExtractionOutcome::Skipped("Dosyada metin içeriği yok (sadece boşluk)".to_string());
    }

    let line_count = normalized.lines().count().max(1);
    ExtractionOutcome::Extracted(ExtractedDocument {
        text: normalized,
        encoding: enc_name,
        line_count,
    })
}

fn detect_unbommed_utf16(buf: &[u8]) -> Option<(&'static str, String)> {
    if buf.len() < 8 || !buf.len().is_multiple_of(2) {
        return None;
    }
    let sample_len = buf.len().min(512) & !1;
    let pairs = sample_len / 2;
    let mut odd_zeros = 0usize;
    let mut even_zeros = 0usize;
    let (chunks, _) = buf[..sample_len].as_chunks::<2>();
    for chunk in chunks {
        if chunk[0] == 0 && chunk[1] != 0 {
            even_zeros += 1;
        } else if chunk[1] == 0 && chunk[0] != 0 {
            odd_zeros += 1;
        }
    }
    if odd_zeros * 10 >= pairs * 4 && even_zeros == 0 {
        let (cow, _, _) = UTF_16LE.decode(buf);
        let s = cow.into_owned();
        if s.chars()
            .filter(|c| c.is_alphabetic() || c.is_whitespace())
            .count()
            >= 4
        {
            return Some(("UTF-16LE", s));
        }
    }
    if even_zeros * 10 >= pairs * 4 && odd_zeros == 0 {
        let (cow, _, _) = UTF_16BE.decode(buf);
        let s = cow.into_owned();
        if s.chars()
            .filter(|c| c.is_alphabetic() || c.is_whitespace())
            .count()
            >= 4
        {
            return Some(("UTF-16BE", s));
        }
    }
    None
}

/// Repairs classic Turkish mojibake patterns:
/// 1) UTF-8 bytes misread as Windows-1254/1252 (`ÅŸ` -> `ş`, `Ä±` -> `ı`, `Ä°` -> `İ`, `Ã§` -> `ç`, etc.)
/// 2) Windows-1254 bytes misread as Windows-1252 (`þ` -> `ş`, `ð` -> `ğ`, `ý` -> `ı`, `Þ` -> `Ş`, `Ð` -> `Ğ`, `Ý` -> `İ`)
pub fn repair_turkish_mojibake(text: String) -> String {
    let has_native_tr =
        text.contains('ş') || text.contains('ğ') || text.contains('ı') || text.contains('İ');
    let mut out = text;

    if out.contains("ÅŸ")
        || out.contains("Ä±")
        || out.contains("Ä°")
        || out.contains("ÄŸ")
        || out.contains("Åž")
        || out.contains("Äž")
    {
        out = out
            .replace("ÅŸ", "ş")
            .replace("Åž", "Ş")
            .replace("Ä±", "ı")
            .replace("Ä°", "İ")
            .replace("ÄŸ", "ğ")
            .replace("Äž", "Ğ")
            .replace("Ã§", "ç")
            .replace("Ã‡", "Ç")
            .replace("Ã¶", "ö")
            .replace("Ã–", "Ö")
            .replace("Ã¼", "ü")
            .replace("Ãœ", "Ü");
    }

    if !has_native_tr
        && (out.contains('þ')
            || out.contains('ð')
            || out.contains('ý')
            || out.contains('Þ')
            || out.contains('Ð')
            || out.contains('Ý'))
    {
        out = out
            .replace('þ', "ş")
            .replace('Þ', "Ş")
            .replace('ð', "ğ")
            .replace('Ð', "Ğ")
            .replace('ý', "ı")
            .replace('Ý', "İ");
    }

    out
}

pub fn extract_text_with_reason(
    path: &Path,
    max_bytes: u64,
    index_archives: bool,
    ocr: &OcrConfig,
) -> ExtractionOutcome {
    let meta = match std::fs::metadata(path) {
        Ok(m) => m,
        Err(e) => return ExtractionOutcome::Error(format!("Metadata okunamadı: {e}")),
    };
    let len = meta.len();
    if len == 0 {
        return ExtractionOutcome::Skipped("Boş dosya (0 B)".to_string());
    }
    if len > max_bytes {
        let mb = max_bytes / (1024 * 1024);
        return ExtractionOutcome::Skipped(format!("Maksimum boyut sınırını aşıyor (>{mb} MB)"));
    }

    let mut file = match File::open(path) {
        Ok(f) => f,
        Err(e) => return ExtractionOutcome::Error(format!("Dosya açılamadı: {e}")),
    };
    let mut buf = Vec::with_capacity(len as usize);
    if let Err(e) = file.read_to_end(&mut buf) {
        return ExtractionOutcome::Error(format!("Dosya okunamadı: {e}"));
    }

    let ext_lower = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();

    extract_bytes_by_ext(&ext_lower, &buf, index_archives, ocr)
}

pub fn extract_text_from_file(
    path: &Path,
    max_bytes: u64,
) -> Result<Option<ExtractedDocument>, String> {
    match extract_text_with_reason(path, max_bytes, true, &OcrConfig::off()) {
        ExtractionOutcome::Extracted(d) => Ok(Some(d)),
        ExtractionOutcome::Skipped(_) => Ok(None),
        ExtractionOutcome::Error(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn checks_supported_and_excluded_paths() {
        let settings = AppSettings::default();
        assert!(is_supported_file(&PathBuf::from("C:\\src\\main.rs"), &settings).is_some());
        assert!(is_supported_file(&PathBuf::from("C:\\data\\report.csv"), &settings).is_some());
        assert!(is_supported_file(&PathBuf::from("C:\\docs\\book.epub"), &settings).is_some());
        assert!(is_supported_file(&PathBuf::from("C:\\mail\\msg.eml"), &settings).is_some());
        assert!(is_supported_file(&PathBuf::from("C:\\img\\scan.png"), &settings).is_some());
        assert!(is_supported_file(&PathBuf::from("C:\\arc\\data.zip"), &settings).is_some());
        assert!(is_supported_file(&PathBuf::from("C:\\uyap\\davetname.udf"), &settings).is_some());
        assert!(is_supported_file(&PathBuf::from("C:\\docs\\db.sqlite-wal"), &settings).is_none());
        assert!(is_excluded_path(
            &PathBuf::from("C:\\proj\\node_modules\\a.js"),
            &settings
        ));
        assert!(is_excluded_path(
            &PathBuf::from("C:\\proj\\logs\\app.txt"),
            &settings
        ));
        assert!(!is_excluded_path(
            &PathBuf::from("C:\\proj\\src\\app.rs"),
            &settings
        ));
    }

    #[test]
    fn detects_drive_roots_and_system_directories() {
        assert!(is_drive_root(&PathBuf::from("C:\\")));
        assert!(is_drive_root(&PathBuf::from("d:/")));
        assert!(!is_drive_root(&PathBuf::from("C:\\Users")));
        assert!(is_system_excluded_rel(&PathBuf::from(
            "Windows\\System32\\not.txt"
        )));
        assert!(is_system_excluded_rel(&PathBuf::from(
            "Program Files\\App\\readme.txt"
        )));
        assert!(is_system_excluded_rel(&PathBuf::from(
            "ProgramData\\data.txt"
        )));
        assert!(!is_system_excluded_rel(&PathBuf::from(
            "Users\\Windows\\notes.txt"
        )));
        assert!(!is_system_excluded_rel(&PathBuf::from(
            "Projects\\app\\main.rs"
        )));
    }

    #[test]
    fn exclusion_profiles_and_rule_tester_work() {
        let mut settings = AppSettings::default();
        assert!(is_supported_file(&PathBuf::from("C:\\demo\\main.rs"), &settings).is_some());
        assert!(is_supported_file(&PathBuf::from("C:\\demo\\doc.pdf"), &settings).is_some());

        settings.exclusion_profile = "documents_only".into();
        assert!(matches!(
            check_file_support(&PathBuf::from("C:\\demo\\main.rs"), &settings),
            FileSupportCheck::Unsupported { .. }
        ));
        assert!(matches!(
            check_file_support(&PathBuf::from("C:\\demo\\doc.pdf"), &settings),
            FileSupportCheck::Supported {
                category: "pdf",
                ..
            }
        ));
        assert!(should_skip_system_dirs(&settings));

        let r = test_path_against_settings("C:\\Windows\\System32\\not.txt", &settings);
        assert!(!r.included);
        assert_eq!(r.matched_rule, "system_dir");

        let r = test_path_against_settings("D:\\Belgeler\\rapor.pdf", &settings);
        assert!(r.included);
        assert_eq!(r.category.as_deref(), Some("pdf"));

        let r = test_path_against_settings("D:\\Proje\\main.rs", &settings);
        assert!(!r.included);
        assert_eq!(r.matched_rule, "profile_documents_only");

        let r = test_path_against_settings("D:\\Belgeler\\video.mp4", &settings);
        assert!(!r.included);
        assert!(r.reason.contains("Hariç tutulan uzantı"));

        let r = test_path_against_settings("D:\\logs\\app.txt", &settings);
        assert!(!r.included);
        assert_eq!(r.matched_rule, "arch_exclude");

        let r = test_path_against_settings("rapor.pdf", &settings);
        assert!(!r.included);
        assert_eq!(r.matched_rule, "invalid");
    }
}
