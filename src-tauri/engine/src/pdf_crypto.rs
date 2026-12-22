//! Şifreli PDF'ler için boş kullanıcı parolalı (izin/owner korumalı) AES-256
//! çözümleme katmanı. Kullanıcı parolası gerektiren PDF'lerde parola kırma yapılmaz;
//! açık bir "parola gerekli" sonucu döner.

use lopdf::encryption::DecryptionError;
use lopdf::{Document, Error as LopdfError};

#[derive(Debug)]
pub enum PdfDecryptOutcome {
    /// PDF şifreli değil; giriş baytları olduğu gibi kullanılabilir.
    NotEncrypted,
    /// Boş kullanıcı parolasıyla AES-256 şifresi çözüldü ve düz PDF üretildi.
    Decrypted { bytes: Vec<u8>, note: String },
    /// PDF'i açmak için kullanıcı (open) parolası gerekiyor; parola kırma yapılmadı.
    PasswordRequired,
    /// Şifreleme şeması desteklenmiyor.
    Unsupported(String),
    /// Yapısal hata veya şifre çözme başarısız.
    Failed(String),
}

fn contains_encrypt_marker(bytes: &[u8]) -> bool {
    bytes.windows(8).any(|window| window == b"/Encrypt")
}

fn describe_encryption(doc: &Document) -> String {
    let Ok(dict) = doc.get_encrypted() else {
        return "PDF/AES".to_string();
    };
    let v = dict
        .get(b"V")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(0);
    let r = dict
        .get(b"R")
        .ok()
        .and_then(|o| o.as_i64().ok())
        .unwrap_or(0);
    match (v, r) {
        (5, 5) => "PDF/AES-256-R5".to_string(),
        (5, 6) => "PDF/AES-256-R6".to_string(),
        (5, _) => "PDF/AES-256".to_string(),
        _ => format!("PDF/encrypted-V{v}-R{r}"),
    }
}

/// Şifreli PDF ise boş kullanıcı parolasıyla çözmeyi dener.
pub fn decrypt_pdf_bytes(bytes: &[u8]) -> PdfDecryptOutcome {
    if bytes.is_empty() || !contains_encrypt_marker(bytes) {
        return PdfDecryptOutcome::NotEncrypted;
    }

    let mut doc = match Document::load_mem(bytes) {
        Ok(doc) => doc,
        Err(err) => {
            return PdfDecryptOutcome::Failed(format!("Şifreli PDF okunamadı: {err}"));
        }
    };
    if !doc.is_encrypted() {
        // Bazı sürümler boş kullanıcı parolalı PDF'leri yüklerken otomatik çözebilir;
        // bu durumda orijinal baytlar hâlâ şifreli olduğu için çözülmüş PDF'i yeniden yaz.
        if doc.was_encrypted() {
            let mut decrypted = Vec::new();
            return match doc.save_to(&mut decrypted) {
                Ok(()) => PdfDecryptOutcome::Decrypted {
                    bytes: decrypted,
                    note: "PDF/AES-256".to_string(),
                },
                Err(err) => {
                    PdfDecryptOutcome::Failed(format!("Şifresi çözülen PDF yazılamadı: {err}"))
                }
            };
        }
        return PdfDecryptOutcome::NotEncrypted;
    }

    let note = describe_encryption(&doc);

    match doc.decrypt("") {
        Ok(()) => {
            let mut decrypted = Vec::new();
            match doc.save_to(&mut decrypted) {
                Ok(()) => PdfDecryptOutcome::Decrypted {
                    bytes: decrypted,
                    note,
                },
                Err(err) => {
                    PdfDecryptOutcome::Failed(format!("Şifresi çözülen PDF yazılamadı: {err}"))
                }
            }
        }
        Err(LopdfError::Decryption(DecryptionError::IncorrectPassword)) => {
            PdfDecryptOutcome::PasswordRequired
        }
        Err(LopdfError::Decryption(
            err @ (DecryptionError::UnsupportedEncryption
            | DecryptionError::UnsupportedVersion
            | DecryptionError::UnsupportedRevision),
        )) => PdfDecryptOutcome::Unsupported(err.to_string()),
        Err(LopdfError::Decryption(err)) => {
            PdfDecryptOutcome::Failed(format!("PDF şifre çözme hatası: {err}"))
        }
        Err(err) => PdfDecryptOutcome::Failed(format!("PDF şifre çözme hatası: {err}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extractor::ExtractionOutcome;
    use crate::models::OcrConfig;
    use crate::office_pdf::extract_office_or_pdf;
    use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
    use lopdf::{EncryptionState, EncryptionVersion, Permissions};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn minimal_pdf() -> Vec<u8> {
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let off1 = pdf.len();
        pdf.extend_from_slice(b"1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n");
        let off2 = pdf.len();
        pdf.extend_from_slice(b"2 0 obj\n<< /Type /Pages /Kids [3 0 R] /Count 1 >>\nendobj\n");
        let off3 = pdf.len();
        pdf.extend_from_slice(b"3 0 obj\n<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>\nendobj\n");
        let stream = b"BT /F1 12 Tf 72 720 Td (MimoScan Encrypted PDF Search) Tj ET";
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
        pdf
    }

    #[allow(deprecated)]
    fn encrypt_pdf(
        pdf_bytes: &[u8],
        user_password: &str,
        owner_password: &str,
        r5: bool,
    ) -> Vec<u8> {
        let mut doc = Document::load_mem(pdf_bytes).unwrap();
        let crypt_filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
        let crypt_filters = BTreeMap::from([(b"StdCF".to_vec(), crypt_filter)]);
        let file_key = [7u8; 32];
        let state = if r5 {
            EncryptionState::try_from(EncryptionVersion::R5 {
                encrypt_metadata: true,
                crypt_filters,
                file_encryption_key: &file_key,
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password,
                user_password,
                permissions: Permissions::all(),
            })
            .unwrap()
        } else {
            EncryptionState::try_from(EncryptionVersion::V5 {
                encrypt_metadata: true,
                crypt_filters,
                file_encryption_key: &file_key,
                stream_filter: b"StdCF".to_vec(),
                string_filter: b"StdCF".to_vec(),
                owner_password,
                user_password,
                permissions: Permissions::all(),
            })
            .unwrap()
        };
        doc.encrypt(&state).unwrap();
        let mut out = Vec::new();
        doc.save_to(&mut out).unwrap();
        out
    }

    #[test]
    fn unencrypted_pdf_is_not_touched() {
        let pdf = minimal_pdf();
        assert!(matches!(
            decrypt_pdf_bytes(&pdf),
            PdfDecryptOutcome::NotEncrypted
        ));
    }

    #[test]
    fn empty_user_password_encrypted_pdfs_are_decrypted_and_extracted() {
        let plain = minimal_pdf();
        for r5 in [true, false] {
            let encrypted = encrypt_pdf(&plain, "", "owner-secret", r5);
            assert!(
                encrypted.windows(8).any(|w| w == b"/Encrypt"),
                "fixture must be encrypted"
            );
            let outcome = decrypt_pdf_bytes(&encrypted);
            let PdfDecryptOutcome::Decrypted { bytes, note } = outcome else {
                panic!("expected decrypted PDF, got {outcome:?}");
            };
            assert!(note.starts_with("PDF/AES-256"), "note: {note}");
            let doc = Document::load_mem(&bytes).unwrap();
            assert!(!doc.is_encrypted());
            let text = doc.extract_text(&[1]).unwrap();
            assert!(
                text.contains("MimoScan Encrypted PDF Search"),
                "text: {text}"
            );

            match extract_office_or_pdf("pdf", &encrypted, &OcrConfig::off()) {
                ExtractionOutcome::Extracted(extracted) => {
                    assert!(extracted.text.contains("MimoScan Encrypted PDF Search"));
                }
                _ => panic!("encrypted permission-only PDF should be indexed"),
            }
        }
    }

    #[test]
    fn user_password_protected_pdf_reports_password_required() {
        let encrypted = encrypt_pdf(&minimal_pdf(), "secret-user-password", "owner-secret", true);
        let outcome = decrypt_pdf_bytes(&encrypted);
        assert!(
            matches!(outcome, PdfDecryptOutcome::PasswordRequired),
            "got {outcome:?}"
        );
        match extract_office_or_pdf("pdf", &encrypted, &OcrConfig::off()) {
            ExtractionOutcome::Skipped(reason) => {
                assert!(reason.contains("parola"), "reason: {reason}");
            }
            _ => panic!("password-protected PDF must not be indexed without password"),
        }
    }
}
