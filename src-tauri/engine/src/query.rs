//! MimoScan query language to SQLite FTS5 translator with Turkish/Unicode folding,
//! double-comma (`,,`) multi-term OR splitting, and `name:` / `path:` prefixes.

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompiledQuery {
    pub fts_match: Option<String>,
    pub exclude_fts_match: Option<String>,
    pub name_filters: Vec<String>,
    pub path_filters: Vec<String>,
    pub positive_terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    And,
    Or,
    Not,
    LParen,
    RParen,
    Near(u32),
    Phrase(String),
    Word(String, bool),
}

pub fn normalize_turkish_fold(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\u{0307}' => {}
            'İ' | 'I' | 'ı' | 'i' => out.push('i'),
            'Ş' | 'ş' => out.push('s'),
            'Ğ' | 'ğ' => out.push('g'),
            'Ü' | 'ü' => out.push('u'),
            'Ö' | 'ö' => out.push('o'),
            'Ç' | 'ç' => out.push('c'),
            _ => {
                for lc in ch.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

pub fn fold_with_utf16_map(input: &str) -> (String, Vec<(usize, usize)>) {
    let mut folded = String::with_capacity(input.len());
    let mut map: Vec<(usize, usize)> = Vec::with_capacity(input.len());
    let mut u16_pos = 0usize;

    for ch in input.chars() {
        let u16_len = ch.len_utf16();
        let span = (u16_pos, u16_pos + u16_len);
        u16_pos += u16_len;

        match ch {
            '\u{0307}' => {}
            'İ' | 'I' | 'ı' | 'i' => {
                folded.push('i');
                map.push(span);
            }
            'Ş' | 'ş' => {
                folded.push('s');
                map.push(span);
            }
            'Ğ' | 'ğ' => {
                folded.push('g');
                map.push(span);
            }
            'Ü' | 'ü' => {
                folded.push('u');
                map.push(span);
            }
            'Ö' | 'ö' => {
                folded.push('o');
                map.push(span);
            }
            'Ç' | 'ç' => {
                folded.push('c');
                map.push(span);
            }
            _ => {
                for lc in ch.to_lowercase() {
                    folded.push(lc);
                    map.push(span);
                }
            }
        }
    }

    (folded, map)
}

fn split_unquoted_sep(raw: &str, sep: &str) -> Vec<String> {
    let chars: Vec<char> = raw.chars().collect();
    let sep_chars: Vec<char> = sep.chars().collect();
    let sep_len = sep_chars.len();
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch == '"' {
            in_quotes = !in_quotes;
            current.push(ch);
            i += 1;
        } else if !in_quotes
            && sep_len > 0
            && i + sep_len <= chars.len()
            && chars[i..i + sep_len] == sep_chars[..]
        {
            let sep_ch = sep_chars[0];
            while i < chars.len() && chars[i] == sep_ch {
                i += 1;
            }
            let t = current.trim().to_string();
            if !t.is_empty() {
                parts.push(t);
            }
            current.clear();
        } else {
            current.push(ch);
            i += 1;
        }
    }
    let tail = current.trim().to_string();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

/// Extract `name:...` and `path:...` prefixes out of a query clause, returning the remaining FTS query.
fn strip_field_prefixes(input: &str) -> (String, Vec<String>, Vec<String>) {
    let chars: Vec<char> = input.chars().collect();
    let mut remainder = String::new();
    let mut names = Vec::new();
    let mut paths = Vec::new();
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '"' {
            remainder.push('"');
            i += 1;
            while i < chars.len() && chars[i] != '"' {
                remainder.push(chars[i]);
                i += 1;
            }
            if i < chars.len() {
                remainder.push('"');
                i += 1;
            }
            continue;
        }

        let at_word_start = i == 0 || chars[i - 1].is_whitespace() || chars[i - 1] == '(';
        if at_word_start {
            let rest: String = chars[i..].iter().collect();
            let lower_rest = rest.to_ascii_lowercase();
            let matched_prefix = if lower_rest.starts_with("name:") {
                Some(("name", 5usize))
            } else if lower_rest.starts_with("path:") {
                Some(("path", 5usize))
            } else {
                None
            };

            if let Some((kind, plen)) = matched_prefix {
                i += plen;
                let mut val = String::new();
                if i < chars.len() && chars[i] == '"' {
                    i += 1;
                    while i < chars.len() && chars[i] != '"' {
                        val.push(chars[i]);
                        i += 1;
                    }
                    if i < chars.len() && chars[i] == '"' {
                        i += 1;
                    }
                } else {
                    while i < chars.len() && !chars[i].is_whitespace() && chars[i] != ')' {
                        val.push(chars[i]);
                        i += 1;
                    }
                }
                let trimmed_val = val.trim().to_string();
                if !trimmed_val.is_empty() {
                    if kind == "name" {
                        names.push(trimmed_val);
                    } else {
                        paths.push(trimmed_val);
                    }
                }
                continue;
            }
        }

        remainder.push(chars[i]);
        i += 1;
    }

    (remainder.trim().to_string(), names, paths)
}

pub fn compile_mimoscan_query(raw: &str) -> Result<CompiledQuery, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Arama sorgusu boş olamaz.".to_string());
    }

    let (clean_fts_raw, name_filters, path_filters) = strip_field_prefixes(trimmed);
    if clean_fts_raw.is_empty() {
        if name_filters.is_empty() && path_filters.is_empty() {
            return Err("Geçerli bir arama terimi girin.".to_string());
        }
        return Ok(CompiledQuery {
            fts_match: None,
            exclude_fts_match: None,
            name_filters,
            path_filters,
            positive_terms: Vec::new(),
        });
    }

    let nor_segments = split_unquoted_sep(&clean_fts_raw, "!!!");
    if nor_segments.len() >= 2 {
        let mut ex_clauses = Vec::new();
        for seg in nor_segments {
            let (fts, _terms) = compile_single_clause(&seg, false)?;
            ex_clauses.push(format!("( {fts} )"));
        }
        return Ok(CompiledQuery {
            fts_match: None,
            exclude_fts_match: Some(ex_clauses.join(" OR ")),
            name_filters,
            path_filters,
            positive_terms: Vec::new(),
        });
    }

    let segments = split_unquoted_sep(&clean_fts_raw, ",,");
    if segments.is_empty() {
        return Err("Geçerli bir arama terimi girin.".to_string());
    }

    if segments.len() == 1 {
        let single = compile_single_clause(&segments[0], false)?;
        return Ok(CompiledQuery {
            fts_match: Some(single.0),
            exclude_fts_match: None,
            name_filters,
            path_filters,
            positive_terms: single.1,
        });
    }

    let mut fts_clauses = Vec::new();
    let mut all_terms = Vec::new();
    let mut seen = std::collections::HashSet::new();

    for seg in segments {
        let (fts, terms) = compile_single_clause(&seg, false)?;
        fts_clauses.push(format!("( {fts} )"));
        for t in terms {
            let key = normalize_turkish_fold(&t);
            if seen.insert(key) {
                all_terms.push(t);
            }
        }
    }

    Ok(CompiledQuery {
        fts_match: Some(fts_clauses.join(" OR ")),
        exclude_fts_match: None,
        name_filters,
        path_filters,
        positive_terms: all_terms,
    })
}

/// Comprehensive prefix fallback: automatically converts unquoted plain words (>=3 chars)
/// into prefix wildcards (`word*`) so partial stems and prefixes match fast via FTS5 `prefix='2 3'`.
pub fn compile_comprehensive_prefix_query(raw: &str) -> Result<CompiledQuery, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Arama sorgusu boş olamaz.".to_string());
    }
    let (clean_fts_raw, name_filters, path_filters) = strip_field_prefixes(trimmed);
    if clean_fts_raw.is_empty() {
        return Err("Prefix yedeği gerekmiyor.".to_string());
    }
    if split_unquoted_sep(&clean_fts_raw, "!!!").len() >= 2 {
        return Err("Hariç tutma sorgusunda prefix yedeği uygulanmaz.".to_string());
    }
    let segments = split_unquoted_sep(&clean_fts_raw, ",,");
    if segments.is_empty() {
        return Err("Geçerli terim yok.".to_string());
    }
    if segments.len() == 1 {
        let single = compile_single_clause(&segments[0], true)?;
        return Ok(CompiledQuery {
            fts_match: Some(single.0),
            exclude_fts_match: None,
            name_filters,
            path_filters,
            positive_terms: single.1,
        });
    }
    let mut fts_clauses = Vec::new();
    let mut all_terms = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for seg in segments {
        let (fts, terms) = compile_single_clause(&seg, true)?;
        fts_clauses.push(format!("( {fts} )"));
        for t in terms {
            let key = normalize_turkish_fold(&t);
            if seen.insert(key) {
                all_terms.push(t);
            }
        }
    }
    Ok(CompiledQuery {
        fts_match: Some(fts_clauses.join(" OR ")),
        exclude_fts_match: None,
        name_filters,
        path_filters,
        positive_terms: all_terms,
    })
}

fn compile_single_clause(
    trimmed: &str,
    auto_prefix: bool,
) -> Result<(String, Vec<String>), String> {
    let mut tokens = tokenize(trimmed)?;
    if tokens.is_empty() {
        return Err("Geçerli bir arama terimi girin.".to_string());
    }

    if auto_prefix {
        for tok in &mut tokens {
            if let Token::Word(w, star) = tok {
                if !*star && w.chars().count() >= 3 {
                    *star = true;
                }
            }
        }
    }

    let positive_terms = extract_positive_terms(&tokens);
    let fts_match = tokens_to_fts5(&tokens)?;
    if fts_match.is_empty() {
        return Err("Arama sorgusu ayrıştırılamadı.".to_string());
    }

    Ok((fts_match, positive_terms))
}

fn extract_positive_terms(tokens: &[Token]) -> Vec<String> {
    let mut out = Vec::new();
    let mut negate_next = false;
    let mut seen = std::collections::HashSet::new();

    for tok in tokens {
        match tok {
            Token::Not => {
                negate_next = true;
            }
            Token::And | Token::Or | Token::LParen | Token::RParen | Token::Near(_) => {
                if !matches!(tok, Token::LParen) {
                    negate_next = false;
                }
            }
            Token::Phrase(p) => {
                if !negate_next && !p.is_empty() {
                    let key = normalize_turkish_fold(p);
                    if seen.insert(key) {
                        out.push(p.clone());
                    }
                }
                negate_next = false;
            }
            Token::Word(w, _) => {
                if !negate_next && !w.is_empty() {
                    let key = normalize_turkish_fold(w);
                    if seen.insert(key) {
                        out.push(w.clone());
                    }
                }
                negate_next = false;
            }
        }
    }
    out
}

fn tokenize(input: &str) -> Result<Vec<Token>, String> {
    let chars: Vec<char> = input.chars().collect();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            i += 1;
            continue;
        }

        match ch {
            '&' => {
                tokens.push(Token::And);
                i += 1;
            }
            '|' => {
                tokens.push(Token::Or);
                i += 1;
            }
            '!' => {
                tokens.push(Token::Not);
                i += 1;
            }
            '+' => {
                i += 1;
            }
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            '"' => {
                i += 1;
                let mut buf = String::new();
                while i < chars.len() && chars[i] != '"' {
                    buf.push(chars[i]);
                    i += 1;
                }
                if i < chars.len() && chars[i] == '"' {
                    i += 1;
                }
                let phrase = buf.trim().to_string();
                if !phrase.is_empty() {
                    tokens.push(Token::Phrase(phrase));
                }
            }
            '-' if chars.get(i + 1) == Some(&'-') && chars.get(i + 2) == Some(&'-') => {
                while i < chars.len() && chars[i] == '-' {
                    i += 1;
                }
                tokens.push(Token::And);
            }
            _ => {
                let mut buf = String::new();
                while i < chars.len() {
                    let c = chars[i];
                    if c.is_whitespace()
                        || matches!(c, '&' | '|' | '!' | '(' | ')' | '"')
                        || (c == '-'
                            && chars.get(i + 1) == Some(&'-')
                            && chars.get(i + 2) == Some(&'-'))
                    {
                        break;
                    }
                    buf.push(c);
                    i += 1;
                }

                let upper = buf.to_ascii_uppercase();
                if upper == "AND" {
                    tokens.push(Token::And);
                } else if upper == "OR" {
                    tokens.push(Token::Or);
                } else if upper == "NOT" {
                    tokens.push(Token::Not);
                } else if let Some(rest) = upper.strip_prefix("NEAR/") {
                    let dist = rest.parse::<u32>().unwrap_or(10);
                    tokens.push(Token::Near(dist));
                } else if upper == "NEAR" {
                    tokens.push(Token::Near(10));
                } else {
                    let has_star = buf.ends_with('*') && buf.len() > 1;
                    let clean = if has_star {
                        buf[..buf.len() - 1].to_string()
                    } else {
                        buf
                    };
                    if !clean.is_empty() {
                        tokens.push(Token::Word(clean, has_star));
                    }
                }
            }
        }
    }

    Ok(tokens)
}

fn format_fts_atom(text: &str, wildcard: bool) -> String {
    let folded = normalize_turkish_fold(text);
    let escaped = folded.replace('"', "\"\"");
    if wildcard {
        format!("\"{escaped}\"*")
    } else {
        format!("\"{escaped}\"")
    }
}

fn is_operand_end(tok: &Token) -> bool {
    matches!(tok, Token::RParen | Token::Phrase(_) | Token::Word(_, _))
}

fn is_operand_start(tok: &Token) -> bool {
    matches!(tok, Token::LParen | Token::Phrase(_) | Token::Word(_, _))
}

fn tokens_to_fts5(tokens: &[Token]) -> Result<String, String> {
    let mut collapsed: Vec<TokenOrRaw> = Vec::with_capacity(tokens.len());
    let mut i = 0;
    while i < tokens.len() {
        if let Token::Near(dist) = tokens[i] {
            if let (Some(prev), Some(next)) = (collapsed.pop(), tokens.get(i + 1)) {
                let left = prev.into_fts();
                let right = match next {
                    Token::Phrase(p) => format_fts_atom(p, false),
                    Token::Word(w, star) => format_fts_atom(w, *star),
                    _ => {
                        return Err("NEAR operatörü iki terim arasında kullanılmalıdır.".to_string())
                    }
                };
                collapsed.push(TokenOrRaw::Raw(format!("NEAR({left} {right}, {dist})")));
                i += 2;
                continue;
            } else {
                return Err("NEAR operatörü iki terim arasında kullanılmalıdır.".to_string());
            }
        }
        collapsed.push(TokenOrRaw::Tok(tokens[i].clone()));
        i += 1;
    }

    let mut parts: Vec<String> = Vec::new();
    let mut paren_depth: i32 = 0;

    for idx in 0..collapsed.len() {
        let cur = &collapsed[idx];
        if idx > 0 {
            let prev = &collapsed[idx - 1];
            let prev_end = matches!(prev, TokenOrRaw::Raw(_))
                || matches!(prev, TokenOrRaw::Tok(t) if is_operand_end(t));
            let cur_start = matches!(cur, TokenOrRaw::Raw(_))
                || matches!(cur, TokenOrRaw::Tok(t) if is_operand_start(t));
            let cur_is_not = matches!(cur, TokenOrRaw::Tok(Token::Not));

            if prev_end && (cur_start || cur_is_not) {
                if !cur_is_not {
                    parts.push("AND".to_string());
                } else {
                    parts.push("NOT".to_string());
                    continue;
                }
            }
        }

        match cur {
            TokenOrRaw::Raw(s) => parts.push(s.clone()),
            TokenOrRaw::Tok(Token::And) => {
                if !parts.is_empty()
                    && !matches!(
                        parts.last().map(|s| s.as_str()),
                        Some("AND" | "OR" | "NOT" | "(")
                    )
                {
                    parts.push("AND".to_string());
                }
            }
            TokenOrRaw::Tok(Token::Or) => {
                if !parts.is_empty()
                    && !matches!(
                        parts.last().map(|s| s.as_str()),
                        Some("AND" | "OR" | "NOT" | "(")
                    )
                {
                    parts.push("OR".to_string());
                }
            }
            TokenOrRaw::Tok(Token::Not) => {
                if parts.is_empty() || matches!(parts.last().map(|s| s.as_str()), Some("(")) {
                    return Err(
                        "SQLite FTS5 sorgusu tek başına NOT (!) ile başlayamaz; önce bir terim yazın (ör. `rapor !taslak`)."
                            .to_string(),
                    );
                }
                if !matches!(parts.last().map(|s| s.as_str()), Some("NOT")) {
                    parts.push("NOT".to_string());
                }
            }
            TokenOrRaw::Tok(Token::LParen) => {
                paren_depth += 1;
                parts.push("(".to_string());
            }
            TokenOrRaw::Tok(Token::RParen) => {
                if paren_depth > 0 {
                    paren_depth -= 1;
                    while matches!(parts.last().map(|s| s.as_str()), Some("AND" | "OR" | "NOT")) {
                        parts.pop();
                    }
                    if matches!(parts.last().map(|s| s.as_str()), Some("(")) {
                        parts.pop();
                    } else {
                        parts.push(")".to_string());
                    }
                }
            }
            TokenOrRaw::Tok(Token::Phrase(p)) => parts.push(format_fts_atom(p, false)),
            TokenOrRaw::Tok(Token::Word(w, star)) => parts.push(format_fts_atom(w, *star)),
            TokenOrRaw::Tok(Token::Near(_)) => {}
        }
    }

    while matches!(
        parts.last().map(|s| s.as_str()),
        Some("AND" | "OR" | "NOT" | "(")
    ) {
        if parts.last().map(|s| s.as_str()) == Some("(") {
            paren_depth -= 1;
        }
        parts.pop();
    }

    while paren_depth > 0 {
        parts.push(")".to_string());
        paren_depth -= 1;
    }

    Ok(parts.join(" "))
}

#[derive(Clone)]
enum TokenOrRaw {
    Tok(Token),
    Raw(String),
}

impl TokenOrRaw {
    fn into_fts(self) -> String {
        match self {
            TokenOrRaw::Raw(s) => s,
            TokenOrRaw::Tok(Token::Phrase(p)) => format_fts_atom(&p, false),
            TokenOrRaw::Tok(Token::Word(w, star)) => format_fts_atom(&w, star),
            _ => String::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiles_mimoscan_boolean_syntax() {
        let q = compile_mimoscan_query("work & (documents | data) !temp").unwrap();
        assert_eq!(
            q.fts_match.as_deref(),
            Some("\"work\" AND ( \"documents\" OR \"data\" ) NOT \"temp\"")
        );
        assert_eq!(q.positive_terms, vec!["work", "documents", "data"]);
    }

    #[test]
    fn compiles_double_comma_separated_multi_terms_and_keeps_single_comma() {
        let q = compile_mimoscan_query("mesut,, demirci,, bisiklet").unwrap();
        assert_eq!(
            q.fts_match.as_deref(),
            Some("( \"mesut\" ) OR ( \"demirci\" ) OR ( \"bisiklet\" )")
        );
        assert_eq!(q.positive_terms, vec!["mesut", "demirci", "bisiklet"]);

        let single = compile_mimoscan_query("mesut,demirci").unwrap();
        assert_eq!(single.fts_match.as_deref(), Some("\"mesut,demirci\""));
    }

    #[test]
    fn extracts_name_and_path_filters() {
        let q = compile_mimoscan_query("name:rehber path:2019 mesut").unwrap();
        assert_eq!(q.name_filters, vec!["rehber"]);
        assert_eq!(q.path_filters, vec!["2019"]);
        assert_eq!(q.fts_match.as_deref(), Some("\"mesut\""));

        let name_only = compile_mimoscan_query("name:\"bisiklet listesi\"").unwrap();
        assert_eq!(name_only.name_filters, vec!["bisiklet listesi"]);
        assert_eq!(name_only.fts_match, None);
    }

    #[test]
    fn folds_turkish_dotted_and_dotless_i() {
        assert_eq!(
            normalize_turkish_fold("MESUT DEMİRCİ BİÇİCİ"),
            "mesut demirci bicici"
        );
        let q = compile_mimoscan_query("DEMİRCİ").unwrap();
        assert_eq!(q.fts_match.as_deref(), Some("\"demirci\""));
    }

    #[test]
    fn compiles_near_and_phrase() {
        let q = compile_mimoscan_query("\"annual report\" NEAR/5 summary").unwrap();
        assert_eq!(
            q.fts_match.as_deref(),
            Some("NEAR(\"annual report\" \"summary\", 5)")
        );
        assert_eq!(q.positive_terms, vec!["annual report", "summary"]);
    }

    #[test]
    fn compiles_implicit_and_and_wildcard() {
        let q = compile_mimoscan_query("rust tauri*").unwrap();
        assert_eq!(q.fts_match.as_deref(), Some("\"rust\" AND \"tauri\"*"));
    }

    #[test]
    fn rejects_leading_not() {
        assert!(compile_mimoscan_query("!temp").is_err());
    }

    #[test]
    fn compiles_triple_dash_and_triple_bang_nor() {
        let both = compile_mimoscan_query("mesut---demirci").unwrap();
        assert_eq!(both.fts_match.as_deref(), Some("\"mesut\" AND \"demirci\""));
        assert_eq!(both.exclude_fts_match, None);
        assert_eq!(both.positive_terms, vec!["mesut", "demirci"]);

        let neither = compile_mimoscan_query("mesut!!!demirci").unwrap();
        assert_eq!(neither.fts_match, None);
        assert_eq!(
            neither.exclude_fts_match.as_deref(),
            Some("( \"mesut\" ) OR ( \"demirci\" )")
        );
        assert!(neither.positive_terms.is_empty());
    }
}
