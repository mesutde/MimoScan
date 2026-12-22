use lopdf::content::Content;
use lopdf::{dictionary, Document, Object, ObjectId, Stream};
use std::collections::{BTreeMap, HashMap};
use std::path::Path;

pub struct PdfSection<'a> {
    pub idx: usize,
    pub name: &'a str,
    pub path: &'a str,
    pub ext: &'a str,
    pub size: u64,
    pub encoding: &'a str,
    pub is_code: bool,
    pub text: &'a str,
}

fn is_spreadsheet_ext(ext: &str) -> bool {
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "csv" | "tsv" | "xlsx" | "xlsm" | "xlsb" | "xls" | "ods" | "et" | "ett"
    )
}

struct TableBlock {
    sheet_title: Option<String>,
    rows: Vec<Vec<String>>,
}

fn detect_delim(lines: &[&str], ext: &str) -> char {
    let lower = ext.to_ascii_lowercase();
    if lower == "tsv" || lower != "csv" {
        if lines.iter().any(|l| l.contains('\t')) {
            return '\t';
        }
        if lower != "csv" {
            return '\t';
        }
    }
    let mut tabs = 0usize;
    let mut semis = 0usize;
    let mut commas = 0usize;
    for l in lines.iter().take(12) {
        let mut in_q = false;
        for ch in l.chars() {
            if ch == '"' {
                in_q = !in_q;
            } else if !in_q {
                match ch {
                    '\t' => tabs += 1,
                    ';' => semis += 1,
                    ',' => commas += 1,
                    _ => {}
                }
            }
        }
    }
    if tabs >= semis && tabs >= commas && tabs > 0 {
        '\t'
    } else if semis > commas {
        ';'
    } else {
        ','
    }
}

fn parse_delimited_row(line: &str, delim: char) -> Vec<String> {
    if delim == '\t' {
        return line.split('\t').map(|s| s.trim().to_string()).collect();
    }
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut chars = line.chars().peekable();
    let mut in_quotes = false;
    while let Some(ch) = chars.next() {
        if in_quotes {
            if ch == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    cur.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                cur.push(ch);
            }
        } else if ch == '"' && cur.is_empty() {
            in_quotes = true;
        } else if ch == delim {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    cells.push(cur.trim().to_string());
    cells
}

fn parse_spreadsheet_tables(text: &str, ext: &str) -> Vec<TableBlock> {
    let mut blocks: Vec<TableBlock> = Vec::new();
    let mut cur_title: Option<String> = None;
    let mut cur_lines: Vec<&str> = Vec::new();

    let flush = |title: &mut Option<String>, lines: &mut Vec<&str>, out: &mut Vec<TableBlock>| {
        let non_empty: Vec<&str> = lines
            .iter()
            .copied()
            .filter(|l| !l.trim().is_empty())
            .collect();
        if !non_empty.is_empty() {
            let delim = detect_delim(&non_empty, ext);
            let mut rows: Vec<Vec<String>> = non_empty
                .into_iter()
                .map(|l| parse_delimited_row(l, delim))
                .collect();
            let max_cols = rows.iter().map(|r| r.len()).max().unwrap_or(1).clamp(1, 16);
            for r in &mut rows {
                if r.len() > max_cols {
                    let overflow = r.split_off(max_cols - 1).join(" | ");
                    r.push(overflow);
                }
                while r.len() < max_cols {
                    r.push(String::new());
                }
            }
            out.push(TableBlock {
                sheet_title: title.take(),
                rows,
            });
        } else {
            *title = None;
        }
        lines.clear();
    };

    let normalized = text.replace('\r', "");
    for raw in normalized.lines() {
        let trimmed = raw.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') && trimmed.len() <= 64 {
            flush(&mut cur_title, &mut cur_lines, &mut blocks);
            cur_title = Some(trimmed.trim_matches(&['[', ']'][..]).to_string());
        } else {
            cur_lines.push(raw);
        }
    }
    flush(&mut cur_title, &mut cur_lines, &mut blocks);
    blocks
}

fn compute_col_widths(
    ttf: &ParsedTtf,
    rows: &[Vec<String>],
    font_size: f32,
    total_w: f32,
) -> Vec<f32> {
    let cols = rows.first().map(|r| r.len()).unwrap_or(1).max(1);
    let mut desired = vec![34.0f32; cols];
    for row in rows.iter().take(60) {
        for (c, cell) in row.iter().enumerate() {
            if c < cols {
                let w = (ttf.text_width_pt(cell, font_size) + 12.0).clamp(32.0, 210.0);
                if w > desired[c] {
                    desired[c] = w;
                }
            }
        }
    }
    let sum: f32 = desired.iter().sum::<f32>().max(1.0);
    let min_col = (total_w / cols as f32).min(36.0);
    let mut widths: Vec<f32> = desired
        .into_iter()
        .map(|w| (w / sum * total_w).max(min_col))
        .collect();
    let new_sum: f32 = widths.iter().sum::<f32>().max(1.0);
    for w in &mut widths {
        *w = *w / new_sum * total_w;
    }
    widths
}

#[derive(Clone, Copy)]
enum FontRole {
    Regular,
    Bold,
    Mono,
}

impl FontRole {
    fn pdf_name(self) -> &'static [u8] {
        match self {
            FontRole::Regular => b"F1",
            FontRole::Bold => b"F2",
            FontRole::Mono => b"F3",
        }
    }

    fn postscript_name(self) -> &'static str {
        match self {
            FontRole::Regular => "MimoSans",
            FontRole::Bold => "MimoSans-Bold",
            FontRole::Mono => "MimoMono",
        }
    }
}

struct ParsedTtf {
    bytes: Vec<u8>,
    units_per_em: u16,
    ascent: i16,
    descent: i16,
    bbox: [i16; 4],
    widths: Vec<u16>,
    char_to_gid: HashMap<u32, u16>,
    used_gids: BTreeMap<u16, char>,
}

fn be_u16(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2)
        .map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn be_i16(data: &[u8], off: usize) -> Option<i16> {
    data.get(off..off + 2)
        .map(|b| i16::from_be_bytes([b[0], b[1]]))
}

fn be_u32(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

impl ParsedTtf {
    fn from_bytes(bytes: Vec<u8>) -> Result<Self, String> {
        let num_tables = be_u16(&bytes, 4).ok_or("Geçersiz TTF başlığı")? as usize;
        let mut tables: HashMap<[u8; 4], (usize, usize)> = HashMap::new();
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            if rec + 16 > bytes.len() {
                break;
            }
            let tag = [bytes[rec], bytes[rec + 1], bytes[rec + 2], bytes[rec + 3]];
            let off = be_u32(&bytes, rec + 8).unwrap_or(0) as usize;
            let len = be_u32(&bytes, rec + 12).unwrap_or(0) as usize;
            if off.saturating_add(len) <= bytes.len() {
                tables.insert(tag, (off, len));
            }
        }

        let (head_off, _) = tables.get(b"head").copied().ok_or("TTF head tablosu yok")?;
        let units_per_em = be_u16(&bytes, head_off + 18).unwrap_or(1000).max(1);
        let bbox = [
            be_i16(&bytes, head_off + 36).unwrap_or(-200),
            be_i16(&bytes, head_off + 38).unwrap_or(-250),
            be_i16(&bytes, head_off + 40).unwrap_or(1200),
            be_i16(&bytes, head_off + 42).unwrap_or(1000),
        ];

        let (hhea_off, _) = tables.get(b"hhea").copied().ok_or("TTF hhea tablosu yok")?;
        let ascent = be_i16(&bytes, hhea_off + 4).unwrap_or(800);
        let descent = be_i16(&bytes, hhea_off + 6).unwrap_or(-200);
        let num_hmetrics = be_u16(&bytes, hhea_off + 34).unwrap_or(1) as usize;

        let (maxp_off, _) = tables.get(b"maxp").copied().ok_or("TTF maxp tablosu yok")?;
        let num_glyphs = be_u16(&bytes, maxp_off + 4).unwrap_or(1) as usize;

        let (hmtx_off, _) = tables.get(b"hmtx").copied().ok_or("TTF hmtx tablosu yok")?;
        let mut widths = Vec::with_capacity(num_glyphs.max(1));
        let last_aw = if num_hmetrics > 0 {
            be_u16(&bytes, hmtx_off + (num_hmetrics - 1) * 4).unwrap_or(units_per_em / 2)
        } else {
            units_per_em / 2
        };
        for gid in 0..num_glyphs {
            let aw = if gid < num_hmetrics {
                be_u16(&bytes, hmtx_off + gid * 4).unwrap_or(last_aw)
            } else {
                last_aw
            };
            widths.push(aw);
        }

        let (cmap_off, cmap_len) = tables.get(b"cmap").copied().ok_or("TTF cmap tablosu yok")?;
        let cmap = &bytes[cmap_off..cmap_off + cmap_len];
        let char_to_gid = parse_cmap_subtables(cmap);

        Ok(Self {
            bytes,
            units_per_em,
            ascent,
            descent,
            bbox,
            widths,
            char_to_gid,
            used_gids: BTreeMap::new(),
        })
    }

    fn scale_1000(&self, val: i32) -> i64 {
        ((val as f64) * 1000.0 / (self.units_per_em as f64)).round() as i64
    }

    fn gid_for_char(&self, ch: char) -> u16 {
        if let Some(&g) = self.char_to_gid.get(&(ch as u32)) {
            if g != 0 {
                return g;
            }
        }
        // ASCII fallback for common punctuation if missing
        let fallback = match ch {
            '\u{00A0}' => ' ',
            '\u{2013}' | '\u{2014}' => '-',
            '\u{2018}' | '\u{2019}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2022}' => '*',
            _ => '?',
        };
        self.char_to_gid
            .get(&(fallback as u32))
            .copied()
            .unwrap_or(0)
    }

    fn char_width_pt(&self, ch: char, font_size: f32) -> f32 {
        let gid = self.gid_for_char(ch);
        let aw = self
            .widths
            .get(gid as usize)
            .copied()
            .unwrap_or(self.units_per_em / 2);
        (aw as f32) * font_size / (self.units_per_em as f32)
    }

    fn text_width_pt(&self, text: &str, font_size: f32) -> f32 {
        let mut w = 0.0f32;
        for ch in text.chars() {
            if ch == '\t' {
                w += self.char_width_pt(' ', font_size) * 4.0;
            } else if !ch.is_control() {
                w += self.char_width_pt(ch, font_size);
            }
        }
        w
    }

    fn encode_hex(&mut self, text: &str) -> String {
        let mut hex = String::with_capacity(text.len() * 4 + 2);
        hex.push('<');
        for ch in text.chars() {
            if ch == '\t' {
                let sp = self.gid_for_char(' ');
                self.used_gids.entry(sp).or_insert(' ');
                for _ in 0..4 {
                    hex.push_str(&format!("{sp:04X}"));
                }
            } else if !ch.is_control() {
                let mapped_ch = if self.char_to_gid.contains_key(&(ch as u32)) {
                    ch
                } else {
                    '?'
                };
                let gid = self.gid_for_char(mapped_ch);
                self.used_gids.entry(gid).or_insert(mapped_ch);
                hex.push_str(&format!("{gid:04X}"));
            }
        }
        hex.push('>');
        hex
    }

    fn widths_array(&self) -> Vec<Object> {
        let mut arr = Vec::new();
        for &gid in self.used_gids.keys() {
            let aw = self
                .widths
                .get(gid as usize)
                .copied()
                .unwrap_or(self.units_per_em / 2) as i32;
            let scaled = self.scale_1000(aw);
            arr.push(Object::Integer(gid as i64));
            arr.push(Object::Array(vec![Object::Integer(scaled)]));
        }
        arr
    }

    fn to_unicode_cmap(&self) -> Vec<u8> {
        let mut s = String::from(
            "/CIDInit /ProcSet findresource begin\n\
             12 dict begin\n\
             begincmap\n\
             /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
             /CMapName /Adobe-Identity-UCS def\n\
             /CMapType 2 def\n\
             1 begincodespacerange\n\
             <0000> <FFFF>\n\
             endcodespacerange\n",
        );

        let entries: Vec<(u16, char)> = self.used_gids.iter().map(|(&g, &c)| (g, c)).collect();
        for chunk in entries.chunks(100) {
            s.push_str(&format!("{} beginbfchar\n", chunk.len()));
            for &(gid, ch) in chunk {
                let mut u16_buf = [0u16; 2];
                let slice = ch.encode_utf16(&mut u16_buf);
                let u_hex: String = slice.iter().map(|u| format!("{u:04X}")).collect();
                s.push_str(&format!("<{gid:04X}> <{u_hex}>\n"));
            }
            s.push_str("endbfchar\n");
        }

        s.push_str(
            "endcmap\n\
             CMapName currentdict /CMap defineresource pop\n\
             end\n\
             end\n",
        );
        s.into_bytes()
    }
}

fn parse_cmap_subtables(cmap: &[u8]) -> HashMap<u32, u16> {
    let mut map = HashMap::new();
    let num_tables = be_u16(cmap, 2).unwrap_or(0) as usize;
    let mut best_f4: Option<usize> = None;
    let mut best_f12: Option<usize> = None;

    for i in 0..num_tables {
        let rec = 4 + i * 8;
        if rec + 8 > cmap.len() {
            break;
        }
        let pid = be_u16(cmap, rec).unwrap_or(0);
        let eid = be_u16(cmap, rec + 2).unwrap_or(0);
        let off = be_u32(cmap, rec + 4).unwrap_or(0) as usize;
        if off + 4 > cmap.len() {
            continue;
        }
        let fmt = be_u16(cmap, off).unwrap_or(0);
        if (pid == 3 && eid == 10 || pid == 0 && eid >= 3) && fmt == 12 {
            best_f12 = Some(off);
        } else if ((pid == 3 && eid == 1) || pid == 0) && fmt == 4 {
            best_f4.get_or_insert(off);
        }
    }

    if let Some(off) = best_f4 {
        parse_cmap_format4(&cmap[off..], &mut map);
    }
    if map.is_empty() {
        if let Some(off) = best_f12 {
            parse_cmap_format12(&cmap[off..], &mut map);
        }
    }
    map
}

fn parse_cmap_format4(sub: &[u8], out: &mut HashMap<u32, u16>) {
    let seg_count = (be_u16(sub, 6).unwrap_or(0) / 2) as usize;
    let end_base = 14usize;
    let start_base = end_base + seg_count * 2 + 2;
    let delta_base = start_base + seg_count * 2;
    let range_base = delta_base + seg_count * 2;
    if range_base + seg_count * 2 > sub.len() {
        return;
    }
    for i in 0..seg_count {
        let end_code = be_u16(sub, end_base + i * 2).unwrap_or(0xFFFF);
        let start_code = be_u16(sub, start_base + i * 2).unwrap_or(0xFFFF);
        if start_code == 0xFFFF && end_code == 0xFFFF {
            continue;
        }
        let id_delta = be_i16(sub, delta_base + i * 2).unwrap_or(0) as i32;
        let range_field_off = range_base + i * 2;
        let id_range_offset = be_u16(sub, range_field_off).unwrap_or(0) as usize;

        for cp in start_code..=end_code {
            let gid = if id_range_offset == 0 {
                (cp as i32 + id_delta) as u16
            } else {
                let glyph_off =
                    range_field_off + id_range_offset + 2 * ((cp - start_code) as usize);
                let raw = be_u16(sub, glyph_off).unwrap_or(0);
                if raw == 0 {
                    0
                } else {
                    (raw as i32 + id_delta) as u16
                }
            };
            if gid != 0 {
                out.insert(cp as u32, gid);
            }
        }
    }
}

fn parse_cmap_format12(sub: &[u8], out: &mut HashMap<u32, u16>) {
    let n_groups = be_u32(sub, 12).unwrap_or(0) as usize;
    for i in 0..n_groups {
        let off = 16 + i * 12;
        if off + 12 > sub.len() {
            break;
        }
        let s = be_u32(sub, off).unwrap_or(0);
        let e = be_u32(sub, off + 4).unwrap_or(0).min(0xFFFF);
        let start_gid = be_u32(sub, off + 8).unwrap_or(0);
        if s > 0xFFFF {
            continue;
        }
        for cp in s..=e {
            let gid = (start_gid + (cp - s)) as u16;
            if gid != 0 {
                out.insert(cp, gid);
            }
        }
    }
}

fn load_font_pair() -> Result<(ParsedTtf, ParsedTtf, ParsedTtf), String> {
    let find_bytes = |candidates: &[&str]| -> Result<Vec<u8>, String> {
        for c in candidates {
            let p = Path::new(c);
            if p.is_file() {
                if let Ok(b) = std::fs::read(p) {
                    return Ok(b);
                }
            }
        }
        Err(format!(
            "Sistem yazı tipi bulunamadı: {}",
            candidates.join(", ")
        ))
    };

    let reg = find_bytes(&[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\tahoma.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    ])?;
    let bold = find_bytes(&[
        r"C:\Windows\Fonts\segoeuib.ttf",
        r"C:\Windows\Fonts\arialbd.ttf",
        r"C:\Windows\Fonts\tahomabd.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
    ])?;
    let mono = find_bytes(&[
        r"C:\Windows\Fonts\consola.ttf",
        r"C:\Windows\Fonts\cour.ttf",
        r"C:\Windows\Fonts\lucon.ttf",
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
    ])?;

    Ok((
        ParsedTtf::from_bytes(reg)?,
        ParsedTtf::from_bytes(bold)?,
        ParsedTtf::from_bytes(mono)?,
    ))
}

struct FontBank {
    regular: ParsedTtf,
    bold: ParsedTtf,
    mono: ParsedTtf,
}

impl FontBank {
    fn get(&self, role: FontRole) -> &ParsedTtf {
        match role {
            FontRole::Regular => &self.regular,
            FontRole::Bold => &self.bold,
            FontRole::Mono => &self.mono,
        }
    }

    fn get_mut(&mut self, role: FontRole) -> &mut ParsedTtf {
        match role {
            FontRole::Regular => &mut self.regular,
            FontRole::Bold => &mut self.bold,
            FontRole::Mono => &mut self.mono,
        }
    }
}

fn wrap_single_line(ttf: &ParsedTtf, line: &str, font_size: f32, max_w: f32) -> Vec<String> {
    let clean = line.replace('\t', "    ").replace('\r', "");
    if clean.is_empty() {
        return vec![String::new()];
    }
    if ttf.text_width_pt(&clean, font_size) <= max_w {
        return vec![clean];
    }

    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_w = 0.0f32;
    let mut last_break_char_idx: Option<usize> = None;

    for ch in clean.chars() {
        if ch.is_control() {
            continue;
        }
        let cw = ttf.char_width_pt(ch, font_size);
        if cur_w + cw > max_w && !cur.is_empty() {
            if let Some(brk) = last_break_char_idx {
                let split_byte = cur
                    .char_indices()
                    .nth(brk + 1)
                    .map(|(idx, _)| idx)
                    .unwrap_or(cur.len());
                let head = cur[..split_byte].trim_end().to_string();
                let tail = cur[split_byte..].trim_start().to_string();
                out.push(head);
                cur = tail;
                cur.push(ch);
                cur_w = ttf.text_width_pt(&cur, font_size);
                last_break_char_idx = None;
                continue;
            }
            out.push(std::mem::take(&mut cur));
            cur.push(ch);
            cur_w = cw;
            last_break_char_idx = None;
        } else {
            let char_idx = cur.chars().count();
            if ch == ' ' || ch == '/' || ch == '\\' || ch == '-' || ch == ',' {
                last_break_char_idx = Some(char_idx);
            }
            cur.push(ch);
            cur_w += cw;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

fn wrap_paragraph_lines(ttf: &ParsedTtf, text: &str, font_size: f32, max_w: f32) -> Vec<String> {
    let mut all = Vec::new();
    let normalized = text.replace('\r', "");
    for raw in normalized.lines() {
        all.extend(wrap_single_line(ttf, raw, font_size, max_w));
    }
    all
}

const PAGE_W: f32 = 595.28;
const PAGE_H: f32 = 841.89;
const MARGIN_X: f32 = 40.0;
const CONTENT_W: f32 = PAGE_W - MARGIN_X * 2.0;
const TOP_Y: f32 = PAGE_H - 42.0;
const BOTTOM_Y: f32 = 46.0;

struct PdfBuilder {
    fonts: FontBank,
    pages: Vec<String>,
    cur: String,
    y: f32,
}

impl PdfBuilder {
    fn new(fonts: FontBank) -> Self {
        Self {
            fonts,
            pages: Vec::new(),
            cur: String::new(),
            y: TOP_Y,
        }
    }

    fn finish_page(&mut self) {
        if !self.cur.is_empty() || self.pages.is_empty() {
            self.pages.push(std::mem::take(&mut self.cur));
        }
        self.y = TOP_Y;
    }

    fn ensure_space(&mut self, height: f32) {
        if self.y - height < BOTTOM_Y && (TOP_Y - self.y) > 4.0 {
            self.finish_page();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_rect(
        &mut self,
        x: f32,
        y_bottom: f32,
        w: f32,
        h: f32,
        fill_rgb: Option<(f32, f32, f32)>,
        stroke_rgb: Option<(f32, f32, f32)>,
        line_w: f32,
    ) {
        let mut ops = String::from("q\n");
        if let Some((r, g, b)) = fill_rgb {
            ops.push_str(&format!("{r:.3} {g:.3} {b:.3} rg\n"));
        }
        if let Some((r, g, b)) = stroke_rgb {
            ops.push_str(&format!("{r:.3} {g:.3} {b:.3} RG\n{line_w:.2} w\n"));
        }
        let cmd = match (fill_rgb.is_some(), stroke_rgb.is_some()) {
            (true, true) => "B",
            (true, false) => "f",
            (false, true) => "S",
            (false, false) => "n",
        };
        ops.push_str(&format!("{x:.2} {y_bottom:.2} {w:.2} {h:.2} re {cmd}\nQ\n"));
        self.cur.push_str(&ops);
    }

    fn draw_hline(&mut self, x1: f32, x2: f32, y: f32, rgb: (f32, f32, f32), width: f32) {
        self.cur.push_str(&format!(
            "q\n{:.3} {:.3} {:.3} RG\n{:.2} w\n{:.2} {:.2} m {:.2} {:.2} l S\nQ\n",
            rgb.0, rgb.1, rgb.2, width, x1, y, x2, y
        ));
    }

    fn draw_text_line(
        &mut self,
        role: FontRole,
        size: f32,
        x: f32,
        baseline_y: f32,
        rgb: (f32, f32, f32),
        text: &str,
    ) {
        if text.is_empty() {
            return;
        }
        let hex = self.fonts.get_mut(role).encode_hex(text);
        let fname = std::str::from_utf8(role.pdf_name()).unwrap_or("F1");
        self.cur.push_str(&format!(
            "BT\n/{fname} {size:.1} Tf\n{:.3} {:.3} {:.3} rg\n1 0 0 1 {x:.2} {baseline_y:.2} Tm\n{hex} Tj\nET\n",
            rgb.0, rgb.1, rgb.2
        ));
    }

    fn draw_table_row(
        &mut self,
        row: &[String],
        col_widths: &[f32],
        font_size: f32,
        is_header: bool,
        zebra: bool,
    ) {
        let role = if is_header {
            FontRole::Bold
        } else {
            FontRole::Regular
        };
        let line_h = font_size + 3.2;
        let pad_x = 4.5;
        let pad_top = 4.0;
        let pad_bot = 3.5;

        let mut wrapped_cells: Vec<Vec<String>> = Vec::with_capacity(row.len());
        let mut max_lines = 1usize;
        for (c, cell) in row.iter().enumerate() {
            let cw = (col_widths.get(c).copied().unwrap_or(60.0) - pad_x * 2.0).max(14.0);
            let lines = wrap_single_line(self.fonts.get(role), cell, font_size, cw);
            if lines.len() > max_lines {
                max_lines = lines.len();
            }
            wrapped_cells.push(lines);
        }
        let row_h = (max_lines as f32) * line_h + pad_top + pad_bot;
        let y_bottom = self.y - row_h;

        let fill = if is_header {
            (0.118, 0.251, 0.686) // Corporate blue #1e40af
        } else if zebra {
            (0.957, 0.969, 0.992) // Soft slate tint #f4f7fd
        } else {
            (1.0, 1.0, 1.0)
        };
        let border = if is_header {
            (0.094, 0.200, 0.545)
        } else {
            (0.835, 0.867, 0.914)
        };
        let text_rgb = if is_header {
            (1.0, 1.0, 1.0)
        } else {
            (0.075, 0.102, 0.165)
        };

        let mut x = MARGIN_X;
        for (c, cell_lines) in wrapped_cells.iter().enumerate() {
            let cw = col_widths.get(c).copied().unwrap_or(60.0);
            self.draw_rect(x, y_bottom, cw, row_h, Some(fill), Some(border), 0.45);
            for (li, text_line) in cell_lines.iter().enumerate() {
                let baseline = self.y - pad_top - font_size - (li as f32) * line_h + 1.0;
                self.draw_text_line(role, font_size, x + pad_x, baseline, text_rgb, text_line);
            }
            x += cw;
        }
        self.y = y_bottom;
    }

    fn render_table_blocks(&mut self, text: &str, ext: &str) {
        let blocks = parse_spreadsheet_tables(text, ext);
        if blocks.is_empty() {
            return;
        }
        for block in blocks {
            if block.rows.is_empty() {
                continue;
            }
            let cols = block.rows[0].len().max(1);
            let font_size = if cols <= 5 {
                8.5
            } else if cols <= 8 {
                7.8
            } else {
                7.0
            };
            let col_widths =
                compute_col_widths(&self.fonts.regular, &block.rows, font_size, CONTENT_W);

            if let Some(ref stitle) = block.sheet_title {
                self.ensure_space(44.0);
                self.draw_text_line(
                    FontRole::Bold,
                    9.5,
                    MARGIN_X,
                    self.y - 10.5,
                    (0.114, 0.306, 0.847),
                    stitle,
                );
                self.y -= 15.0;
            }

            let header = &block.rows[0];
            let has_data = block.rows.len() > 1;
            let est_header_h = font_size + 14.0;
            if has_data {
                self.ensure_space(est_header_h * 2.0 + 6.0);
            } else {
                self.ensure_space(est_header_h + 4.0);
            }
            self.draw_table_row(header, &col_widths, font_size, true, false);

            for (r_idx, row) in block.rows.iter().skip(1).enumerate() {
                let line_h = font_size + 3.2;
                let mut max_lines = 1usize;
                for (c, cell) in row.iter().enumerate() {
                    let cw = (col_widths.get(c).copied().unwrap_or(60.0) - 9.0).max(14.0);
                    let lcnt = wrap_single_line(&self.fonts.regular, cell, font_size, cw).len();
                    if lcnt > max_lines {
                        max_lines = lcnt;
                    }
                }
                let needed_h = (max_lines as f32) * line_h + 7.5;
                if self.y - needed_h < BOTTOM_Y && (TOP_Y - self.y) > 4.0 {
                    self.finish_page();
                    // Repeat corporate column header on continuation page
                    self.draw_table_row(header, &col_widths, font_size, true, false);
                }
                self.draw_table_row(row, &col_widths, font_size, false, r_idx % 2 == 1);
            }
            self.y -= 10.0;
        }
    }
}

pub fn generate_merged_pdf(
    title: &str,
    created_at: &str,
    sections: &[PdfSection<'_>],
) -> Result<Vec<u8>, String> {
    let (regular, bold, mono) = load_font_pair()?;
    let mut b = PdfBuilder::new(FontBank {
        regular,
        bold,
        mono,
    });

    // Document Title + Meta
    let title_lines = wrap_single_line(&b.fonts.bold, title, 16.0, CONTENT_W);
    for line in &title_lines {
        b.ensure_space(21.0);
        b.draw_text_line(
            FontRole::Bold,
            16.0,
            MARGIN_X,
            b.y - 14.0,
            (0.114, 0.306, 0.847),
            line,
        );
        b.y -= 21.0;
    }
    let meta = format!(
        "Oluşturulma: {created_at} • Toplam Belge: {}",
        sections.len()
    );
    b.ensure_space(16.0);
    b.draw_text_line(
        FontRole::Regular,
        9.0,
        MARGIN_X,
        b.y - 9.0,
        (0.392, 0.455, 0.545),
        &meta,
    );
    b.y -= 18.0;

    // Compact Table of Contents box
    b.ensure_space(40.0);
    b.draw_text_line(
        FontRole::Bold,
        10.5,
        MARGIN_X + 6.0,
        b.y - 12.0,
        (0.059, 0.090, 0.165),
        "İçindekiler",
    );
    b.y -= 18.0;
    for s in sections {
        let toc_line = format!("{}. {}", s.idx, s.name);
        let wrapped = wrap_single_line(&b.fonts.regular, &toc_line, 9.2, CONTENT_W - 18.0);
        for wl in wrapped {
            b.ensure_space(13.5);
            b.draw_rect(
                MARGIN_X,
                b.y - 13.5,
                CONTENT_W,
                13.5,
                Some((0.961, 0.969, 0.984)),
                None,
                0.0,
            );
            b.draw_text_line(
                FontRole::Regular,
                9.2,
                MARGIN_X + 10.0,
                b.y - 10.2,
                (0.118, 0.161, 0.231),
                &wl,
            );
            b.y -= 13.5;
        }
    }
    b.y -= 14.0;

    // Sections (smart orphan/widow header protection, zero forced blank pages)
    for (idx_pos, s) in sections.iter().enumerate() {
        let heading_str = format!("{}. {}", s.idx, s.name);
        let heading_lines = wrap_single_line(&b.fonts.bold, &heading_str, 12.0, CONTENT_W);
        let meta_str = format!("{} • {} bayt • {}", s.path, s.size, s.encoding);
        let meta_lines = wrap_single_line(&b.fonts.regular, &meta_str, 8.3, CONTENT_W);

        let body_font = if s.is_code {
            FontRole::Mono
        } else {
            FontRole::Regular
        };
        let body_size = if s.is_code { 8.5 } else { 10.0 };
        let body_line_h = if s.is_code { 12.2 } else { 14.5 };
        let body_max_w = if s.is_code {
            CONTENT_W - 14.0
        } else {
            CONTENT_W
        };
        let body_lines =
            wrap_paragraph_lines(b.fonts.get(body_font), s.text, body_size, body_max_w);

        let header_h =
            (heading_lines.len() as f32) * 16.0 + (meta_lines.len() as f32) * 11.5 + 12.0;
        let preview_body_lines = body_lines.len().min(3) as f32;
        let min_needed = header_h + preview_body_lines * body_line_h + 6.0;

        if idx_pos > 0 {
            if b.y - min_needed - 14.0 < BOTTOM_Y {
                b.finish_page();
            } else {
                b.y -= 8.0;
                b.draw_hline(
                    MARGIN_X,
                    MARGIN_X + CONTENT_W,
                    b.y,
                    (0.820, 0.855, 0.902),
                    0.75,
                );
                b.y -= 12.0;
            }
        } else {
            b.ensure_space(min_needed);
        }

        // Section Header
        for hl in &heading_lines {
            b.ensure_space(16.0);
            b.draw_text_line(
                FontRole::Bold,
                12.0,
                MARGIN_X,
                b.y - 11.5,
                (0.059, 0.090, 0.165),
                hl,
            );
            b.y -= 16.0;
        }
        for ml in &meta_lines {
            b.ensure_space(11.5);
            b.draw_text_line(
                FontRole::Regular,
                8.3,
                MARGIN_X,
                b.y - 8.5,
                (0.392, 0.455, 0.545),
                ml,
            );
            b.y -= 11.5;
        }
        b.y -= 2.0;
        b.draw_hline(
            MARGIN_X,
            MARGIN_X + CONTENT_W,
            b.y,
            (0.145, 0.388, 0.922),
            1.25,
        );
        b.y -= 8.0;

        // Section Body: Spreadsheet / CSV styled table OR code/prose
        if is_spreadsheet_ext(s.ext) {
            b.render_table_blocks(s.text, s.ext);
        } else {
            for line in &body_lines {
                if line.is_empty() {
                    let blank_h = if s.is_code { body_line_h } else { 7.0 };
                    if b.y - blank_h >= BOTTOM_Y {
                        if s.is_code {
                            b.draw_rect(
                                MARGIN_X,
                                b.y - blank_h,
                                CONTENT_W,
                                blank_h,
                                Some((0.973, 0.980, 0.988)),
                                None,
                                0.0,
                            );
                        }
                        b.y -= blank_h;
                    }
                    continue;
                }

                b.ensure_space(body_line_h);
                if s.is_code {
                    b.draw_rect(
                        MARGIN_X,
                        b.y - body_line_h,
                        CONTENT_W,
                        body_line_h,
                        Some((0.973, 0.980, 0.988)),
                        None,
                        0.0,
                    );
                    b.draw_text_line(
                        FontRole::Mono,
                        body_size,
                        MARGIN_X + 7.0,
                        b.y - body_size - 1.2,
                        (0.118, 0.161, 0.231),
                        line,
                    );
                } else {
                    b.draw_text_line(
                        FontRole::Regular,
                        body_size,
                        MARGIN_X,
                        b.y - body_size - 1.5,
                        (0.067, 0.094, 0.153),
                        line,
                    );
                }
                b.y -= body_line_h;
            }
        }
        b.y -= 8.0;
    }

    b.finish_page();

    // Add page footers to every page cleanly
    let total_pages = b.pages.len().max(1);
    for idx in 0..total_pages {
        let footer = format!("Sayfa {} / {}  •  MimoScan", idx + 1, total_pages);
        let fw = b.fonts.regular.text_width_pt(&footer, 8.2);
        let fx = (PAGE_W - fw) * 0.5;
        let hex = b.fonts.regular.encode_hex(&footer);
        let line_ops = format!(
            "q\n0.855 0.882 0.922 RG\n0.50 w\n{MARGIN_X:.2} 34.00 m {:.2} 34.00 l S\nQ\n\
             BT\n/F1 8.2 Tf\n0.450 0.500 0.580 rg\n1 0 0 1 {fx:.2} 22.00 Tm\n{hex} Tj\nET\n",
            PAGE_W - MARGIN_X
        );
        b.pages[idx].push_str(&line_ops);
    }

    assemble_pdf_document(b.fonts, b.pages)
}

fn embed_ttf_font(doc: &mut Document, role: FontRole, ttf: &ParsedTtf) -> Result<ObjectId, String> {
    let mut font_stream = Stream::new(
        dictionary! { "Length1" => ttf.bytes.len() as i64 },
        ttf.bytes.clone(),
    );
    let _ = font_stream.compress();
    let font_file_id = doc.add_object(font_stream);

    let bbox = vec![
        Object::Integer(ttf.scale_1000(ttf.bbox[0] as i32)),
        Object::Integer(ttf.scale_1000(ttf.bbox[1] as i32)),
        Object::Integer(ttf.scale_1000(ttf.bbox[2] as i32)),
        Object::Integer(ttf.scale_1000(ttf.bbox[3] as i32)),
    ];
    let asc = ttf.scale_1000(ttf.ascent as i32);
    let desc = ttf.scale_1000(ttf.descent as i32);

    let desc_id = doc.add_object(dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => role.postscript_name(),
        "Flags" => 32,
        "FontBBox" => bbox,
        "ItalicAngle" => 0,
        "Ascent" => asc,
        "Descent" => desc,
        "CapHeight" => asc,
        "StemV" => 80,
        "FontFile2" => font_file_id,
    });

    let widths = ttf.widths_array();
    let cid_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "CIDFontType2",
        "BaseFont" => role.postscript_name(),
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"),
            "Ordering" => Object::string_literal("UCS"),
            "Supplement" => 0,
        },
        "FontDescriptor" => desc_id,
        "DW" => 600,
        "W" => widths,
        "CIDToGIDMap" => "Identity",
    });

    let mut tounicode_stream = Stream::new(dictionary! {}, ttf.to_unicode_cmap());
    let _ = tounicode_stream.compress();
    let tounicode_id = doc.add_object(tounicode_stream);

    let type0_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => role.postscript_name(),
        "Encoding" => "Identity-H",
        "DescendantFonts" => vec![Object::Reference(cid_id)],
        "ToUnicode" => tounicode_id,
    });

    Ok(type0_id)
}

fn assemble_pdf_document(fonts: FontBank, page_streams: Vec<String>) -> Result<Vec<u8>, String> {
    let mut doc = Document::with_version("1.4");
    let pages_id = doc.new_object_id();

    let f1_id = embed_ttf_font(&mut doc, FontRole::Regular, &fonts.regular)?;
    let f2_id = embed_ttf_font(&mut doc, FontRole::Bold, &fonts.bold)?;
    let f3_id = embed_ttf_font(&mut doc, FontRole::Mono, &fonts.mono)?;

    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! {
            "F1" => f1_id,
            "F2" => f2_id,
            "F3" => f3_id,
        },
    });

    let mut kids = Vec::with_capacity(page_streams.len());
    for ops_str in page_streams {
        let content_bytes = match Content::decode(ops_str.as_bytes()) {
            Ok(c) => c.encode().unwrap_or_else(|_| ops_str.into_bytes()),
            Err(_) => ops_str.into_bytes(),
        };
        let mut content_stream = Stream::new(dictionary! {}, content_bytes);
        let _ = content_stream.compress();
        let content_id = doc.add_object(content_stream);

        let page_id = doc.add_object(dictionary! {
            "Type" => "Page",
            "Parent" => pages_id,
            "MediaBox" => vec![0.into(), 0.into(), PAGE_W.into(), PAGE_H.into()],
            "Resources" => resources_id,
            "Contents" => content_id,
        });
        kids.push(Object::Reference(page_id));
    }

    let pages_dict = dictionary! {
        "Type" => "Pages",
        "Kids" => kids.clone(),
        "Count" => kids.len() as i64,
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages_dict));

    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.compress();

    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| format!("PDF serileştirilemedi: {e}"))?;
    Ok(out)
}

pub enum MergePdfEntry<'a> {
    Generated(PdfSection<'a>),
    OriginalPdf {
        idx: usize,
        name: &'a str,
        bytes: Vec<u8>,
    },
}

fn flatten_inherited_page_attrs(doc: &mut Document) {
    let page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
    for page_id in page_ids {
        let mut inherited_res: Option<Object> = None;
        let mut inherited_media: Option<Object> = None;
        let mut inherited_crop: Option<Object> = None;
        let mut inherited_rot: Option<Object> = None;

        if let Ok(page_dict) = doc.get_dictionary(page_id) {
            if page_dict.has(b"Resources") {
                inherited_res = page_dict.get(b"Resources").ok().cloned();
            }
            if page_dict.has(b"MediaBox") {
                inherited_media = page_dict.get(b"MediaBox").ok().cloned();
            }
            if page_dict.has(b"CropBox") {
                inherited_crop = page_dict.get(b"CropBox").ok().cloned();
            }
            if page_dict.has(b"Rotate") {
                inherited_rot = page_dict.get(b"Rotate").ok().cloned();
            }
        }

        let mut cur_parent = doc
            .get_dictionary(page_id)
            .ok()
            .and_then(|d| d.get(b"Parent").ok())
            .and_then(|o| o.as_reference().ok());

        let mut hops = 0usize;
        while let Some(pid) = cur_parent {
            hops += 1;
            if hops > 32 {
                break;
            }
            let Ok(pdict) = doc.get_dictionary(pid) else {
                break;
            };
            if inherited_res.is_none() {
                inherited_res = pdict.get(b"Resources").ok().cloned();
            }
            if inherited_media.is_none() {
                inherited_media = pdict.get(b"MediaBox").ok().cloned();
            }
            if inherited_crop.is_none() {
                inherited_crop = pdict.get(b"CropBox").ok().cloned();
            }
            if inherited_rot.is_none() {
                inherited_rot = pdict.get(b"Rotate").ok().cloned();
            }
            cur_parent = pdict
                .get(b"Parent")
                .ok()
                .and_then(|o| o.as_reference().ok());
        }

        if let Ok(page_dict) = doc.get_dictionary_mut(page_id) {
            if !page_dict.has(b"Resources") {
                if let Some(v) = inherited_res {
                    page_dict.set("Resources", v);
                }
            }
            if !page_dict.has(b"MediaBox") {
                if let Some(v) = inherited_media {
                    page_dict.set("MediaBox", v);
                }
            }
            if !page_dict.has(b"CropBox") {
                if let Some(v) = inherited_crop {
                    page_dict.set("CropBox", v);
                }
            }
            if !page_dict.has(b"Rotate") {
                if let Some(v) = inherited_rot {
                    page_dict.set("Rotate", v);
                }
            }
        }
    }
}

pub fn merge_lopdf_documents(docs: Vec<Document>) -> Result<Vec<u8>, String> {
    let mut merged = Document::with_version("1.5");
    let pages_id = merged.new_object_id();
    let mut next_id = 2u32;
    let mut page_kids: Vec<Object> = Vec::new();

    for mut doc in docs {
        if doc.is_encrypted() {
            return Err("Şifreli PDF doğrudan birleştirilemedi.".to_string());
        }
        flatten_inherited_page_attrs(&mut doc);
        doc.renumber_objects_with(next_id);
        next_id = doc.max_id + 1;

        let doc_page_ids: Vec<ObjectId> = doc.get_pages().into_values().collect();
        for pid in &doc_page_ids {
            if let Ok(page_dict) = doc.get_dictionary_mut(*pid) {
                page_dict.set("Parent", Object::Reference(pages_id));
            }
            page_kids.push(Object::Reference(*pid));
        }

        let skip_ids: std::collections::HashSet<ObjectId> = doc
            .objects
            .iter()
            .filter_map(|(&id, obj)| {
                if let Ok(d) = obj.as_dict() {
                    let is_cat_or_pages = matches!(
                        d.get(b"Type").ok().and_then(|t| t.as_name().ok()),
                        Some(b"Catalog") | Some(b"Pages")
                    );
                    if is_cat_or_pages {
                        return Some(id);
                    }
                }
                None
            })
            .collect();

        for (id, obj) in doc.objects {
            if !skip_ids.contains(&id) {
                merged.objects.insert(id, obj);
            }
        }
    }

    if page_kids.is_empty() {
        return Err("Birleştirilecek geçerli PDF sayfası bulunamadı.".to_string());
    }

    merged.max_id = next_id;
    let pages_dict = dictionary! {
        "Type" => "Pages",
        "Kids" => page_kids.clone(),
        "Count" => page_kids.len() as i64,
    };
    merged
        .objects
        .insert(pages_id, Object::Dictionary(pages_dict));
    let catalog_id = merged.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    merged.trailer.set("Root", catalog_id);
    merged.compress();

    let mut out = Vec::new();
    merged
        .save_to(&mut out)
        .map_err(|e| format!("Birleşik PDF yazılamadı: {e}"))?;
    Ok(out)
}

fn generate_toc_cover_pdf(
    title: &str,
    created_at: &str,
    toc_labels: &[(usize, &str, bool)],
) -> Result<Vec<u8>, String> {
    let (regular, bold, mono) = load_font_pair()?;
    let mut b = PdfBuilder::new(FontBank {
        regular,
        bold,
        mono,
    });

    let title_lines = wrap_single_line(&b.fonts.bold, title, 16.0, CONTENT_W);
    for line in &title_lines {
        b.ensure_space(21.0);
        b.draw_text_line(
            FontRole::Bold,
            16.0,
            MARGIN_X,
            b.y - 14.0,
            (0.114, 0.306, 0.847),
            line,
        );
        b.y -= 21.0;
    }
    let meta = format!(
        "Oluşturulma: {created_at} • Toplam Belge: {}",
        toc_labels.len()
    );
    b.ensure_space(16.0);
    b.draw_text_line(
        FontRole::Regular,
        9.0,
        MARGIN_X,
        b.y - 9.0,
        (0.392, 0.455, 0.545),
        &meta,
    );
    b.y -= 18.0;

    b.ensure_space(36.0);
    b.draw_text_line(
        FontRole::Bold,
        10.5,
        MARGIN_X + 6.0,
        b.y - 12.0,
        (0.059, 0.090, 0.165),
        "İçindekiler",
    );
    b.y -= 18.0;

    for &(idx, name, is_orig_pdf) in toc_labels {
        let label = if is_orig_pdf {
            format!("{idx}. {name}  (Orijinal PDF)")
        } else {
            format!("{idx}. {name}")
        };
        let wrapped = wrap_single_line(&b.fonts.regular, &label, 9.2, CONTENT_W - 18.0);
        for wl in wrapped {
            b.ensure_space(13.5);
            b.draw_rect(
                MARGIN_X,
                b.y - 13.5,
                CONTENT_W,
                13.5,
                Some((0.961, 0.969, 0.984)),
                None,
                0.0,
            );
            b.draw_text_line(
                FontRole::Regular,
                9.2,
                MARGIN_X + 10.0,
                b.y - 10.2,
                (0.118, 0.161, 0.231),
                &wl,
            );
            b.y -= 13.5;
        }
    }

    b.finish_page();
    assemble_pdf_document(b.fonts, b.pages)
}

fn generate_sections_chunk_pdf(sections: &[PdfSection<'_>]) -> Result<Vec<u8>, String> {
    let (regular, bold, mono) = load_font_pair()?;
    let mut b = PdfBuilder::new(FontBank {
        regular,
        bold,
        mono,
    });
    render_sections_into_builder(&mut b, sections);
    b.finish_page();
    assemble_pdf_document(b.fonts, b.pages)
}

fn render_sections_into_builder(b: &mut PdfBuilder, sections: &[PdfSection<'_>]) {
    for (idx_pos, s) in sections.iter().enumerate() {
        let heading_str = format!("{}. {}", s.idx, s.name);
        let heading_lines = wrap_single_line(&b.fonts.bold, &heading_str, 12.0, CONTENT_W);
        let meta_str = format!("{} • {} bayt • {}", s.path, s.size, s.encoding);
        let meta_lines = wrap_single_line(&b.fonts.regular, &meta_str, 8.3, CONTENT_W);

        let body_font = if s.is_code {
            FontRole::Mono
        } else {
            FontRole::Regular
        };
        let body_size = if s.is_code { 8.5 } else { 10.0 };
        let body_line_h = if s.is_code { 12.2 } else { 14.5 };
        let body_max_w = if s.is_code {
            CONTENT_W - 14.0
        } else {
            CONTENT_W
        };
        let body_lines =
            wrap_paragraph_lines(b.fonts.get(body_font), s.text, body_size, body_max_w);

        let header_h =
            (heading_lines.len() as f32) * 16.0 + (meta_lines.len() as f32) * 11.5 + 12.0;
        let preview_body_lines = if is_spreadsheet_ext(s.ext) {
            2.5
        } else {
            body_lines.len().min(3) as f32
        };
        let min_needed = header_h + preview_body_lines * body_line_h + 6.0;

        if idx_pos > 0 {
            if b.y - min_needed - 14.0 < BOTTOM_Y {
                b.finish_page();
            } else {
                b.y -= 8.0;
                b.draw_hline(
                    MARGIN_X,
                    MARGIN_X + CONTENT_W,
                    b.y,
                    (0.820, 0.855, 0.902),
                    0.75,
                );
                b.y -= 12.0;
            }
        } else {
            b.ensure_space(min_needed);
        }

        for hl in &heading_lines {
            b.ensure_space(16.0);
            b.draw_text_line(
                FontRole::Bold,
                12.0,
                MARGIN_X,
                b.y - 11.5,
                (0.059, 0.090, 0.165),
                hl,
            );
            b.y -= 16.0;
        }
        for ml in &meta_lines {
            b.ensure_space(11.5);
            b.draw_text_line(
                FontRole::Regular,
                8.3,
                MARGIN_X,
                b.y - 8.5,
                (0.392, 0.455, 0.545),
                ml,
            );
            b.y -= 11.5;
        }
        b.y -= 2.0;
        b.draw_hline(
            MARGIN_X,
            MARGIN_X + CONTENT_W,
            b.y,
            (0.145, 0.388, 0.922),
            1.25,
        );
        b.y -= 8.0;

        if is_spreadsheet_ext(s.ext) {
            b.render_table_blocks(s.text, s.ext);
        } else {
            for line in &body_lines {
                if line.is_empty() {
                    let blank_h = if s.is_code { body_line_h } else { 7.0 };
                    if b.y - blank_h >= BOTTOM_Y {
                        if s.is_code {
                            b.draw_rect(
                                MARGIN_X,
                                b.y - blank_h,
                                CONTENT_W,
                                blank_h,
                                Some((0.973, 0.980, 0.988)),
                                None,
                                0.0,
                            );
                        }
                        b.y -= blank_h;
                    }
                    continue;
                }

                b.ensure_space(body_line_h);
                if s.is_code {
                    b.draw_rect(
                        MARGIN_X,
                        b.y - body_line_h,
                        CONTENT_W,
                        body_line_h,
                        Some((0.973, 0.980, 0.988)),
                        None,
                        0.0,
                    );
                    b.draw_text_line(
                        FontRole::Mono,
                        body_size,
                        MARGIN_X + 7.0,
                        b.y - body_size - 1.2,
                        (0.118, 0.161, 0.231),
                        line,
                    );
                } else {
                    b.draw_text_line(
                        FontRole::Regular,
                        body_size,
                        MARGIN_X,
                        b.y - body_size - 1.5,
                        (0.067, 0.094, 0.153),
                        line,
                    );
                }
                b.y -= body_line_h;
            }
        }
        b.y -= 8.0;
    }
}

pub fn merge_pdf_entries(
    title: &str,
    created_at: &str,
    entries: &[MergePdfEntry<'_>],
) -> Result<Vec<u8>, String> {
    let has_original_pdf = entries
        .iter()
        .any(|e| matches!(e, MergePdfEntry::OriginalPdf { .. }));

    if !has_original_pdf {
        let mut secs = Vec::with_capacity(entries.len());
        for e in entries {
            if let MergePdfEntry::Generated(s) = e {
                secs.push(PdfSection {
                    idx: s.idx,
                    name: s.name,
                    path: s.path,
                    ext: s.ext,
                    size: s.size,
                    encoding: s.encoding,
                    is_code: s.is_code,
                    text: s.text,
                });
            }
        }
        return generate_merged_pdf(title, created_at, &secs);
    }

    let toc_labels: Vec<(usize, &str, bool)> = entries
        .iter()
        .map(|e| match e {
            MergePdfEntry::Generated(s) => (s.idx, s.name, false),
            MergePdfEntry::OriginalPdf { idx, name, .. } => (*idx, *name, true),
        })
        .collect();

    let mut docs: Vec<Document> = Vec::new();
    let cover_bytes = generate_toc_cover_pdf(title, created_at, &toc_labels)?;
    docs.push(Document::load_mem(&cover_bytes).map_err(|e| format!("Kapak PDF hatası: {e}"))?);

    let mut pending_gen: Vec<PdfSection<'_>> = Vec::new();
    let flush_gen =
        |gen_buf: &mut Vec<PdfSection<'_>>, docs: &mut Vec<Document>| -> Result<(), String> {
            if gen_buf.is_empty() {
                return Ok(());
            }
            let chunk_bytes = generate_sections_chunk_pdf(gen_buf)?;
            let chunk_doc =
                Document::load_mem(&chunk_bytes).map_err(|e| format!("Bölüm PDF hatası: {e}"))?;
            docs.push(chunk_doc);
            gen_buf.clear();
            Ok(())
        };

    for e in entries {
        match e {
            MergePdfEntry::Generated(s) => {
                pending_gen.push(PdfSection {
                    idx: s.idx,
                    name: s.name,
                    path: s.path,
                    ext: s.ext,
                    size: s.size,
                    encoding: s.encoding,
                    is_code: s.is_code,
                    text: s.text,
                });
            }
            MergePdfEntry::OriginalPdf { name, bytes, .. } => {
                flush_gen(&mut pending_gen, &mut docs)?;
                let orig_doc = Document::load_mem(bytes)
                    .map_err(|err| format!("Orijinal PDF yüklenemedi ({name}): {err}"))?;
                docs.push(orig_doc);
            }
        }
    }
    flush_gen(&mut pending_gen, &mut docs)?;

    merge_lopdf_documents(docs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generates_valid_multipage_turkish_pdf_natively() {
        let long_para =
            "Kamuran Hanım belge arşivi için Türkçe karakter testi: ğĞşŞıİçÇöÖüÜ. ".repeat(45);
        let mut xlsx_rows = String::from("[Sayfa 1]\nSıra\tAd Soyad\tŞehir\tAçıklama\n");
        for i in 1..=35 {
            xlsx_rows.push_str(&format!(
                "{i}\tMesut Demirci\tİstanbul\tÖrnek satır açıklaması #{i}\n"
            ));
        }
        let sections = vec![
            PdfSection {
                idx: 1,
                name: "Örnek Türkçe Belge.txt",
                path: r"C:\Belgeler\Örnek Türkçe Belge.txt",
                ext: "txt",
                size: 2048,
                encoding: "UTF-8",
                is_code: false,
                text: &long_para,
            },
            PdfSection {
                idx: 2,
                name: "tablo.csv",
                path: r"C:\Belgeler\tablo.csv",
                ext: "csv",
                size: 512,
                encoding: "UTF-8",
                is_code: true,
                text: "Ad;Soyad;Açıklama\nMesut;Demirci;\"Şanlıurfa, Türkiye\"\nKamuran;Hanım;Öğretmen",
            },
            PdfSection {
                idx: 3,
                name: "REHBER.xlsx",
                path: r"C:\Belgeler\REHBER.xlsx",
                ext: "xlsx",
                size: 4096,
                encoding: "UTF-8",
                is_code: false,
                text: &xlsx_rows,
            },
        ];

        let pdf_bytes = generate_merged_pdf("Birleşik Test Belgesi", "2026-11-29 10:00", &sections)
            .expect("native PDF generation should succeed");
        assert!(pdf_bytes.starts_with(b"%PDF-"));
        let loaded = Document::load_mem(&pdf_bytes).expect("lopdf should reload generated PDF");
        assert!(loaded.get_pages().len() >= 2);

        let extracted =
            pdf_extract::extract_text_from_mem(&pdf_bytes).expect("pdf-extract should parse text");
        assert!(
            extracted.contains("Kamuran"),
            "missing Kamuran: {extracted}"
        );
        assert!(extracted.contains("Mesut"), "missing Mesut: {extracted}");
        assert!(
            extracted.contains("Sayfa 1"),
            "missing sheet header: {extracted}"
        );

        // Verify original PDF preservation merge
        let orig_pdf = generate_merged_pdf(
            "Orijinal PDF İçeriği",
            "2026-11-29 10:00",
            &[PdfSection {
                idx: 1,
                name: "orijinal.txt",
                path: r"C:\orijinal.txt",
                ext: "txt",
                size: 100,
                encoding: "UTF-8",
                is_code: false,
                text: "Bu sayfa orijinal PDF olarak korunmalıdır.",
            }],
        )
        .unwrap();

        let mixed = merge_pdf_entries(
            "Karma Birleştirme",
            "2026-11-29 10:05",
            &[
                MergePdfEntry::Generated(PdfSection {
                    idx: 1,
                    name: "not.txt",
                    path: r"C:\not.txt",
                    ext: "txt",
                    size: 50,
                    encoding: "UTF-8",
                    is_code: false,
                    text: "İlk metin belgesi.",
                }),
                MergePdfEntry::OriginalPdf {
                    idx: 2,
                    name: "mevcut.pdf",
                    bytes: orig_pdf,
                },
            ],
        )
        .expect("mixed merge with original PDF should succeed");

        let mixed_doc = Document::load_mem(&mixed).unwrap();
        assert!(mixed_doc.get_pages().len() >= 3);
        let mixed_txt = pdf_extract::extract_text_from_mem(&mixed).unwrap();
        assert!(mixed_txt.contains("korunmalıdır") || mixed_txt.contains("orijinal"));
        assert!(mixed_txt.contains("İlk metin"));
    }
}
