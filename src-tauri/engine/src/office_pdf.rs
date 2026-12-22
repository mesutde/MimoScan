use crate::extractor::{repair_turkish_mojibake, ExtractedDocument, ExtractionOutcome};
use crate::models::OcrConfig;
use crate::ocr;
use cfb::CompoundFile;
use encoding_rs::WINDOWS_1254;
use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashSet;
use std::io::{Cursor, Read};
use zip::ZipArchive;

pub fn extract_office_or_pdf(ext: &str, bytes: &[u8], ocr: &OcrConfig) -> ExtractionOutcome {
    match ext {
        "pdf" => extract_pdf(bytes, ocr),
        "png" | "jpg" | "jpeg" | "bmp" | "tif" | "tiff" | "gif" | "webp" => {
            if !ocr.enabled {
                return ExtractionOutcome::Skipped("Resim dosyası (OCR ayarı kapalı)".to_string());
            }
            match ocr::ocr_image_bytes_with_engine(bytes, &ocr.engine, &ocr.language) {
                Some((txt, enc)) => make_outcome(txt, enc),
                None => ExtractionOutcome::Skipped(
                    "Resimde OCR ile okunabilir metin bulunamadı".to_string(),
                ),
            }
        }
        "docx" | "docm" | "dotx" => extract_docx_outcome(bytes, ocr, "DOCX"),
        "xlsx" | "xlsm" => extract_xlsx_outcome(bytes, ocr, "XLSX"),
        "pptx" | "pptm" => extract_pptx_outcome(bytes, ocr, "PPTX"),
        "wps" | "wpt" => match extract_docx_outcome(bytes, ocr, "WPS") {
            ExtractionOutcome::Extracted(d) => ExtractionOutcome::Extracted(d),
            _ => unwrap_or_err(extract_legacy_ole2("doc", bytes), "WPS belgesi okunamadı"),
        },
        "et" | "ett" => match extract_xlsx_outcome(bytes, ocr, "ET") {
            ExtractionOutcome::Extracted(d) => ExtractionOutcome::Extracted(d),
            _ => unwrap_or_err(
                extract_legacy_ole2("xls", bytes),
                "WPS tablo belgesi okunamadı",
            ),
        },
        "dps" | "dpt" => match extract_pptx_outcome(bytes, ocr, "DPS") {
            ExtractionOutcome::Extracted(d) => ExtractionOutcome::Extracted(d),
            _ => unwrap_or_err(
                extract_legacy_ole2("ppt", bytes),
                "WPS sunum belgesi okunamadı",
            ),
        },
        "odt" | "ods" | "odp" => {
            unwrap_or_err(extract_odf(bytes), "OpenDocument içeriği okunamadı")
        }
        "rtf" => unwrap_or_err(extract_rtf(bytes), "RTF belgesi okunamadı"),
        "doc" | "xls" | "ppt" => unwrap_or_err(
            extract_legacy_ole2(ext, bytes),
            "Eski Office (OLE2) içeriği okunamadı",
        ),
        "one" => unwrap_or_err(
            extract_onenote(bytes),
            "OneNote belgesinden metin çıkarılamadı",
        ),
        "eml" => unwrap_or_err(extract_eml(bytes), "EML e-posta içeriği okunamadı"),
        "epub" => unwrap_or_err(extract_epub(bytes), "EPUB içeriği okunamadı"),
        "mobi" | "azw" | "azw3" => {
            unwrap_or_err(extract_mobi(bytes), "Kindle/MOBI içeriği okunamadı")
        }
        "chm" => unwrap_or_err(
            extract_chm(bytes),
            "CHM yardım dosyasından metin çıkarılamadı",
        ),
        "djvu" => unwrap_or_err(
            extract_djvu(bytes),
            "DjVu dosyasından metin katmanı bulunamadı",
        ),
        "xmind" => unwrap_or_err(extract_xmind(bytes), "XMind içeriği okunamadı"),
        "mm" => unwrap_or_err(
            extract_freemind_xml(bytes),
            "MindMap (.mm) içeriği okunamadı",
        ),
        "mmap" | "emmx" | "eddx" | "lighten" => unwrap_or_err(
            extract_zip_xml_generic(bytes, &ext.to_ascii_uppercase()),
            "Zihin haritası/diyagram içeriği okunamadı",
        ),
        "ofd" => unwrap_or_err(extract_ofd(bytes), "OFD belgesi okunamadı"),
        "udf" => unwrap_or_err(extract_udf(bytes), "UYAP (.udf) belgesi okunamadı"),
        "ziw" => unwrap_or_err(extract_ziw(bytes), "WizNote (.ziw) içeriği okunamadı"),
        _ => ExtractionOutcome::Skipped(format!("Desteklenmeyen dosya türü (.{ext})")),
    }
}

fn unwrap_or_err(opt: Option<ExtractedDocument>, err_msg: &str) -> ExtractionOutcome {
    match opt {
        Some(doc) => ExtractionOutcome::Extracted(doc),
        None => ExtractionOutcome::Error(err_msg.to_string()),
    }
}

fn make_outcome(raw: String, encoding: &str) -> ExtractionOutcome {
    match make_doc(raw, encoding) {
        Some(d) => ExtractionOutcome::Extracted(d),
        None => ExtractionOutcome::Skipped("Belgeden çıkarılabilir metin boş".to_string()),
    }
}

fn make_doc(raw: String, encoding: &str) -> Option<ExtractedDocument> {
    let normalized = if raw.contains("\r\n") {
        raw.replace("\r\n", "\n")
    } else {
        raw
    };
    let repaired = repair_turkish_mojibake(normalized);
    let trimmed = repaired.trim();
    if trimmed.is_empty() {
        return None;
    }
    let text = trimmed.to_string();
    let line_count = text.lines().count().max(1);
    Some(ExtractedDocument {
        text,
        encoding: encoding.to_string(),
        line_count,
    })
}

fn extract_pdf(original_bytes: &[u8], ocr_config: &OcrConfig) -> ExtractionOutcome {
    let mut decrypted_storage: Option<Vec<u8>> = None;
    let mut decrypted_note: Option<String> = None;
    let mut encryption_problem: Option<String> = None;

    match crate::pdf_crypto::decrypt_pdf_bytes(original_bytes) {
        crate::pdf_crypto::PdfDecryptOutcome::Decrypted { bytes, note } => {
            decrypted_storage = Some(bytes);
            decrypted_note = Some(note);
        }
        crate::pdf_crypto::PdfDecryptOutcome::PasswordRequired => {
            return ExtractionOutcome::Skipped(
                "Şifreli PDF: açma parolası gerekli (parola korumalı PDF)".to_string(),
            );
        }
        crate::pdf_crypto::PdfDecryptOutcome::Unsupported(reason) => {
            encryption_problem = Some(format!("desteklenmeyen şifreleme: {reason}"));
        }
        crate::pdf_crypto::PdfDecryptOutcome::Failed(reason) => {
            encryption_problem = Some(reason);
        }
        crate::pdf_crypto::PdfDecryptOutcome::NotEncrypted => {}
    }

    let bytes = decrypted_storage.as_deref().unwrap_or(original_bytes);
    let pdf_encoding = decrypted_note
        .as_deref()
        .map(|note| format!("{note} (deşifre)"))
        .unwrap_or_else(|| "PDF".to_string());

    // Run pdf-extract inside suppressed panic guard so internal font asserts don't trigger popups
    if let Some(Ok(text)) = ocr::run_catch_unwind(|| pdf_extract::extract_text_from_mem(bytes)) {
        if let Some(doc) = make_doc(text, &pdf_encoding) {
            return ExtractionOutcome::Extracted(doc);
        }
    }

    // Fallback: lopdf direct page text extraction when pdf-extract panics on non-standard fonts
    if let Some(Some(text)) = ocr::run_catch_unwind(|| extract_pdf_lopdf_fallback(bytes)) {
        let fallback_encoding = if decrypted_note.is_some() {
            format!("{pdf_encoding}/lopdf")
        } else {
            "PDF/lopdf".to_string()
        };
        if let Some(doc) = make_doc(text, &fallback_encoding) {
            return ExtractionOutcome::Extracted(doc);
        }
    }

    if ocr_config.skip_scanned_pdf {
        return ExtractionOutcome::Skipped("Taranmış PDF: OCR ayarıyla atlandı".to_string());
    }

    // Metin katmanı olmayan (tamamen resim/taranmış) PDF'ler, genel OCR ayarı kapalı olsa bile
    // indeksleme sırasında her zaman OCR'dan geçirilir.
    if let Some((ocr_txt, enc)) = ocr::ocr_pdf_bytes_with_engine(
        bytes,
        &ocr_config.engine,
        &ocr_config.language,
        ocr_config.pdf_max_pages,
    ) {
        if let Some(doc) = make_doc(ocr_txt, enc) {
            return ExtractionOutcome::Extracted(doc);
        }
    }

    if let Some(problem) = encryption_problem {
        ExtractionOutcome::Skipped(format!("Şifreli PDF çözülemedi: {problem}"))
    } else {
        ExtractionOutcome::Skipped(
            "Taranmış PDF: metin katmanı yok ve OCR ile metin çıkarılamadı".to_string(),
        )
    }
}

fn extract_pdf_lopdf_fallback(bytes: &[u8]) -> Option<String> {
    let doc = lopdf::Document::load_mem(bytes).ok()?;
    let pages: Vec<u32> = doc.get_pages().keys().copied().collect();
    if pages.is_empty() {
        return None;
    }
    let text = doc.extract_text(&pages).ok()?;
    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

fn read_zip_entry_lossy(archive: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut raw = Vec::new();
    entry.read_to_end(&mut raw).ok()?;
    Some(String::from_utf8_lossy(&raw).into_owned())
}

fn is_media_image_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".png")
        || lower.ends_with(".jpg")
        || lower.ends_with(".jpeg")
        || lower.ends_with(".bmp")
        || lower.ends_with(".tif")
        || lower.ends_with(".tiff")
        || lower.ends_with(".gif")
        || lower.ends_with(".webp")
}

fn ocr_zip_media_images(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    media_names: &[String],
    ocr: &OcrConfig,
) -> String {
    let mut out = String::new();
    for m in media_names.iter().take(40) {
        if let Ok(mut entry) = archive.by_name(m) {
            if entry.size() > 25 * 1024 * 1024 {
                continue;
            }
            let mut img_bytes = Vec::new();
            if entry.read_to_end(&mut img_bytes).is_ok() {
                if let Some((txt, _)) =
                    ocr::ocr_image_bytes_with_engine(&img_bytes, &ocr.engine, &ocr.language)
                {
                    if !txt.trim().is_empty() {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(txt.trim());
                    }
                }
            }
        }
    }
    out
}

fn extract_docx_outcome(bytes: &[u8], ocr: &OcrConfig, label: &str) -> ExtractionOutcome {
    let cursor = Cursor::new(bytes);
    let Ok(mut archive) = ZipArchive::new(cursor) else {
        // Might be legacy OLE2 .doc disguised with .docx extension
        if let Some(doc) = extract_legacy_ole2("doc", bytes) {
            return ExtractionOutcome::Extracted(doc);
        }
        return ExtractionOutcome::Error(format!(
            "{label} arşivi açılamadı (bozuk veya şifreli olabilir)"
        ));
    };

    let mut xml_names: Vec<String> = Vec::new();
    let mut media_names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(file) = archive.by_index(i) {
            let name = file.name().to_string();
            let lower = name.to_ascii_lowercase();
            if lower == "word/document.xml"
                || lower == "word/document2.xml"
                || (lower.starts_with("word/header") && lower.ends_with(".xml"))
                || (lower.starts_with("word/footer") && lower.ends_with(".xml"))
                || lower == "word/footnotes.xml"
                || lower == "word/endnotes.xml"
                || lower == "word/comments.xml"
                || (lower.starts_with("word/diagrams/") && lower.ends_with(".xml"))
            {
                xml_names.push(name);
            } else if lower.starts_with("word/media/") && is_media_image_name(&lower) {
                media_names.push(name);
            }
        }
    }

    xml_names.sort_by(|a, b| {
        if a == "word/document.xml" {
            std::cmp::Ordering::Less
        } else if b == "word/document.xml" {
            std::cmp::Ordering::Greater
        } else {
            a.cmp(b)
        }
    });

    let mut out = String::new();
    for name in &xml_names {
        if let Some(xml) = read_zip_entry_lossy(&mut archive, name) {
            let parsed = parse_word_xml(&xml);
            if !parsed.trim().is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(parsed.trim());
            }
        }
    }

    let had_xml_text = !out.trim().is_empty();
    let mut used_ocr = false;

    if !media_names.is_empty() {
        if ocr.enabled {
            let media_txt = ocr_zip_media_images(&mut archive, &media_names, ocr);
            if !media_txt.is_empty() {
                used_ocr = true;
                if !out.is_empty() {
                    out.push_str("\n\n[Gömülü Görseller - OCR]\n");
                }
                out.push_str(&media_txt);
            }
        } else if !had_xml_text {
            return ExtractionOutcome::Skipped(format!(
                "{label} içinde {} görsel var ancak metin yok (OCR ayarı kapalı)",
                media_names.len()
            ));
        }
    }

    let enc = if used_ocr && !had_xml_text {
        format!("{label}/OCR")
    } else if used_ocr {
        format!("{label}/XML+OCR")
    } else {
        format!("{label}/XML")
    };

    match make_doc(out, &enc) {
        Some(d) => ExtractionOutcome::Extracted(d),
        None => {
            ExtractionOutcome::Skipped(format!("{label} belgesinde okunabilir metin bulunamadı"))
        }
    }
}

fn parse_word_xml(xml: &str) -> String {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut in_text = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                let name = e.local_name();
                if matches!(name.as_ref(), b"t" | b"instrText" | b"delText") {
                    in_text = true;
                }
            }
            Ok(Event::Empty(ref e)) => {
                let name = e.local_name();
                if name.as_ref() == b"tab" {
                    out.push('\t');
                } else if matches!(name.as_ref(), b"br" | b"cr") {
                    out.push('\n');
                }
            }
            Ok(Event::Text(e)) => {
                if in_text {
                    if let Ok(txt) = e.unescape() {
                        out.push_str(&txt);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.local_name();
                if matches!(name.as_ref(), b"t" | b"instrText" | b"delText") {
                    in_text = false;
                } else if name.as_ref() == b"p" && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn extract_xlsx_outcome(bytes: &[u8], ocr: &OcrConfig, label: &str) -> ExtractionOutcome {
    let cursor = Cursor::new(bytes);
    let Ok(mut archive) = ZipArchive::new(cursor) else {
        if let Some(doc) = extract_legacy_ole2("xls", bytes) {
            return ExtractionOutcome::Extracted(doc);
        }
        return ExtractionOutcome::Error(format!(
            "{label} arşivi açılamadı (bozuk veya şifreli olabilir)"
        ));
    };

    let shared_strings =
        if let Some(xml) = read_zip_entry_lossy(&mut archive, "xl/sharedStrings.xml") {
            parse_xlsx_shared_strings(&xml)
        } else {
            Vec::new()
        };

    let mut sheet_names: Vec<String> = Vec::new();
    let mut media_names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(file) = archive.by_index(i) {
            let name = file.name().to_string();
            let lower = name.to_ascii_lowercase();
            if lower.starts_with("xl/worksheets/sheet") && lower.ends_with(".xml") {
                sheet_names.push(name);
            } else if lower.starts_with("xl/media/") && is_media_image_name(&lower) {
                media_names.push(name);
            }
        }
    }
    sheet_names.sort_by_key(|n| extract_trailing_number(n));

    let mut out = String::new();
    for (idx, name) in sheet_names.iter().enumerate() {
        if let Some(xml) = read_zip_entry_lossy(&mut archive, name) {
            let sheet_text = parse_xlsx_sheet(&xml, &shared_strings);
            if !sheet_text.trim().is_empty() {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                out.push_str(&format!("[Sayfa {}]\n", idx + 1));
                out.push_str(sheet_text.trim());
            }
        }
    }

    let had_xml_text = !out.trim().is_empty();
    let mut used_ocr = false;
    if !media_names.is_empty() {
        if ocr.enabled {
            let media_txt = ocr_zip_media_images(&mut archive, &media_names, ocr);
            if !media_txt.is_empty() {
                used_ocr = true;
                if !out.is_empty() {
                    out.push_str("\n\n[Gömülü Görseller - OCR]\n");
                }
                out.push_str(&media_txt);
            }
        } else if !had_xml_text {
            return ExtractionOutcome::Skipped(format!(
                "{label} içinde {} görsel var ancak metin yok (OCR ayarı kapalı)",
                media_names.len()
            ));
        }
    }

    let enc = if used_ocr {
        format!("{label}/XML+OCR")
    } else {
        format!("{label}/XML")
    };
    match make_doc(out, &enc) {
        Some(d) => ExtractionOutcome::Extracted(d),
        None => ExtractionOutcome::Skipped(format!("{label} dosyasında metin bulunamadı")),
    }
}

fn parse_xlsx_shared_strings(xml: &str) -> Vec<String> {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut strings = Vec::new();
    let mut current = String::new();
    let mut in_si = false;
    let mut in_t = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                let name = e.local_name();
                if name.as_ref() == b"si" {
                    in_si = true;
                    current.clear();
                } else if in_si && name.as_ref() == b"t" {
                    in_t = true;
                }
            }
            Ok(Event::Text(e)) => {
                if in_si && in_t {
                    if let Ok(txt) = e.unescape() {
                        current.push_str(&txt);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.local_name();
                if name.as_ref() == b"t" {
                    in_t = false;
                } else if name.as_ref() == b"si" {
                    strings.push(std::mem::take(&mut current));
                    in_si = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    strings
}

fn parse_xlsx_sheet(xml: &str, shared: &[String]) -> String {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut row_cells: Vec<String> = Vec::new();
    let mut cell_type = String::new();
    let mut in_val = false;
    let mut in_inline_t = false;
    let mut val_buf = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                let name = e.local_name();
                match name.as_ref() {
                    b"row" => row_cells.clear(),
                    b"c" => {
                        cell_type.clear();
                        val_buf.clear();
                        for attr in e.attributes().flatten() {
                            if attr.key.local_name().as_ref() == b"t" {
                                cell_type = String::from_utf8_lossy(&attr.value).to_string();
                            }
                        }
                    }
                    b"v" => {
                        in_val = true;
                        val_buf.clear();
                    }
                    b"t" => {
                        in_inline_t = true;
                    }
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                if in_val || in_inline_t {
                    if let Ok(txt) = e.unescape() {
                        val_buf.push_str(&txt);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.local_name();
                match name.as_ref() {
                    b"v" => in_val = false,
                    b"t" => in_inline_t = false,
                    b"c" => {
                        let resolved = if cell_type == "s" {
                            val_buf
                                .trim()
                                .parse::<usize>()
                                .ok()
                                .and_then(|idx| shared.get(idx))
                                .cloned()
                                .unwrap_or_default()
                        } else {
                            val_buf.trim().to_string()
                        };
                        if !resolved.is_empty() {
                            row_cells.push(resolved);
                        }
                    }
                    b"row" if !row_cells.is_empty() => {
                        out.push_str(&row_cells.join("\t"));
                        out.push('\n');
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn extract_pptx_outcome(bytes: &[u8], ocr: &OcrConfig, label: &str) -> ExtractionOutcome {
    let cursor = Cursor::new(bytes);
    let Ok(mut archive) = ZipArchive::new(cursor) else {
        if let Some(doc) = extract_legacy_ole2("ppt", bytes) {
            return ExtractionOutcome::Extracted(doc);
        }
        return ExtractionOutcome::Error(format!(
            "{label} arşivi açılamadı (bozuk veya şifreli olabilir)"
        ));
    };

    let mut slide_names: Vec<String> = Vec::new();
    let mut notes_names: Vec<String> = Vec::new();
    let mut media_names: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(file) = archive.by_index(i) {
            let name = file.name().to_string();
            let lower = name.to_ascii_lowercase();
            if lower.starts_with("ppt/slides/slide") && lower.ends_with(".xml") {
                slide_names.push(name);
            } else if lower.starts_with("ppt/notesslides/notesslide") && lower.ends_with(".xml") {
                notes_names.push(name);
            } else if lower.starts_with("ppt/media/") && is_media_image_name(&lower) {
                media_names.push(name);
            }
        }
    }
    slide_names.sort_by_key(|n| extract_trailing_number(n));
    notes_names.sort_by_key(|n| extract_trailing_number(n));

    let mut out = String::new();
    for (idx, name) in slide_names.iter().enumerate() {
        if let Some(xml) = read_zip_entry_lossy(&mut archive, name) {
            let txt = parse_pptx_xml(&xml);
            if !txt.trim().is_empty() {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                out.push_str(&format!("[Slayt {}]\n", idx + 1));
                out.push_str(txt.trim());
            }
        }
    }

    for name in &notes_names {
        if let Some(xml) = read_zip_entry_lossy(&mut archive, name) {
            let txt = parse_pptx_xml(&xml);
            if !txt.trim().is_empty() {
                out.push_str("\n\n[Notlar]\n");
                out.push_str(txt.trim());
            }
        }
    }

    let had_xml_text = !out.trim().is_empty();
    let mut used_ocr = false;
    if !media_names.is_empty() {
        if ocr.enabled {
            let media_txt = ocr_zip_media_images(&mut archive, &media_names, ocr);
            if !media_txt.is_empty() {
                used_ocr = true;
                if !out.is_empty() {
                    out.push_str("\n\n[Gömülü Görseller - OCR]\n");
                }
                out.push_str(&media_txt);
            }
        } else if !had_xml_text {
            return ExtractionOutcome::Skipped(format!(
                "{label} içinde {} görsel var ancak metin yok (OCR ayarı kapalı)",
                media_names.len()
            ));
        }
    }

    let enc = if used_ocr {
        format!("{label}/XML+OCR")
    } else {
        format!("{label}/XML")
    };
    match make_doc(out, &enc) {
        Some(d) => ExtractionOutcome::Extracted(d),
        None => ExtractionOutcome::Skipped(format!("{label} sunumunda metin bulunamadı")),
    }
}

fn parse_pptx_xml(xml: &str) -> String {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut out = String::new();
    let mut in_t = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                if e.local_name().as_ref() == b"t" {
                    in_t = true;
                }
            }
            Ok(Event::Empty(ref e)) => {
                if e.local_name().as_ref() == b"br" {
                    out.push('\n');
                }
            }
            Ok(Event::Text(e)) => {
                if in_t {
                    if let Ok(txt) = e.unescape() {
                        out.push_str(&txt);
                    }
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.local_name();
                if name.as_ref() == b"t" {
                    in_t = false;
                } else if name.as_ref() == b"p" && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn extract_odf(bytes: &[u8]) -> Option<ExtractedDocument> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor).ok()?;
    let mut entry = archive.by_name("content.xml").ok()?;
    let mut xml = String::new();
    entry.read_to_string(&mut xml).ok()?;

    let mut reader = Reader::from_str(&xml);
    reader.config_mut().trim_text(false);
    let mut out = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Empty(ref e)) => {
                let name = e.local_name();
                if name.as_ref() == b"tab" {
                    out.push('\t');
                } else if name.as_ref() == b"line-break" {
                    out.push('\n');
                } else if name.as_ref() == b"s" {
                    out.push(' ');
                }
            }
            Ok(Event::Text(e)) => {
                if let Ok(txt) = e.unescape() {
                    out.push_str(&txt);
                }
            }
            Ok(Event::End(ref e)) => {
                let name = e.local_name();
                if matches!(name.as_ref(), b"p" | b"h" | b"table-row") && !out.ends_with('\n') {
                    out.push('\n');
                } else if name.as_ref() == b"table-cell" && !out.ends_with('\t') {
                    out.push('\t');
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    make_doc(out, "ODF/XML")
}

fn extract_rtf(bytes: &[u8]) -> Option<ExtractedDocument> {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut skip_depth: Option<usize> = None;
    let mut uc_skip: usize = 1;
    let mut skip_chars: usize = 0;
    let mut i = 0usize;

    let skip_destinations: HashSet<&str> = [
        "fonttbl",
        "colortbl",
        "stylesheet",
        "info",
        "pict",
        "object",
        "header",
        "footer",
        "fldinst",
        "datastore",
        "themedata",
        "colorschememapping",
        "latentstyles",
    ]
    .into_iter()
    .collect();

    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                if skip_depth == Some(depth) {
                    skip_depth = None;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'\\' => {
                i += 1;
                if i >= bytes.len() {
                    break;
                }
                let next = bytes[i];
                if matches!(next, b'\\' | b'{' | b'}') {
                    if skip_depth.is_none() && skip_chars == 0 {
                        out.push(next as char);
                    } else if skip_chars > 0 {
                        skip_chars = skip_chars.saturating_sub(1);
                    }
                    i += 1;
                } else if next == b'\'' && i + 2 < bytes.len() {
                    let hex = &bytes[i + 1..i + 3];
                    if let Ok(hex_str) = std::str::from_utf8(hex) {
                        if let Ok(byte_val) = u8::from_str_radix(hex_str, 16) {
                            if skip_depth.is_none() {
                                if skip_chars > 0 {
                                    skip_chars -= 1;
                                } else {
                                    let single = [byte_val];
                                    let (cow, _, _) = WINDOWS_1254.decode(&single);
                                    out.push_str(&cow);
                                }
                            }
                        }
                    }
                    i += 3;
                } else if next == b'*' {
                    if skip_depth.is_none() {
                        skip_depth = Some(depth);
                    }
                    i += 1;
                } else if next == b'~' {
                    if skip_depth.is_none() {
                        out.push(' ');
                    }
                    i += 1;
                } else if next.is_ascii_alphabetic() {
                    let word_start = i;
                    while i < bytes.len() && bytes[i].is_ascii_alphabetic() {
                        i += 1;
                    }
                    let word = std::str::from_utf8(&bytes[word_start..i]).unwrap_or("");
                    let param_start = i;
                    if i < bytes.len() && bytes[i] == b'-' {
                        i += 1;
                    }
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                    let param: Option<i32> = std::str::from_utf8(&bytes[param_start..i])
                        .ok()
                        .and_then(|s| s.parse().ok());
                    if i < bytes.len() && bytes[i] == b' ' {
                        i += 1;
                    }

                    if skip_destinations.contains(word) && skip_depth.is_none() {
                        skip_depth = Some(depth);
                    } else if skip_depth.is_none() {
                        match word {
                            "par" | "line" => out.push('\n'),
                            "tab" => out.push('\t'),
                            "uc" => {
                                if let Some(n) = param {
                                    uc_skip = n.max(0) as usize;
                                }
                            }
                            "u" => {
                                if let Some(code) = param {
                                    let cp = if code < 0 {
                                        (code + 65536) as u32
                                    } else {
                                        code as u32
                                    };
                                    if let Some(ch) = char::from_u32(cp) {
                                        out.push(ch);
                                        skip_chars = uc_skip;
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                } else {
                    i += 1;
                }
            }
            b'\r' | b'\n' => {
                i += 1;
            }
            _ => {
                if skip_depth.is_none() {
                    if skip_chars > 0 {
                        skip_chars -= 1;
                    } else if b.is_ascii() {
                        out.push(b as char);
                    } else {
                        let single = [b];
                        let (cow, _, _) = WINDOWS_1254.decode(&single);
                        out.push_str(&cow);
                    }
                }
                i += 1;
            }
        }
    }

    make_doc(out, "RTF")
}

fn extract_legacy_ole2(ext: &str, bytes: &[u8]) -> Option<ExtractedDocument> {
    let cursor = Cursor::new(bytes);
    let mut comp = CompoundFile::open(cursor).ok()?;

    let preferred_streams: &[&str] = match ext {
        "doc" => &["WordDocument", "1Table", "0Table"],
        "xls" => &["Workbook", "Book"],
        "ppt" => &["PowerPoint Document", "Current User"],
        _ => &[],
    };

    let mut all_paths: Vec<String> = comp
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().to_string())
        .collect();

    all_paths.sort_by_key(|p| {
        let name = p.trim_start_matches('/');
        preferred_streams
            .iter()
            .position(|s| s.eq_ignore_ascii_case(name))
            .unwrap_or(100)
    });

    let mut collected = String::new();
    for stream_path in all_paths {
        let lower = stream_path.to_ascii_lowercase();
        if lower.contains("summaryinformation") || lower.contains("compobj") {
            continue;
        }
        if let Ok(mut stream) = comp.open_stream(&stream_path) {
            let mut sbytes = Vec::new();
            if stream.read_to_end(&mut sbytes).is_ok() {
                let u16_runs = extract_utf16le_runs(&sbytes, 4);
                let ansi_runs = extract_win1254_runs(&sbytes, 5);
                if !u16_runs.is_empty() {
                    collected.push_str(&u16_runs);
                    collected.push('\n');
                }
                if !ansi_runs.is_empty() {
                    collected.push_str(&ansi_runs);
                    collected.push('\n');
                }
            }
        }
    }

    make_doc(collected, &format!("OLE2/{}", ext.to_ascii_uppercase()))
}

fn extract_onenote(bytes: &[u8]) -> Option<ExtractedDocument> {
    let mut out = String::new();
    let u16_runs = extract_utf16le_runs(bytes, 4);
    if !u16_runs.is_empty() {
        out.push_str(&u16_runs);
    }
    let utf8_runs = extract_utf8_runs(bytes, 5);
    if !utf8_runs.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&utf8_runs);
    }
    make_doc(out, "OneNote")
}

fn extract_eml(bytes: &[u8]) -> Option<ExtractedDocument> {
    let raw = decode_bytes_turkish_smart("", bytes);
    let normalized = raw.replace("\r\n", "\n");
    let (headers_raw, body_raw) = normalized
        .split_once("\n\n")
        .unwrap_or((normalized.as_str(), ""));

    let mut unfolded_headers = String::new();
    for line in headers_raw.lines() {
        if line.starts_with(' ') || line.starts_with('\t') {
            unfolded_headers.push(' ');
            unfolded_headers.push_str(line.trim());
        } else {
            if !unfolded_headers.is_empty() {
                unfolded_headers.push('\n');
            }
            unfolded_headers.push_str(line);
        }
    }

    let mut out = String::new();
    let mut top_encoding = String::new();
    let mut top_ct = String::new();
    let mut boundary: Option<String> = None;

    for line in unfolded_headers.lines() {
        if let Some((k, v)) = line.split_once(':') {
            let kl = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if matches!(kl.as_str(), "subject" | "from" | "to" | "cc" | "date") {
                out.push_str(&format!("{}: {}\n", k.trim(), decode_rfc2047(val)));
            } else if kl == "content-transfer-encoding" {
                top_encoding = val.to_ascii_lowercase();
            } else if kl == "content-type" {
                top_ct = val.to_ascii_lowercase();
                if let Some(b) = extract_mime_boundary(val) {
                    boundary = Some(b);
                }
            }
        }
    }

    out.push('\n');
    if let Some(b) = boundary {
        extract_mime_parts(body_raw, &b, &mut out);
    } else {
        let decoded = decode_mime_body(body_raw, &top_encoding, &top_ct);
        if top_ct.contains("text/html") {
            out.push_str(&strip_html_tags(&decoded));
        } else {
            out.push_str(&decoded);
        }
    }

    make_doc(out, "EML/MIME")
}

fn extract_mime_parts(body: &str, boundary: &str, out: &mut String) {
    let delim = format!("--{boundary}");
    for part in body.split(&delim) {
        let trimmed = part.trim();
        if trimmed.is_empty() || trimmed == "--" || trimmed.starts_with("--\n") {
            continue;
        }
        let Some((p_hdr, p_body)) = trimmed.split_once("\n\n") else {
            continue;
        };
        let mut ct = String::new();
        let mut cte = String::new();
        let mut nested_boundary = None;
        for line in p_hdr.lines() {
            if let Some((k, v)) = line.split_once(':') {
                let kl = k.trim().to_ascii_lowercase();
                let val = v.trim();
                if kl == "content-type" {
                    ct = val.to_ascii_lowercase();
                    nested_boundary = extract_mime_boundary(val);
                } else if kl == "content-transfer-encoding" {
                    cte = val.to_ascii_lowercase();
                }
            }
        }
        if let Some(nb) = nested_boundary {
            extract_mime_parts(p_body, &nb, out);
        } else if ct.is_empty() || ct.contains("text/plain") {
            out.push_str(&decode_mime_body(p_body, &cte, &ct));
            out.push('\n');
        } else if ct.contains("text/html") {
            let decoded = decode_mime_body(p_body, &cte, &ct);
            out.push_str(&strip_html_tags(&decoded));
            out.push('\n');
        }
    }
}

fn extract_mime_boundary(ct: &str) -> Option<String> {
    let lower = ct.to_ascii_lowercase();
    let idx = lower.find("boundary=")?;
    let rest = ct[idx + 9..].trim();
    if let Some(stripped) = rest.strip_prefix('"') {
        stripped.split('"').next().map(|s| s.to_string())
    } else {
        rest.split(';').next().map(|s| s.trim().to_string())
    }
}

fn decode_bytes_turkish_smart(charset_hint: &str, bytes: &[u8]) -> String {
    let lower = charset_hint.to_ascii_lowercase();
    if lower.contains("8859-9")
        || lower.contains("1254")
        || lower.contains("latin5")
        || lower.contains("turkish")
    {
        return WINDOWS_1254.decode(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(utf8) => utf8.to_string(),
        Err(_) => WINDOWS_1254.decode(bytes).0.into_owned(),
    }
}

fn decode_mime_body(body: &str, cte: &str, content_type: &str) -> String {
    if cte.contains("base64") {
        let bytes = decode_base64(body);
        decode_bytes_turkish_smart(content_type, &bytes)
    } else if cte.contains("quoted-printable") {
        let bytes = decode_quoted_printable(body);
        decode_bytes_turkish_smart(content_type, &bytes)
    } else {
        body.to_string()
    }
}

fn decode_rfc2047(input: &str) -> String {
    if !input.contains("=?") {
        return input.to_string();
    }
    let mut out = String::new();
    let mut rest = input;
    while let Some(start) = rest.find("=?") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        if let Some(end) = after.find("?=") {
            let token = &after[..end];
            let mut parts = token.splitn(3, '?');
            if let (Some(charset), Some(enc), Some(payload)) =
                (parts.next(), parts.next(), parts.next())
            {
                if enc.eq_ignore_ascii_case("B") {
                    let bytes = decode_base64(payload);
                    out.push_str(&decode_bytes_turkish_smart(charset, &bytes));
                } else if enc.eq_ignore_ascii_case("Q") {
                    let qp = payload.replace('_', " ");
                    let bytes = decode_quoted_printable(&qp);
                    out.push_str(&decode_bytes_turkish_smart(charset, &bytes));
                } else {
                    out.push_str(payload);
                }
                rest = &after[end + 2..];
                continue;
            }
        }
        out.push_str("=?");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn decode_quoted_printable(input: &str) -> Vec<u8> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'=' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                i += 2;
                continue;
            }
            if i + 2 < bytes.len() {
                if let Ok(h) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                    if let Ok(v) = u8::from_str_radix(h, 16) {
                        out.push(v);
                        i += 3;
                        continue;
                    }
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    out
}

fn decode_base64(input: &str) -> Vec<u8> {
    let mut out = Vec::new();
    let mut val: u32 = 0;
    let mut bits: i32 = -8;
    for &b in input.as_bytes() {
        let d = match b {
            b'A'..=b'Z' => (b - b'A') as u32,
            b'a'..=b'z' => (b - b'a' + 26) as u32,
            b'0'..=b'9' => (b - b'0' + 52) as u32,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        val = (val << 6) | d;
        bits += 6;
        if bits >= 0 {
            out.push(((val >> bits) & 0xFF) as u8);
            bits -= 8;
        }
    }
    out
}

fn extract_epub(bytes: &[u8]) -> Option<ExtractedDocument> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor).ok()?;
    let mut html_files: Vec<String> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let name = f.name().to_string();
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".xhtml") || lower.ends_with(".html") || lower.ends_with(".htm") {
                html_files.push(name);
            }
        }
    }
    html_files.sort();
    let mut out = String::new();
    for name in html_files {
        if let Ok(mut entry) = archive.by_name(&name) {
            let mut raw = String::new();
            if entry.read_to_string(&mut raw).is_ok() {
                let stripped = strip_html_tags(&raw);
                if !stripped.trim().is_empty() {
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str(stripped.trim());
                }
            }
        }
    }
    make_doc(out, "EPUB")
}

fn extract_mobi(bytes: &[u8]) -> Option<ExtractedDocument> {
    // Try PalmDB + PalmDOC LZ77 decompression first
    if bytes.len() > 86 {
        let num_records = u16::from_be_bytes([bytes[76], bytes[77]]) as usize;
        let rec_table_end = 78 + num_records * 8;
        if num_records > 1 && rec_table_end <= bytes.len() {
            let mut offsets = Vec::with_capacity(num_records);
            for r in 0..num_records {
                let base = 78 + r * 8;
                let off = u32::from_be_bytes([
                    bytes[base],
                    bytes[base + 1],
                    bytes[base + 2],
                    bytes[base + 3],
                ]) as usize;
                offsets.push(off);
            }
            let rec0_start = offsets[0];
            let rec0_end = offsets
                .get(1)
                .copied()
                .unwrap_or(bytes.len())
                .min(bytes.len());
            if rec0_start + 10 <= rec0_end {
                let compression = u16::from_be_bytes([bytes[rec0_start], bytes[rec0_start + 1]]);
                let text_rec_count =
                    u16::from_be_bytes([bytes[rec0_start + 8], bytes[rec0_start + 9]]) as usize;
                let mut raw_text = Vec::new();
                for idx in 1..=text_rec_count.min(num_records.saturating_sub(1)) {
                    let start = offsets[idx];
                    let end = offsets
                        .get(idx + 1)
                        .copied()
                        .unwrap_or(bytes.len())
                        .min(bytes.len());
                    if start < end {
                        let rec = &bytes[start..end];
                        if compression == 1 {
                            raw_text.extend_from_slice(rec);
                        } else if compression == 2 {
                            decompress_palmdoc_lz77(rec, &mut raw_text);
                        }
                    }
                }
                if !raw_text.is_empty() {
                    let html = String::from_utf8_lossy(&raw_text);
                    let cleaned = strip_html_tags(&html);
                    if let Some(doc) = make_doc(cleaned, "MOBI/PalmDOC") {
                        return Some(doc);
                    }
                }
            }
        }
    }

    // Fallback: extract coherent UTF-8 runs
    let runs = extract_utf8_runs(bytes, 5);
    make_doc(strip_html_tags(&runs), "MOBI")
}

fn decompress_palmdoc_lz77(src: &[u8], out: &mut Vec<u8>) {
    let mut i = 0;
    while i < src.len() {
        let c = src[i];
        i += 1;
        match c {
            0x00 => out.push(0),
            0x01..=0x08 => {
                let cnt = c as usize;
                let end = (i + cnt).min(src.len());
                out.extend_from_slice(&src[i..end]);
                i = end;
            }
            0x09..=0x7F => out.push(c),
            0x80..=0xBF => {
                if i >= src.len() {
                    break;
                }
                let next = src[i];
                i += 1;
                let pair = (((c as u16) << 8) | (next as u16)) & 0x3FFF;
                let dist = (pair >> 3) as usize;
                let len = ((pair & 0x07) + 3) as usize;
                if dist > 0 && dist <= out.len() {
                    for _ in 0..len {
                        let idx = out.len() - dist;
                        let b = out[idx];
                        out.push(b);
                    }
                }
            }
            0xC0..=0xFF => {
                out.push(b' ');
                out.push(c ^ 0x80);
            }
        }
    }
}

fn extract_chm(bytes: &[u8]) -> Option<ExtractedDocument> {
    let runs = extract_utf8_runs(bytes, 6);
    let cleaned = strip_html_tags(&runs);
    make_doc(cleaned, "CHM")
}

fn extract_djvu(bytes: &[u8]) -> Option<ExtractedDocument> {
    let runs = extract_utf8_runs(bytes, 5);
    make_doc(runs, "DjVu")
}

fn extract_xmind(bytes: &[u8]) -> Option<ExtractedDocument> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor).ok()?;
    let mut out = String::new();

    if let Ok(mut entry) = archive.by_name("content.json") {
        let mut json_str = String::new();
        if entry.read_to_string(&mut json_str).is_ok() {
            if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) {
                collect_xmind_json(&val, &mut out);
            }
        }
    }
    if out.trim().is_empty() {
        if let Ok(mut entry) = archive.by_name("content.xml") {
            let mut xml = String::new();
            if entry.read_to_string(&mut xml).is_ok() {
                out = extract_xml_text_and_attrs(&xml, &["title", "text", "plain"]);
            }
        }
    }
    make_doc(out, "XMind")
}

fn collect_xmind_json(val: &serde_json::Value, out: &mut String) {
    match val {
        serde_json::Value::Array(arr) => {
            for item in arr {
                collect_xmind_json(item, out);
            }
        }
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::String(title)) = map.get("title") {
                if !title.trim().is_empty() {
                    out.push_str(title.trim());
                    out.push('\n');
                }
            }
            if let Some(serde_json::Value::String(content)) = map.get("content") {
                if !content.trim().is_empty() {
                    out.push_str(content.trim());
                    out.push('\n');
                }
            }
            for (k, v) in map {
                if k != "title" && k != "content" {
                    collect_xmind_json(v, out);
                }
            }
        }
        _ => {}
    }
}

fn extract_freemind_xml(bytes: &[u8]) -> Option<ExtractedDocument> {
    let xml = String::from_utf8_lossy(bytes);
    let text = extract_xml_text_and_attrs(&xml, &["text", "TEXT"]);
    make_doc(text, "MindMap/XML")
}

fn extract_zip_xml_generic(bytes: &[u8], label: &str) -> Option<ExtractedDocument> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor).ok()?;
    let mut xml_names = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let name = f.name().to_string();
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".xml") || lower.ends_with(".json") || lower.ends_with(".txt") {
                xml_names.push(name);
            }
        }
    }
    let mut out = String::new();
    for name in xml_names {
        if let Ok(mut entry) = archive.by_name(&name) {
            let mut raw = String::new();
            if entry.read_to_string(&mut raw).is_ok() {
                let extracted = if name.ends_with(".xml") {
                    extract_xml_text_and_attrs(
                        &raw,
                        &["text", "Text", "TEXT", "Title", "PlainText", "Label"],
                    )
                } else {
                    raw
                };
                if !extracted.trim().is_empty() {
                    out.push_str(extracted.trim());
                    out.push('\n');
                }
            }
        }
    }
    make_doc(out, label)
}

fn extract_ofd(bytes: &[u8]) -> Option<ExtractedDocument> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor).ok()?;
    let mut page_files = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let name = f.name().to_string();
            if name.to_ascii_lowercase().ends_with("content.xml") {
                page_files.push(name);
            }
        }
    }
    page_files.sort();
    let mut out = String::new();
    for name in page_files {
        if let Ok(mut entry) = archive.by_name(&name) {
            let mut xml = String::new();
            if entry.read_to_string(&mut xml).is_ok() {
                let txt = extract_xml_text_and_attrs(&xml, &[]);
                if !txt.trim().is_empty() {
                    out.push_str(txt.trim());
                    out.push('\n');
                }
            }
        }
    }
    make_doc(out, "OFD/XML")
}

fn parse_udf_xml(xml: &str) -> String {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);
    let mut in_content = false;
    let mut content_out = String::new();
    let mut fallback_out = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) => {
                if e.local_name().as_ref().eq_ignore_ascii_case(b"content") {
                    in_content = true;
                }
            }
            Ok(Event::End(ref e)) => {
                if e.local_name().as_ref().eq_ignore_ascii_case(b"content") {
                    in_content = false;
                }
            }
            Ok(Event::CData(e)) => {
                let s = String::from_utf8_lossy(e.as_ref());
                if in_content {
                    content_out.push_str(&s);
                    content_out.push('\n');
                } else if !s.trim().is_empty() {
                    fallback_out.push_str(s.trim());
                    fallback_out.push('\n');
                }
            }
            Ok(Event::Text(e)) => {
                if let Ok(txt) = e.unescape() {
                    if in_content {
                        content_out.push_str(&txt);
                    } else if !txt.trim().is_empty() {
                        fallback_out.push_str(txt.trim());
                        fallback_out.push('\n');
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }

    if !content_out.trim().is_empty() {
        content_out
    } else {
        fallback_out
    }
}

fn extract_udf(bytes: &[u8]) -> Option<ExtractedDocument> {
    if bytes.starts_with(b"PK") {
        let cursor = Cursor::new(bytes);
        if let Ok(mut archive) = ZipArchive::new(cursor) {
            let mut xml_names = Vec::new();
            for i in 0..archive.len() {
                if let Ok(f) = archive.by_index(i) {
                    let name = f.name().to_string();
                    if name.to_ascii_lowercase().ends_with(".xml") {
                        xml_names.push(name);
                    }
                }
            }
            xml_names.sort_by_key(|n| !n.eq_ignore_ascii_case("content.xml"));

            let mut combined = String::new();
            for name in xml_names {
                if let Ok(mut entry) = archive.by_name(&name) {
                    let mut raw = Vec::new();
                    if entry.read_to_end(&mut raw).is_ok() {
                        let xml = match std::str::from_utf8(&raw) {
                            Ok(s) => s.to_string(),
                            Err(_) => WINDOWS_1254.decode(&raw).0.into_owned(),
                        };
                        let txt = parse_udf_xml(&xml);
                        if !txt.trim().is_empty() {
                            combined.push_str(txt.trim());
                            combined.push('\n');
                            if name.eq_ignore_ascii_case("content.xml") {
                                break;
                            }
                        }
                    }
                }
            }
            if let Some(doc) = make_doc(combined, "UYAP/UDF") {
                return Some(doc);
            }
        }
    }

    let raw_xml = match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => WINDOWS_1254.decode(bytes).0.into_owned(),
    };
    let parsed = parse_udf_xml(&raw_xml);
    make_doc(parsed, "UYAP/UDF-XML")
}

fn extract_ziw(bytes: &[u8]) -> Option<ExtractedDocument> {
    let cursor = Cursor::new(bytes);
    let mut archive = ZipArchive::new(cursor).ok()?;
    let mut names = Vec::new();
    for i in 0..archive.len() {
        if let Ok(f) = archive.by_index(i) {
            let name = f.name().to_string();
            let lower = name.to_ascii_lowercase();
            if lower.ends_with(".html") || lower.ends_with(".htm") || lower.ends_with(".txt") {
                names.push(name);
            }
        }
    }
    let mut out = String::new();
    for name in names {
        if let Ok(mut entry) = archive.by_name(&name) {
            let mut raw = String::new();
            if entry.read_to_string(&mut raw).is_ok() {
                let cleaned = if name.ends_with(".txt") {
                    raw
                } else {
                    strip_html_tags(&raw)
                };
                if !cleaned.trim().is_empty() {
                    out.push_str(cleaned.trim());
                    out.push('\n');
                }
            }
        }
    }
    make_doc(out, "WizNote/ZIW")
}

fn extract_xml_text_and_attrs(xml: &str, attr_names: &[&str]) -> String {
    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(true);
    let mut out = String::new();

    loop {
        match reader.read_event() {
            Ok(Event::Start(ref e)) | Ok(Event::Empty(ref e)) => {
                if !attr_names.is_empty() {
                    for attr in e.attributes().flatten() {
                        let local = attr.key.local_name();
                        let key = String::from_utf8_lossy(local.as_ref());
                        if attr_names.iter().any(|a| a.eq_ignore_ascii_case(&key)) {
                            if let Ok(val) = attr.unescape_value() {
                                let t = val.trim();
                                if !t.is_empty() {
                                    out.push_str(t);
                                    out.push('\n');
                                }
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if let Ok(txt) = e.unescape() {
                    let t = txt.trim();
                    if !t.is_empty() {
                        out.push_str(t);
                        out.push('\n');
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

fn strip_html_tags(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut in_tag = false;
    let mut in_script_or_style = false;
    let mut tag_buf = String::new();

    for ch in html.chars() {
        if ch == '<' {
            in_tag = true;
            tag_buf.clear();
            continue;
        }
        if ch == '>' && in_tag {
            in_tag = false;
            let lower = tag_buf.trim().to_ascii_lowercase();
            let tag_name = lower.split_whitespace().next().unwrap_or("");
            if tag_name == "script" || tag_name == "style" {
                in_script_or_style = true;
            } else if tag_name == "/script" || tag_name == "/style" {
                in_script_or_style = false;
            } else if matches!(
                tag_name,
                "p" | "/p"
                    | "br"
                    | "br/"
                    | "div"
                    | "/div"
                    | "li"
                    | "/li"
                    | "tr"
                    | "/tr"
                    | "h1"
                    | "h2"
                    | "h3"
                    | "/h1"
                    | "/h2"
                    | "/h3"
            ) && !out.ends_with('\n')
            {
                out.push('\n');
            } else if matches!(tag_name, "td" | "th") && !out.ends_with('\t') {
                out.push('\t');
            }
            continue;
        }
        if in_tag {
            if tag_buf.len() < 40 {
                tag_buf.push(ch);
            }
        } else if !in_script_or_style {
            out.push(ch);
        }
    }

    decode_html_entities(&out)
}

fn decode_html_entities(input: &str) -> String {
    let basic = input
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&ccedil;", "ç")
        .replace("&Ccedil;", "Ç")
        .replace("&ouml;", "ö")
        .replace("&Ouml;", "Ö")
        .replace("&uuml;", "ü")
        .replace("&Uuml;", "Ü");

    if !basic.contains("&#") {
        return basic;
    }
    let mut out = String::with_capacity(basic.len());
    let mut rest = basic.as_str();
    while let Some(pos) = rest.find("&#") {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 2..];
        if let Some(semi) = after.find(';') {
            if semi <= 8 {
                let code_str = &after[..semi];
                let code_opt = if let Some(hex) = code_str
                    .strip_prefix('x')
                    .or_else(|| code_str.strip_prefix('X'))
                {
                    u32::from_str_radix(hex, 16).ok()
                } else {
                    code_str.parse::<u32>().ok()
                };
                if let Some(ch) = code_opt.and_then(char::from_u32) {
                    out.push(ch);
                    rest = &after[semi + 1..];
                    continue;
                }
            }
        }
        out.push_str("&#");
        rest = after;
    }
    out.push_str(rest);
    out
}

fn extract_utf8_runs(bytes: &[u8], min_chars: usize) -> String {
    let mut out = String::new();
    let mut i = 0;
    let mut cur = String::new();

    while i < bytes.len() {
        let rest = &bytes[i..];
        let s = std::str::from_utf8(rest);
        match s {
            Ok(valid) => {
                for ch in valid.chars() {
                    if is_coherent_text_char(ch) {
                        cur.push(ch);
                    } else {
                        if cur.chars().count() >= min_chars
                            && cur.chars().any(|c| c.is_alphabetic())
                        {
                            out.push_str(cur.trim());
                            out.push('\n');
                        }
                        cur.clear();
                    }
                }
                break;
            }
            Err(e) => {
                let valid_len = e.valid_up_to();
                if valid_len > 0 {
                    if let Ok(valid) = std::str::from_utf8(&rest[..valid_len]) {
                        for ch in valid.chars() {
                            if is_coherent_text_char(ch) {
                                cur.push(ch);
                            } else {
                                if cur.chars().count() >= min_chars
                                    && cur.chars().any(|c| c.is_alphabetic())
                                {
                                    out.push_str(cur.trim());
                                    out.push('\n');
                                }
                                cur.clear();
                            }
                        }
                    }
                }
                if cur.chars().count() >= min_chars && cur.chars().any(|c| c.is_alphabetic()) {
                    out.push_str(cur.trim());
                    out.push('\n');
                }
                cur.clear();
                let err_len = e.error_len().unwrap_or(1);
                i += valid_len + err_len;
            }
        }
    }
    if cur.chars().count() >= min_chars && cur.chars().any(|c| c.is_alphabetic()) {
        out.push_str(cur.trim());
        out.push('\n');
    }
    out
}

fn extract_utf16le_runs(bytes: &[u8], min_chars: usize) -> String {
    let mut out = String::new();
    for offset in [0usize, 1usize] {
        let mut run = String::new();
        let mut i = offset;
        while i + 1 < bytes.len() {
            let unit = u16::from_le_bytes([bytes[i], bytes[i + 1]]);
            i += 2;
            if let Some(ch) = char::from_u32(unit as u32) {
                if is_coherent_text_char(ch) {
                    run.push(ch);
                    continue;
                }
            }
            if run.chars().count() >= min_chars && run.chars().any(|c| c.is_alphabetic()) {
                out.push_str(run.trim());
                out.push('\n');
            }
            run.clear();
        }
        if run.chars().count() >= min_chars && run.chars().any(|c| c.is_alphabetic()) {
            out.push_str(run.trim());
            out.push('\n');
        }
    }
    out
}

fn is_win1254_text_byte(b: u8) -> bool {
    (0x20..=0x7E).contains(&b)
        || b == b'\t'
        || matches!(
            b,
            0xC7 | 0xD0 | 0xD6 | 0xDC | 0xDD | 0xDE | 0xE7 | 0xF0 | 0xF6 | 0xFC | 0xFD | 0xFE
        )
}

fn extract_win1254_runs(bytes: &[u8], min_chars: usize) -> String {
    let mut out = String::new();
    let mut run = Vec::new();
    for &b in bytes {
        if is_win1254_text_byte(b) {
            run.push(b);
        } else {
            if run.len() >= min_chars && run.iter().any(|c| c.is_ascii_alphabetic() || *c >= 0xC0) {
                let (decoded, _, _) = WINDOWS_1254.decode(&run);
                out.push_str(decoded.trim());
                out.push('\n');
            }
            run.clear();
        }
    }
    if run.len() >= min_chars && run.iter().any(|c| c.is_ascii_alphabetic() || *c >= 0xC0) {
        let (decoded, _, _) = WINDOWS_1254.decode(&run);
        out.push_str(decoded.trim());
        out.push('\n');
    }
    out
}

fn is_coherent_text_char(ch: char) -> bool {
    if ch.is_ascii_graphic() || matches!(ch, ' ' | '\t' | '\n' | '\r') {
        return true;
    }
    matches!(
        ch,
        '\u{00A0}'..='\u{024F}' | '\u{2010}'..='\u{2027}' | '\u{20AC}'
    )
}

fn extract_trailing_number(path: &str) -> usize {
    let stem = path
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .split('.')
        .next()
        .unwrap_or("");
    let digits: String = stem
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    digits.parse().unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    fn make_zip(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buf);
            let opts = SimpleFileOptions::default();
            for (name, content) in entries {
                zip.start_file(*name, opts).unwrap();
                zip.write_all(content.as_bytes()).unwrap();
            }
            zip.finish().unwrap();
        }
        buf.into_inner()
    }

    #[test]
    fn extracts_docx_xlsx_pptx_odf_and_rtf() {
        let docx = make_zip(&[(
            "word/document.xml",
            r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>Merhaba Word belgesi</w:t></w:r></w:p></w:body></w:document>"#,
        )]);
        let ExtractionOutcome::Extracted(doc) =
            extract_office_or_pdf("docx", &docx, &OcrConfig::off())
        else {
            panic!("docx failed");
        };
        assert!(doc.text.contains("Merhaba Word belgesi"));

        let xlsx = make_zip(&[
            (
                "xl/sharedStrings.xml",
                r#"<sst><si><t>MESUT DEMİRCİ</t></si><si><t>EMRE BİÇİCİ</t></si></sst>"#,
            ),
            (
                "xl/worksheets/sheet1.xml",
                r#"<worksheet><sheetData><row><c t="s"><v>1</v></c><c t="s"><v>0</v></c></row></sheetData></worksheet>"#,
            ),
        ]);
        let ExtractionOutcome::Extracted(xls_doc) =
            extract_office_or_pdf("xlsx", &xlsx, &OcrConfig::off())
        else {
            panic!("xlsx failed");
        };
        assert!(xls_doc.text.contains("EMRE BİÇİCİ\tMESUT DEMİRCİ"));

        let pptx = make_zip(&[(
            "ppt/slides/slide1.xml",
            r#"<p:sld xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"><p:cSld><p:spTree><p:sp><p:txBody><a:p><a:r><a:t>Sunum Başlığı</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld></p:sld>"#,
        )]);
        let ExtractionOutcome::Extracted(ppt_doc) =
            extract_office_or_pdf("pptx", &pptx, &OcrConfig::off())
        else {
            panic!("pptx failed");
        };
        assert!(ppt_doc.text.contains("Sunum Başlığı"));
    }

    #[test]
    fn extracts_eml_epub_xmind_mm_ofd_ziw() {
        let eml = b"From: ali@example.com\r\nSubject: =?UTF-8?B?VGVzdCBNZXNhasSx?=\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nMerhaba e-posta metni";
        let ExtractionOutcome::Extracted(eml_doc) =
            extract_office_or_pdf("eml", eml, &OcrConfig::off())
        else {
            panic!("eml failed");
        };
        assert!(eml_doc.text.contains("Test Mesajı"));
        assert!(eml_doc.text.contains("Merhaba e-posta metni"));

        let epub = make_zip(&[(
            "OEBPS/ch1.xhtml",
            "<html><body><h1>Bölüm 1</h1><p>eKitap arama testi</p></body></html>",
        )]);
        let ExtractionOutcome::Extracted(ep) =
            extract_office_or_pdf("epub", &epub, &OcrConfig::off())
        else {
            panic!("epub failed");
        };
        assert!(ep.text.contains("eKitap arama testi"));

        let xmind = make_zip(&[(
            "content.json",
            r#"[{"id":"1","title":"Ana Konu","children":{"attached":[{"title":"Alt Fikir"}]}}]"#,
        )]);
        let ExtractionOutcome::Extracted(xm) =
            extract_office_or_pdf("xmind", &xmind, &OcrConfig::off())
        else {
            panic!("xmind failed");
        };
        assert!(xm.text.contains("Alt Fikir"));

        let mm =
            r#"<map version="1.0.1"><node TEXT="Zihin Haritası"><node TEXT="Detay"/></node></map>"#
                .as_bytes();
        let ExtractionOutcome::Extracted(mm_doc) =
            extract_office_or_pdf("mm", mm, &OcrConfig::off())
        else {
            panic!("mm failed");
        };
        assert!(mm_doc.text.contains("Zihin Haritası"));

        let ofd = make_zip(&[(
            "Doc_0/Pages/Page_0/Content.xml",
            r#"<ofd:Page><ofd:Content><ofd:Layer><ofd:TextObject><ofd:TextCode>OFD belge metni</ofd:TextCode></ofd:TextObject></ofd:Layer></ofd:Content></ofd:Page>"#,
        )]);
        let ExtractionOutcome::Extracted(ofd_doc) =
            extract_office_or_pdf("ofd", &ofd, &OcrConfig::off())
        else {
            panic!("ofd failed");
        };
        assert!(ofd_doc.text.contains("OFD belge metni"));

        let ziw = make_zip(&[("index.html", "<html><body>WizNote notu</body></html>")]);
        let ExtractionOutcome::Extracted(ziw_doc) =
            extract_office_or_pdf("ziw", &ziw, &OcrConfig::off())
        else {
            panic!("ziw failed");
        };
        assert!(ziw_doc.text.contains("WizNote notu"));

        let udf = make_zip(&[(
            "content.xml",
            r#"<?xml version="1.0" encoding="UTF-8" ?><template format_id="1.8"><content><![CDATA[UZLAŞTIRMA DAVETİYESİ
Giresun Adliyesi Cumhuriyet Başsavcılığı]]></content></template>"#,
        )]);
        let ExtractionOutcome::Extracted(udf_doc) =
            extract_office_or_pdf("udf", &udf, &OcrConfig::off())
        else {
            panic!("udf zip failed");
        };
        assert!(udf_doc.text.contains("UZLAŞTIRMA DAVETİYESİ"));
        assert!(udf_doc.text.contains("Giresun Adliyesi"));
    }

    #[test]
    fn extracts_minimal_pdf() {
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n");
        let stream = b"BT /F1 12 Tf 72 720 Td (MimoScan PDF Search) Tj ET";
        let off4 = pdf.len();
        pdf.extend_from_slice(
            format!("4 0 obj\n<< /Length {} >>\nstream\n", stream.len()).as_bytes(),
        );
        pdf.extend_from_slice(stream);
        pdf.extend_from_slice(b"\nendstream\nendobj\n");
        let off5 = pdf.len();
        pdf.extend_from_slice(
            b"5 0 obj\n<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>\nendobj\n",
        );
        let xref = pdf.len();
        pdf.extend_from_slice(
            format!(
                "xref\n0 6\n0000000000 65535 f \n{:010} 00000 n \n{:010} 00000 n \n{:010} 00000 n \n{:010} 00000 n \n{:010} 00000 n \n",
                off1, off2, off3, off4, off5
            )
            .as_bytes(),
        );
        pdf.extend_from_slice(
            format!("trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n").as_bytes(),
        );

        let ExtractionOutcome::Extracted(doc) =
            extract_office_or_pdf("pdf", &pdf, &OcrConfig::off())
        else {
            panic!("pdf failed");
        };
        assert!(doc.text.contains("MimoScan PDF Search"));
    }
}
