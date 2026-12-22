/**
 * Rust motorundan gelen hazır Türkçe ilerleme / günlük / neden mesajlarını
 * İngilizce arayüz için çevirir. Eşleşmeyen mesajlar olduğu gibi döner.
 */
type Rule = [RegExp, (...groups: string[]) => string];

const stripBraces = (s: string) => s.replace(/[{}]/g, "");

const RULES: Rule[] = [
  [/^Hazır$/, () => "Ready"],
  [/^İndekslenecek etkin klasör yok$/, () => "No enabled folders to index"],
  [/^Klasör taranıyor: (.+)$/, (_, p) => `Scanning folder: ${p}`],
  [
    /^Taranıyor: (\d+) dosya incelendi$/,
    (_, n) => `Scanning: ${n} files checked`,
  ],
  [
    /^Tarama tamamlandı: (\d+) dosya görüldü, (\d+) yeni\/değişmiş dosya işlendi\.$/,
    (_, a, b) =>
      `Scan complete: ${a} files seen, ${b} new/changed files processed.`,
  ],
  [
    /^Büyük dosya okunuyor \((\d+) MB\): (.+)$/,
    (_, mb, name) => `Reading large file (${mb} MB): ${name}`,
  ],
  [
    /^Metin çıkarılıyor \((\d+)\/(\d+)\): (.+)$/,
    (_, a, b, name) => `Extracting text (${a}/${b}): ${name}`,
  ],
  [
    /^Atlandı \((\d+)\/(\d+)\): (.+)$/,
    (_, a, b, name) => `Skipped (${a}/${b}): ${name}`,
  ],
  [/^Hata \((\d+)\/(\d+)\): (.+)$/, (_, a, b, name) => `Error (${a}/${b}): ${name}`],
  [
    /^FTS5 indeksine kaydediliyor \((\d+) dosya\)\.\.\.$/,
    (_, n) => `Saving to FTS5 index (${n} files)...`,
  ],
  [
    /^Durduruldu: (\d+) yeni\/güncel kaydedildi, (\d+) atlandı$/,
    (_, a, b) => `Stopped: ${a} new/updated saved, ${b} skipped`,
  ],
  [
    /^Senkronizasyon tamamlandı: (\d+) tarandı, (\d+) indekslendi, (\d+) atlandı, (\d+) silindi$/,
    (_, a, b, c, d) =>
      `Sync complete: ${a} scanned, ${b} indexed, ${c} skipped, ${d} removed`,
  ],
  [
    /^Senkronizasyon başladı \((.+)\)$/,
    (_, rest) =>
      `Sync started (${stripBraces(rest)
        .replace(/Açık/g, "On")
        .replace(/Kapalı/g, "Off")
        .replace(/klasör/g, "folders")
        .replace(/OCR/g, "OCR")
        .replace(/Arşiv/g, "Archives")})`,
  ],
  [
    /^Canlı izleme güncellendi: \+(\d+) güncellendi, -(\d+) silindi$/,
    (_, a, b) => `Live watcher update: +${a} updated, -${b} removed`,
  ],
  [/^Canlı izleme ile güncellendi$/, () => "Updated by live watcher"],
  [
    /^Dosya tekil olarak yeniden indekslendi\.$/,
    () => "File re-indexed individually.",
  ],
  [/^Kullanıcı tarafından durdurma istendi\.$/, () => "Stop requested by user."],
  [/^Klasör diskte bulunamadı\.$/, () => "Folder not found on disk."],
  [/^OCR başarılı \((.+)\)$/, (_, enc) => `OCR succeeded (${enc})`],
  [
    /^Büyük dosya çıkarıldı \((\d+) MB, (.+)\)$/,
    (_, mb, enc) => `Large file extracted (${mb} MB, ${enc})`,
  ],
  // ---------- Atlanma / hata nedenleri ----------
  [/^Boş dosya \(0 B\)$/, () => "Empty file (0 B)"],
  [
    /^Dosyada metin içeriği yok \(sadece boşluk\)$/,
    () => "No text content (whitespace only)",
  ],
  [
    /^İkili \(binary\) içerik tespit edildi$/,
    () => "Binary content detected",
  ],
  [/^Uzantısız dosya$/, () => "File without extension"],
  [
    /^Geçici\/kilit dosyası \(\.tmp\/\.lock\/-wal\)$/,
    () => "Temporary/lock file (.tmp/.lock/-wal)",
  ],
  [
    /^Hariç tutulan uzantı kuralı \(\.(.+)\)$/,
    (_, ext) => `Excluded extension rule (.${ext})`,
  ],
  [
    /^Desteklenmeyen dosya türü \(\.(.+)\)$/,
    (_, ext) => `Unsupported file type (.${ext})`,
  ],
  [
    /^Hariç tutulan klasör\/yol kuralı$/,
    () => "Excluded folder/path rule",
  ],
  [
    /^Maksimum boyut sınırını aşıyor \(>(\d+) MB\)$/,
    (_, mb) => `Exceeds maximum size limit (>${mb} MB)`,
  ],
  [
    /^PDF metin katmanı yok veya taranmış \(OCR ayarı kapalı\)$/,
    () => "PDF has no text layer or is scanned (OCR disabled)",
  ],
  [
    /^Taranmış PDF: metin katmanı yok ve OCR ile metin çıkarılamadı$/,
    () => "Scanned PDF: no text layer and OCR could not extract text",
  ],
  [
    /^Taranmış PDF: OCR ayarıyla atlandı$/,
    () => "Scanned PDF: skipped by OCR setting",
  ],
  [
    /^Şifreli PDF: açma parolası gerekli \(parola korumalı PDF\)$/,
    () => "Encrypted PDF: open password required (password-protected PDF)",
  ],
  [
    /^Şifreli PDF çözülemedi: (.+)$/,
    (_, detail) => `Encrypted PDF could not be decrypted: ${detail}`,
  ],
  [
    /^Hariç tutma profili: Sadece belgeler$/,
    () => "Exclusion profile: Documents only",
  ],
  [
    /^PDF metni ve OCR sonucu alınamadı \(şifreli veya boş olabilir\)$/,
    () => "PDF text and OCR result unavailable (may be encrypted or empty)",
  ],
  [
    /^Dosya açılamadı: (.+)$/,
    (_, e) => `Could not open file: ${e}`,
  ],
  [
    /^Dosya okunamadı: (.+)$/,
    (_, e) => `Could not read file: ${e}`,
  ],
  [
    /^Metadata okunamadı: (.+)$/,
    (_, e) => `Could not read metadata: ${e}`,
  ],
];

export function localizeBackendMessage(msg: string, lang: string): string {
  if (!msg || lang !== "en") return msg;
  for (const [pattern, render] of RULES) {
    const m = msg.match(pattern);
    if (m) return render(...m);
  }
  return msg;
}
