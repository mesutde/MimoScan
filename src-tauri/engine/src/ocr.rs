use crate::models::OcrEngineInfo;
use std::cell::Cell;
use std::path::{Path, PathBuf};

thread_local! {
    static SUPPRESS_PANIC_DIALOG: Cell<bool> = const { Cell::new(false) };
}

pub fn is_panic_suppressed() -> bool {
    SUPPRESS_PANIC_DIALOG.with(|c| c.get())
}

pub fn run_catch_unwind<F, R>(f: F) -> Option<R>
where
    F: FnOnce() -> R,
{
    SUPPRESS_PANIC_DIALOG.with(|c| {
        let prev = c.get();
        c.set(true);
        let res = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
        c.set(prev);
        res.ok()
    })
}

#[cfg(windows)]
mod win_ocr {
    use windows::core::HSTRING;
    use windows::Data::Pdf::{PdfDocument, PdfPageRenderOptions};
    use windows::Globalization::Language;
    use windows::Graphics::Imaging::{BitmapDecoder, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::{DataWriter, IRandomAccessStream, InMemoryRandomAccessStream};
    use windows::Win32::System::WinRT::{RoInitialize, RO_INIT_MULTITHREADED};

    fn ensure_winrt() {
        unsafe {
            let _ = RoInitialize(RO_INIT_MULTITHREADED);
        }
    }

    pub fn available_languages() -> Vec<String> {
        ensure_winrt();
        let mut langs = Vec::new();
        if let Ok(list) = OcrEngine::AvailableRecognizerLanguages() {
            let size = list.Size().unwrap_or(0);
            for i in 0..size {
                if let Ok(lang) = list.GetAt(i) {
                    if let Ok(tag) = lang.LanguageTag() {
                        langs.push(tag.to_string_lossy());
                    }
                }
            }
        }
        langs
    }

    fn create_ocr_engine(language: &str) -> Option<OcrEngine> {
        if language != "auto" && !language.is_empty() {
            if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(language)) {
                if OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
                    if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                        return Some(engine);
                    }
                }
            }
        }
        // Auto: Prefer Turkish if installed, otherwise user profile / English
        for tag in ["tr-TR", "en-US"] {
            if let Ok(lang) = Language::CreateLanguage(&HSTRING::from(tag)) {
                if OcrEngine::IsLanguageSupported(&lang).unwrap_or(false) {
                    if let Ok(engine) = OcrEngine::TryCreateFromLanguage(&lang) {
                        return Some(engine);
                    }
                }
            }
        }
        OcrEngine::TryCreateFromUserProfileLanguages().ok()
    }

    fn bytes_to_mem_stream(bytes: &[u8]) -> Option<InMemoryRandomAccessStream> {
        let stream = InMemoryRandomAccessStream::new().ok()?;
        let out_stream = stream.GetOutputStreamAt(0).ok()?;
        let writer = DataWriter::CreateDataWriter(&out_stream).ok()?;
        writer.WriteBytes(bytes).ok()?;
        writer.StoreAsync().ok()?.join().ok()?;
        writer.FlushAsync().ok()?.join().ok()?;
        let _ = writer.Close();
        stream.Seek(0).ok()?;
        Some(stream)
    }

    fn recognize_bitmap(engine: &OcrEngine, bitmap: &SoftwareBitmap) -> Option<String> {
        let result = engine.RecognizeAsync(bitmap).ok()?.join().ok()?;
        let lines = result.Lines().ok()?;
        let count = lines.Size().ok()?;
        let mut out = String::new();
        for idx in 0..count {
            if let Ok(line) = lines.GetAt(idx) {
                if let Ok(txt) = line.Text() {
                    let s = txt.to_string_lossy();
                    if !s.trim().is_empty() {
                        if !out.is_empty() {
                            out.push('\n');
                        }
                        out.push_str(s.trim());
                    }
                }
            }
        }
        if out.trim().is_empty() {
            None
        } else {
            Some(out)
        }
    }

    pub fn ocr_image_bytes(bytes: &[u8], language: &str) -> Option<String> {
        ensure_winrt();
        let engine = create_ocr_engine(language)?;
        let stream = bytes_to_mem_stream(bytes)?;
        let ras: IRandomAccessStream = windows::core::Interface::cast(&stream).ok()?;
        let decoder = BitmapDecoder::CreateAsync(&ras).ok()?.join().ok()?;
        let bitmap = decoder.GetSoftwareBitmapAsync().ok()?.join().ok()?;
        recognize_bitmap(&engine, &bitmap)
    }

    pub fn render_pdf_pages_as_png(bytes: &[u8], max_pages: u32) -> Vec<Vec<u8>> {
        ensure_winrt();
        let mut pages = Vec::new();
        let Some(stream) = bytes_to_mem_stream(bytes) else {
            return pages;
        };
        let Ok(ras): Result<IRandomAccessStream, _> = windows::core::Interface::cast(&stream)
        else {
            return pages;
        };
        let Ok(doc) = PdfDocument::LoadFromStreamAsync(&ras)
            .ok()
            .and_then(|op| op.join().ok())
            .ok_or(())
        else {
            return pages;
        };
        let page_count = doc.PageCount().unwrap_or(0).min(max_pages);
        for idx in 0..page_count {
            let Ok(page) = doc.GetPage(idx) else {
                continue;
            };
            let Ok(page_stream) = InMemoryRandomAccessStream::new() else {
                continue;
            };
            let Ok(page_ras): Result<IRandomAccessStream, _> =
                windows::core::Interface::cast(&page_stream)
            else {
                continue;
            };
            let Ok(opts) = PdfPageRenderOptions::new() else {
                continue;
            };
            let _ = opts.SetDestinationWidth(1600);
            if page
                .RenderWithOptionsToStreamAsync(&page_ras, &opts)
                .ok()
                .and_then(|op| op.join().ok())
                .is_none()
            {
                continue;
            }
            let _ = page_stream.Seek(0);
            let size = page_stream.Size().unwrap_or(0) as usize;
            if size == 0 {
                continue;
            }
            if let Ok(input) = page_stream.GetInputStreamAt(0) {
                if let Ok(reader) = windows::Storage::Streams::DataReader::CreateDataReader(&input)
                {
                    if reader
                        .LoadAsync(size as u32)
                        .ok()
                        .and_then(|op| op.join().ok())
                        .is_some()
                    {
                        let mut buf = vec![0u8; size];
                        if reader.ReadBytes(&mut buf).is_ok() {
                            pages.push(buf);
                        }
                    }
                }
            }
        }
        pages
    }

    pub fn render_single_pdf_page_png(bytes: &[u8], page_index: u32) -> Option<(Vec<u8>, u32)> {
        ensure_winrt();
        let stream = bytes_to_mem_stream(bytes)?;
        let ras: IRandomAccessStream = windows::core::Interface::cast(&stream).ok()?;
        let doc = PdfDocument::LoadFromStreamAsync(&ras).ok()?.join().ok()?;
        let total_pages = doc.PageCount().ok()?;
        if total_pages == 0 || page_index >= total_pages {
            return None;
        }
        let page = doc.GetPage(page_index).ok()?;
        let page_stream = InMemoryRandomAccessStream::new().ok()?;
        let page_ras: IRandomAccessStream = windows::core::Interface::cast(&page_stream).ok()?;
        let opts = PdfPageRenderOptions::new().ok()?;
        let _ = opts.SetDestinationWidth(1400);
        page.RenderWithOptionsToStreamAsync(&page_ras, &opts)
            .ok()?
            .join()
            .ok()?;
        let _ = page_stream.Seek(0);
        let size = page_stream.Size().ok()? as usize;
        if size == 0 {
            return None;
        }
        let input = page_stream.GetInputStreamAt(0).ok()?;
        let reader = windows::Storage::Streams::DataReader::CreateDataReader(&input).ok()?;
        reader.LoadAsync(size as u32).ok()?.join().ok()?;
        let mut buf = vec![0u8; size];
        reader.ReadBytes(&mut buf).ok()?;
        Some((buf, total_pages))
    }

    pub fn ocr_pdf_bytes(bytes: &[u8], max_pages: u32, language: &str) -> Option<String> {
        ensure_winrt();
        let engine = create_ocr_engine(language)?;
        let stream = bytes_to_mem_stream(bytes)?;
        let ras: IRandomAccessStream = windows::core::Interface::cast(&stream).ok()?;
        let doc = PdfDocument::LoadFromStreamAsync(&ras).ok()?.join().ok()?;
        let page_count = doc.PageCount().ok()?.min(max_pages);
        let mut all_text = String::new();

        for idx in 0..page_count {
            let Ok(page) = doc.GetPage(idx) else {
                continue;
            };
            let Ok(page_stream) = InMemoryRandomAccessStream::new() else {
                continue;
            };
            let Ok(page_ras): Result<IRandomAccessStream, _> =
                windows::core::Interface::cast(&page_stream)
            else {
                continue;
            };
            let Ok(opts) = PdfPageRenderOptions::new() else {
                continue;
            };
            let _ = opts.SetDestinationWidth(1600);
            if page
                .RenderWithOptionsToStreamAsync(&page_ras, &opts)
                .ok()
                .and_then(|op| op.join().ok())
                .is_none()
            {
                continue;
            }
            let _ = page_stream.Seek(0);
            if let Ok(decoder) = BitmapDecoder::CreateAsync(&page_ras)
                .ok()
                .and_then(|op| op.join().ok())
                .ok_or(())
            {
                if let Ok(bitmap) = decoder
                    .GetSoftwareBitmapAsync()
                    .ok()
                    .and_then(|op| op.join().ok())
                    .ok_or(())
                {
                    if let Some(page_txt) = recognize_bitmap(&engine, &bitmap) {
                        if !all_text.is_empty() {
                            all_text.push_str("\n\n");
                        }
                        all_text.push_str(&format!("[Sayfa {}]\n{}", idx + 1, page_txt));
                    }
                }
            }
        }

        if all_text.trim().is_empty() {
            None
        } else {
            Some(all_text)
        }
    }
}

fn find_tesseract_binary() -> Option<(PathBuf, Option<PathBuf>)> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("ocr").join("tesseract").join("tesseract.exe"));
            candidates.push(dir.join("tesseract").join("tesseract.exe"));
        }
    }
    candidates.push(PathBuf::from(
        r"C:\Program Files\Tesseract-OCR\tesseract.exe",
    ));
    candidates.push(PathBuf::from(
        r"C:\Program Files (x86)\Tesseract-OCR\tesseract.exe",
    ));

    for bin in candidates {
        if bin.exists() {
            let tessdata = bin
                .parent()
                .map(|p| p.join("tessdata"))
                .filter(|d| d.exists());
            return Some((bin, tessdata));
        }
    }

    // Fallback: check PATH
    if let Ok(out) = run_hidden_command("where.exe", &["tesseract.exe"], None) {
        if let Some(first_line) = out.lines().next() {
            let bin = PathBuf::from(first_line.trim());
            if bin.exists() {
                let tessdata = bin
                    .parent()
                    .map(|p| p.join("tessdata"))
                    .filter(|d| d.exists());
                return Some((bin, tessdata));
            }
        }
    }
    None
}

fn tesseract_languages(bin: &Path, tessdata: Option<&Path>) -> Vec<String> {
    let mut args = vec!["--list-langs"];
    let td_str;
    if let Some(td) = tessdata {
        td_str = td.to_string_lossy().to_string();
        args.push("--tessdata-dir");
        args.push(&td_str);
    }
    if let Ok(out) = run_hidden_command(&bin.to_string_lossy(), &args, None) {
        return out
            .lines()
            .skip(1)
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect();
    }
    Vec::new()
}

fn run_hidden_command(program: &str, args: &[&str], _cwd: Option<&Path>) -> Result<String, String> {
    use std::process::Command;
    let mut cmd = Command::new(program);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let output = cmd.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

fn resolve_tesseract_lang(langs: &[String], language: &str) -> String {
    let wanted: Vec<&str> = match language {
        "tr-TR" | "tr" | "tur" => vec!["tur"],
        "en-US" | "en" | "eng" => vec!["eng"],
        other if !other.is_empty() && other != "auto" => vec![other],
        _ => Vec::new(),
    };
    for w in &wanted {
        if langs.iter().any(|l| l == w) {
            return (*w).to_string();
        }
    }
    if langs.iter().any(|l| l == "tur") && langs.iter().any(|l| l == "eng") {
        "tur+eng".to_string()
    } else if langs.iter().any(|l| l == "tur") {
        "tur".to_string()
    } else if langs.iter().any(|l| l == "eng") {
        "eng".to_string()
    } else if let Some(first) = langs.first() {
        first.clone()
    } else {
        "eng".to_string()
    }
}

fn tesseract_ocr_image_bytes(bytes: &[u8], language: &str) -> Option<String> {
    let (bin, tessdata) = find_tesseract_binary()?;
    let langs = tesseract_languages(&bin, tessdata.as_deref());
    let lang_arg = resolve_tesseract_lang(&langs, language);

    let tmp_id = format!(
        "mimoscan_ocr_{}_{:?}.img",
        std::process::id(),
        std::thread::current().id()
    )
    .replace(
        |c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.',
        "_",
    );
    let tmp_path = std::env::temp_dir().join(tmp_id);
    std::fs::write(&tmp_path, bytes).ok()?;

    let tmp_str = tmp_path.to_string_lossy().to_string();
    let mut args = vec![tmp_str.as_str(), "stdout", "-l", lang_arg.as_str()];
    let td_str;
    if let Some(td) = tessdata.as_ref() {
        td_str = td.to_string_lossy().to_string();
        args.push("--tessdata-dir");
        args.push(&td_str);
    }

    let result = run_hidden_command(&bin.to_string_lossy(), &args, None).ok();
    let _ = std::fs::remove_file(&tmp_path);

    result.and_then(|s| {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    })
}

pub fn detect_ocr_engines() -> Vec<OcrEngineInfo> {
    #[cfg(windows)]
    let win_langs = win_ocr::available_languages();
    #[cfg(not(windows))]
    let win_langs: Vec<String> = Vec::new();

    let tess = find_tesseract_binary();
    let (tess_avail, tess_langs) = match tess {
        Some((ref bin, ref td)) => (true, tesseract_languages(bin, td.as_deref())),
        None => (false, Vec::new()),
    };

    vec![
        OcrEngineInfo {
            id: "auto".to_string(),
            name: "Otomatik (Önerilen — Çift Motor Offline)".to_string(),
            available: !win_langs.is_empty() || tess_avail,
            offline: true,
            languages: if !win_langs.is_empty() {
                win_langs.clone()
            } else {
                tess_langs.clone()
            },
            description: "Önce Windows Yerel OCR kullanır; boş sonuçta taşınabilir Tesseract OCR varsa onunla tekrar dener. Tüm Windows bilgisayarlarda internetsiz çalışır.".to_string(),
        },
        OcrEngineInfo {
            id: "windows_ocr".to_string(),
            name: "Windows Yerleşik OCR (WinRT — Kurulumsuz)".to_string(),
            available: !win_langs.is_empty(),
            offline: true,
            languages: win_langs,
            description: "Windows 10/11 içine gömülü resmi OCR motoru. Ek dosya gerekmez, başka bilgisayara taşındığında doğrudan offline çalışır.".to_string(),
        },
        OcrEngineInfo {
            id: "tesseract".to_string(),
            name: "Tesseract OCR (Taşınabilir Yüksek Doğruluk)".to_string(),
            available: tess_avail,
            offline: true,
            languages: tess_langs,
            description: "exe yanındaki 'ocr\\tesseract' klasöründen veya sistem kurulumundan offline çalışır. Tablo ve karmaşık görsellerde yüksek doğruluk sağlar.".to_string(),
        },
    ]
}

pub fn ocr_image_bytes_with_engine(
    bytes: &[u8],
    engine_id: &str,
    language: &str,
) -> Option<(String, &'static str)> {
    match engine_id {
        "tesseract" => {
            let txt = tesseract_ocr_image_bytes(bytes, language)?;
            Some((txt, "OCR/Tesseract"))
        }
        "windows_ocr" => {
            #[cfg(windows)]
            {
                let txt =
                    run_catch_unwind(|| win_ocr::ocr_image_bytes(bytes, language)).flatten()?;
                Some((txt, "OCR/Windows"))
            }
            #[cfg(not(windows))]
            {
                let _ = (bytes, language);
                None
            }
        }
        _ => {
            // Auto: Windows OCR first (built-in, fast), then Tesseract fallback
            #[cfg(windows)]
            if let Some(txt) =
                run_catch_unwind(|| win_ocr::ocr_image_bytes(bytes, language)).flatten()
            {
                return Some((txt, "OCR/Windows"));
            }
            if let Some(txt) = tesseract_ocr_image_bytes(bytes, language) {
                return Some((txt, "OCR/Tesseract"));
            }
            None
        }
    }
}

pub fn ocr_pdf_bytes_with_engine(
    bytes: &[u8],
    engine_id: &str,
    language: &str,
    max_pages: u32,
) -> Option<(String, &'static str)> {
    let page_limit = max_pages.clamp(1, 500);
    #[cfg(windows)]
    {
        if engine_id == "tesseract" {
            let pages = run_catch_unwind(|| win_ocr::render_pdf_pages_as_png(bytes, page_limit))
                .unwrap_or_default();
            if !pages.is_empty() {
                let mut out = String::new();
                for (idx, png) in pages.iter().enumerate() {
                    if let Some(txt) = tesseract_ocr_image_bytes(png, language) {
                        if !out.is_empty() {
                            out.push_str("\n\n");
                        }
                        out.push_str(&format!("[Sayfa {}]\n{}", idx + 1, txt));
                    }
                }
                if !out.trim().is_empty() {
                    return Some((out, "PDF/OCR-Tesseract"));
                }
            }
        }

        if let Some(txt) =
            run_catch_unwind(|| win_ocr::ocr_pdf_bytes(bytes, page_limit, language)).flatten()
        {
            return Some((txt, "PDF/OCR-Windows"));
        }

        if engine_id == "auto" && find_tesseract_binary().is_some() {
            let pages = run_catch_unwind(|| win_ocr::render_pdf_pages_as_png(bytes, page_limit))
                .unwrap_or_default();
            let mut out = String::new();
            for (idx, png) in pages.iter().enumerate() {
                if let Some(txt) = tesseract_ocr_image_bytes(png, language) {
                    if !out.is_empty() {
                        out.push_str("\n\n");
                    }
                    out.push_str(&format!("[Sayfa {}]\n{}", idx + 1, txt));
                }
            }
            if !out.trim().is_empty() {
                return Some((out, "PDF/OCR-Tesseract"));
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = (bytes, engine_id, language, page_limit);
        None
    }
}

pub fn render_pdf_page_preview_base64(
    path: &Path,
    page_index: u32,
) -> Result<(String, u32), String> {
    #[cfg(windows)]
    {
        let bytes = std::fs::read(path).map_err(|e| format!("PDF okunamadı: {e}"))?;
        let Some((png_bytes, total_pages)) =
            run_catch_unwind(|| win_ocr::render_single_pdf_page_png(&bytes, page_index)).flatten()
        else {
            return Err("PDF sayfası görselleştirilemedi.".to_string());
        };
        let b64 = encode_base64(&png_bytes);
        Ok((format!("data:image/png;base64,{b64}"), total_pages))
    }
    #[cfg(not(windows))]
    {
        let _ = (path, page_index);
        Err("PDF sayfa önizlemesi yalnızca Windows'ta desteklenir.".to_string())
    }
}

fn encode_base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_tesseract_language_preferences() {
        let langs = vec!["eng".to_string(), "tur".to_string()];
        assert_eq!(resolve_tesseract_lang(&langs, "auto"), "tur+eng");
        assert_eq!(resolve_tesseract_lang(&langs, "tr-TR"), "tur");
        assert_eq!(resolve_tesseract_lang(&langs, "en-US"), "eng");
        assert_eq!(resolve_tesseract_lang(&langs, "de-DE"), "tur+eng");
        assert_eq!(resolve_tesseract_lang(&[], "tr-TR"), "eng");
    }
}
