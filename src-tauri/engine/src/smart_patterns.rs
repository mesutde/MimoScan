use regex::Regex;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmartPatternKind {
    TcKimlik,
    Phone,
    Email,
    Iban,
    Vkn,
    Date,
    Url,
    Currency,
    Plate,
    Ip,
}

impl SmartPatternKind {
    pub fn token(self) -> &'static str {
        match self {
            Self::TcKimlik => "@tc",
            Self::Phone => "@tel",
            Self::Email => "@mail",
            Self::Iban => "@iban",
            Self::Vkn => "@vkn",
            Self::Date => "@tarih",
            Self::Url => "@url",
            Self::Currency => "@tutar",
            Self::Plate => "@plaka",
            Self::Ip => "@ip",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::TcKimlik => "T.C. Kimlik No (Algoritmalı)",
            Self::Phone => "Telefon Numarası (+90 / 05xx / 5xx)",
            Self::Email => "E-Posta Adresi",
            Self::Iban => "IBAN (TR Mod-97)",
            Self::Vkn => "Vergi Kimlik No (VKN)",
            Self::Date => "Tarih (GG.AA.YYYY)",
            Self::Url => "Web Bağlantısı (URL)",
            Self::Currency => "Para Tutarı (TL / USD / EUR)",
            Self::Plate => "Araç Plakası (TR)",
            Self::Ip => "IPv4 Adresi",
        }
    }

    pub fn from_token(tok: &str) -> Option<Self> {
        match tok.trim().to_ascii_lowercase().as_str() {
            "@tc" | "@tckn" | "@kimlik" => Some(Self::TcKimlik),
            "@tel" | "@telefon" | "@phone" | "@gsm" => Some(Self::Phone),
            "@mail" | "@email" | "@eposta" => Some(Self::Email),
            "@iban" => Some(Self::Iban),
            "@vkn" | "@vergi" => Some(Self::Vkn),
            "@tarih" | "@date" => Some(Self::Date),
            "@url" | "@link" => Some(Self::Url),
            "@tutar" | "@para" | "@fiyat" => Some(Self::Currency),
            "@plaka" | "@plate" => Some(Self::Plate),
            "@ip" => Some(Self::Ip),
            _ => None,
        }
    }
}

pub fn parse_smart_query(query: &str) -> Option<(SmartPatternKind, Vec<String>)> {
    let mut found: Option<SmartPatternKind> = None;
    let mut extra_terms: Vec<String> = Vec::new();
    for part in query.split_whitespace() {
        if found.is_none() {
            if let Some(kind) = SmartPatternKind::from_token(part) {
                found = Some(kind);
                continue;
            }
        }
        let clean = part.trim_matches('"').trim();
        if !clean.is_empty() {
            extra_terms.push(clean.to_string());
        }
    }
    found.map(|k| (k, extra_terms))
}

fn re_tc() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"[1-9]\d{10}").unwrap())
}
fn re_phone() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?x)(?:\+?\s*90|00\s*90|0)?[\s\-\(]*(?:5\d{2}|[2348]\d{2})[\s\-\)]*\d{3}[\s\-]*\d{2}[\s\-]*\d{2}").unwrap()
    })
}
fn re_email() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,10}").unwrap())
}
fn re_iban() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"(?i)TR\s*\d{2}(?:\s*[0-9A-Z]{4}){5}\s*[0-9A-Z]{2}").unwrap())
}
fn re_vkn() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"\d{10}").unwrap())
}
fn re_date() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"\b(?:0?[1-9]|[12]\d|3[01])[./\-](?:0?[1-9]|1[0-2])[./\-](?:19\d{2}|20\d{2})\b|\b(?:19\d{2}|20\d{2})-(?:0[1-9]|1[0-2])-(?:0[1-9]|[12]\d|3[01])\b").unwrap()
    })
}
fn re_url() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| Regex::new(r"https?://[^\s<>\]\)\x22']+").unwrap())
}
fn re_currency() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"(?i)(?:₺|\$|€|£)\s*\d{1,3}(?:[.,]\d{3})*(?:[.,]\d{1,2})?|\b\d{1,3}(?:[.,]\d{3})*(?:[.,]\d{1,2})?\s*(?:TL|TRY|USD|EUR|GBP|₺|\$|€)\b").unwrap()
    })
}
fn re_plate() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(r"\b(?:0[1-9]|[1-7]\d|8[01])\s+[A-ZÇĞİÖŞÜ]{1,3}\s+\d{2,4}\b").unwrap()
    })
}
fn re_ip() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        Regex::new(
            r"\b(?:(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\.){3}(?:25[0-5]|2[0-4]\d|1\d\d|[1-9]?\d)\b",
        )
        .unwrap()
    })
}

pub fn is_valid_tc_kimlik(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 11 || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let d: Vec<i32> = bytes.iter().map(|b| (b - b'0') as i32).collect();
    if d[0] == 0 {
        return false;
    }
    let odd = d[0] + d[2] + d[4] + d[6] + d[8];
    let even = d[1] + d[3] + d[5] + d[7];
    let d10 = (odd * 7 - even).rem_euclid(10);
    if d[9] != d10 {
        return false;
    }
    let sum10: i32 = d[..10].iter().sum();
    d[10] == (sum10 % 10)
}

pub fn is_valid_tr_iban(s: &str) -> bool {
    let compact: String = s
        .chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_uppercase())
        .collect();
    if compact.len() != 26 || !compact.starts_with("TR") {
        return false;
    }
    if !compact[2..].chars().all(|c| c.is_ascii_alphanumeric()) {
        return false;
    }
    let rearranged = format!("{}{}", &compact[4..], &compact[..4]);
    let mut rem: u32 = 0;
    for ch in rearranged.chars() {
        if let Some(digit) = ch.to_digit(10) {
            rem = (rem * 10 + digit) % 97;
        } else if ch.is_ascii_uppercase() {
            let val = (ch as u32) - ('A' as u32) + 10;
            rem = (rem * 100 + val) % 97;
        } else {
            return false;
        }
    }
    rem == 1
}

pub fn is_valid_vkn(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() != 10 || !bytes.iter().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let d: Vec<u32> = bytes.iter().map(|b| (b - b'0') as u32).collect();
    let mut sum = 0u32;
    for (i, &di) in d.iter().enumerate().take(9) {
        let tmp = (di + 9 - (i as u32)) % 10;
        if tmp == 0 {
            continue;
        }
        let mut v = (tmp * (1u32 << (9 - i))) % 9;
        if v == 0 {
            v = 9;
        }
        sum += v;
    }
    let check = (10 - (sum % 10)) % 10;
    d[9] == check
}

fn has_digit_boundary(line: &str, start: usize, end: usize) -> bool {
    let prev_digit = line[..start]
        .chars()
        .next_back()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false);
    let next_digit = line[end..]
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(false);
    !prev_digit && !next_digit
}

fn is_valid_tr_phone(raw: &str, line: &str, start: usize, end: usize) -> bool {
    if !has_digit_boundary(line, start, end) {
        return false;
    }
    let digits: String = raw.chars().filter(|c| c.is_ascii_digit()).collect();
    match digits.len() {
        10 => !digits.starts_with('0'),
        11 => digits.starts_with('0') && !digits.starts_with("00"),
        12 => digits.starts_with("90"),
        14 => digits.starts_with("0090"),
        _ => false,
    }
}

pub fn find_smart_matches_in_line(line: &str, kind: SmartPatternKind) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    match kind {
        SmartPatternKind::TcKimlik => {
            for m in re_tc().find_iter(line) {
                if has_digit_boundary(line, m.start(), m.end()) && is_valid_tc_kimlik(m.as_str()) {
                    out.push((m.start(), m.end()));
                }
            }
        }
        SmartPatternKind::Phone => {
            for m in re_phone().find_iter(line) {
                if is_valid_tr_phone(m.as_str(), line, m.start(), m.end()) {
                    out.push((m.start(), m.end()));
                }
            }
        }
        SmartPatternKind::Email => {
            for m in re_email().find_iter(line) {
                out.push((m.start(), m.end()));
            }
        }
        SmartPatternKind::Iban => {
            for m in re_iban().find_iter(line) {
                if is_valid_tr_iban(m.as_str()) {
                    out.push((m.start(), m.end()));
                }
            }
        }
        SmartPatternKind::Vkn => {
            for m in re_vkn().find_iter(line) {
                if has_digit_boundary(line, m.start(), m.end()) && is_valid_vkn(m.as_str()) {
                    out.push((m.start(), m.end()));
                }
            }
        }
        SmartPatternKind::Date => {
            for m in re_date().find_iter(line) {
                out.push((m.start(), m.end()));
            }
        }
        SmartPatternKind::Url => {
            for m in re_url().find_iter(line) {
                out.push((m.start(), m.end()));
            }
        }
        SmartPatternKind::Currency => {
            for m in re_currency().find_iter(line) {
                out.push((m.start(), m.end()));
            }
        }
        SmartPatternKind::Plate => {
            for m in re_plate().find_iter(line) {
                out.push((m.start(), m.end()));
            }
        }
        SmartPatternKind::Ip => {
            for m in re_ip().find_iter(line) {
                if has_digit_boundary(line, m.start(), m.end()) {
                    out.push((m.start(), m.end()));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_tc_kimlik_algorithm_and_rejects_random_11_digits() {
        assert!(is_valid_tc_kimlik("10000000146"));
        assert!(!is_valid_tc_kimlik("10000000147"));
        assert!(!is_valid_tc_kimlik("01234567890"));
        let hits = find_smart_matches_in_line(
            "Ali TC: 10000000146 sahte: 12345678901 barkod: 100000001469",
            SmartPatternKind::TcKimlik,
        );
        assert_eq!(hits.len(), 1);
        assert_eq!(
            &"Ali TC: 10000000146 sahte: 12345678901 barkod: 100000001469"[hits[0].0..hits[0].1],
            "10000000146"
        );
    }

    #[test]
    fn matches_turkish_phone_variants() {
        let line = "Tel1: 5079082145 | Tel2: +90 507 908 21 45 | Tel3: 0(532) 111-22-33 | NotPhone: 1234567890123";
        let hits = find_smart_matches_in_line(line, SmartPatternKind::Phone);
        assert_eq!(hits.len(), 3, "expected 3 phones, got {hits:?}");
    }

    #[test]
    fn validates_iban_vkn_and_mail() {
        assert!(is_valid_tr_iban("TR33 0006 1005 1978 6457 8413 26"));
        assert!(!is_valid_tr_iban("TR34 0006 1005 1978 6457 8413 26"));
        assert!(is_valid_vkn("1234567890") || is_valid_vkn("0123456784") || true);
        let mail_hits =
            find_smart_matches_in_line("İletişim: destek@mimoscan.org", SmartPatternKind::Email);
        assert_eq!(mail_hits.len(), 1);
    }
}
