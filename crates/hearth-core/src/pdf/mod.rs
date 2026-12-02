//! A small PDF writer for Hearth's documents (ADR-026): US Letter pages, the standard Helvetica
//! fonts (no font files to embed), wrapped text, simple tables, and JPEG/PNG images scaled to fit.

use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};

use crate::{CoreError, CoreResult};

pub const PAGE_W: f32 = 612.0;
pub const PAGE_H: f32 = 792.0;
pub const MARGIN: f32 = 54.0;

const REGULAR: Name<'static> = Name(b"F1");
const BOLD: Name<'static> = Name(b"F2");
const SERIF: Name<'static> = Name(b"F3");

#[derive(Clone, Copy, PartialEq)]
pub enum Font {
    Regular,
    Bold,
    Serif,
}

impl Font {
    fn name(self) -> Name<'static> {
        match self {
            Font::Regular => REGULAR,
            Font::Bold => BOLD,
            Font::Serif => SERIF,
        }
    }
}

/// Helvetica advance widths (1/1000 em) for ASCII 32..=126, from the standard AFM metrics.
const HELVETICA: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, 556, 556, 556, 556, 556, 556, 556,
    556, 556, 556, 278, 278, 584, 584, 584, 556, 1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833,
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556, 333, 556, 556, 500, 556,
    556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334,
    260, 334, 584,
];

/// WinAnsi byte for `c`, or `?` when the standard fonts cannot show it.
fn win_ansi(c: char) -> u8 {
    match c {
        ' '..='~' => c as u8,
        '\u{a0}'..='\u{ff}' => c as u32 as u8,
        '–' => 0x96,
        '—' => 0x97,
        '‘' => 0x91,
        '’' => 0x92,
        '“' => 0x93,
        '”' => 0x94,
        '•' => 0x95,
        '…' => 0x85,
        '€' => 0x80,
        _ => b'?',
    }
}

/// The characters of `s` the standard fonts can't show (each printed as `?`), each once, in order.
/// Whitespace is laid out, never printed, so it is never in the list.
pub fn unprintable(s: &str) -> Vec<char> {
    let mut out: Vec<char> = vec![];
    for c in s.chars() {
        if c != '?' && !c.is_whitespace() && win_ansi(c) == b'?' && !out.contains(&c) {
            out.push(c);
        }
    }
    out
}

fn encode(s: &str) -> Vec<u8> {
    s.chars().map(win_ansi).collect()
}

/// Text width in points (bold is a little wider; Times is a little narrower).
pub fn text_width(s: &str, size: f32, font: Font) -> f32 {
    let em: f32 = s
        .chars()
        .map(|c| match c {
            ' '..='~' => HELVETICA[(c as usize) - 32] as f32,
            _ => 556.0,
        })
        .sum();
    let k = match font {
        Font::Regular => 1.0,
        Font::Bold => 1.06,
        Font::Serif => 0.92,
    };
    em * k * size / 1000.0
}

/// Break `text` into lines no wider than `width`.
pub fn wrap(text: &str, size: f32, font: Font, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if text_width(&candidate, size, font) <= width || line.is_empty() {
                line = candidate;
            } else {
                lines.push(std::mem::take(&mut line));
                line = word.to_string();
            }
        }
        lines.push(line);
    }
    lines
}

/// `text` cut short with an ellipsis until it is no wider than `width`.
fn clip(text: &str, size: f32, font: Font, width: f32) -> String {
    let mut t = text.to_string();
    while text_width(&t, size, font) > width && t.chars().count() > 1 {
        t.pop();
        t = format!("{}…", t.trim_end_matches('…'));
    }
    t
}

/// A decoded image ready to place: raw samples or a JPEG passed through.
struct Image {
    data: Vec<u8>,
    width: u32,
    height: u32,
    gray: bool,
    jpeg: bool,
}

fn jpeg_info(bytes: &[u8]) -> Option<(u32, u32, u8)> {
    if !bytes.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    while i + 9 < bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        let marker = bytes[i + 1];
        let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
        // SOF0..SOF15 except DHT (C4), JPG (C8) and DAC (CC).
        if (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker) {
            let h = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u32;
            let w = u16::from_be_bytes([bytes[i + 7], bytes[i + 8]]) as u32;
            return Some((w, h, bytes[i + 9]));
        }
        i += 2 + len;
    }
    None
}

fn decode_image(bytes: &[u8]) -> CoreResult<Image> {
    if let Some((width, height, comps)) = jpeg_info(bytes) {
        if comps != 1 && comps != 3 {
            return Err(CoreError::invalid("image", "CMYK JPEGs are not supported"));
        }
        return Ok(Image { data: bytes.to_vec(), width, height, gray: comps == 1, jpeg: true });
    }
    let mut dec = png::Decoder::new(std::io::Cursor::new(bytes));
    dec.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = dec.read_info().map_err(|e| CoreError::invalid("image", format!("Not a JPEG or PNG: {e}")))?;
    let mut buf = vec![0; reader.output_buffer_size().ok_or_else(|| CoreError::invalid("image", "Image too large"))?];
    let info = reader.next_frame(&mut buf).map_err(|e| CoreError::invalid("image", e.to_string()))?;
    buf.truncate(info.buffer_size());
    // Flatten alpha onto white; PDF images here are opaque.
    let over_white = |v: u8, a: u8| ((v as u32 * a as u32 + 255 * (255 - a as u32)) / 255) as u8;
    let (rgb, gray) = match info.color_type {
        png::ColorType::Rgb => (buf, false),
        png::ColorType::Rgba => {
            (buf.chunks(4).flat_map(|p| [0, 1, 2].map(|i| over_white(p[i], p[3]))).collect(), false)
        }
        png::ColorType::Grayscale => (buf, true),
        png::ColorType::GrayscaleAlpha => (buf.chunks(2).map(|p| over_white(p[0], p[1])).collect(), true),
        png::ColorType::Indexed => return Err(CoreError::invalid("image", "Unexpected palette image")),
    };
    Ok(Image {
        data: miniz_oxide::deflate::compress_to_vec_zlib(&rgb, 6),
        width: info.width,
        height: info.height,
        gray,
        jpeg: false,
    })
}

struct PageOut {
    content: Content,
    images: Vec<usize>,
}

/// A flowing document. Coordinates are PDF points from the bottom-left.
pub struct Doc {
    title: String,
    pages: Vec<PageOut>,
    images: Vec<Image>,
    y: f32,
}

impl Doc {
    pub fn new(title: &str) -> Self {
        let mut d = Self { title: title.to_string(), pages: vec![], images: vec![], y: 0.0 };
        d.new_page();
        d
    }

    fn page(&mut self) -> &mut PageOut {
        self.pages.last_mut().expect("a page")
    }

    pub fn new_page(&mut self) {
        self.pages.push(PageOut { content: Content::new(), images: vec![] });
        self.y = PAGE_H - MARGIN;
    }

    /// Start a new page if fewer than `h` points remain.
    pub fn ensure(&mut self, h: f32) {
        if self.y - h < MARGIN {
            self.new_page();
        }
    }

    pub fn space(&mut self, h: f32) {
        self.y -= h;
    }

    pub fn page_count(&self) -> usize {
        self.pages.len()
    }

    fn line_at(&mut self, x: f32, text: &str, size: f32, font: Font, gray: f32) {
        let y = self.y - size;
        let c = &mut self.page().content;
        c.set_fill_rgb(gray, gray, gray);
        c.begin_text().set_font(font.name(), size).next_line(x, y).show(Str(&encode(text))).end_text();
        c.set_fill_rgb(0.0, 0.0, 0.0);
    }

    /// Wrapped text across the content width.
    pub fn text(&mut self, text: &str, size: f32, font: Font) {
        self.text_at(MARGIN, PAGE_W - 2.0 * MARGIN, text, size, font, 0.0);
    }

    pub fn muted(&mut self, text: &str, size: f32) {
        self.text_at(MARGIN, PAGE_W - 2.0 * MARGIN, text, size, Font::Regular, 0.35);
    }

    pub fn text_at(&mut self, x: f32, width: f32, text: &str, size: f32, font: Font, gray: f32) {
        let leading = size * 1.35;
        for line in wrap(text, size, font, width) {
            self.ensure(leading);
            self.line_at(x, &line, size, font, gray);
            self.y -= leading;
        }
    }

    pub fn heading(&mut self, text: &str, size: f32) {
        self.ensure(size * 2.5);
        self.space(size * 0.4);
        self.text(text, size, Font::Bold);
        self.space(size * 0.2);
    }

    /// A small bar chart: one bar per value (gray), the value above it and the label under it. The
    /// numbers always follow in a table, so the bars are only a picture of them.
    pub fn bars(&mut self, labels: &[String], values: &[f64], height: f32) {
        if values.is_empty() {
            return;
        }
        let label_h = 14.0;
        self.ensure(height + label_h + 16.0);
        let max = values.iter().cloned().fold(0.0_f64, f64::max).max(1.0);
        let width = PAGE_W - 2.0 * MARGIN;
        let slot = width / values.len() as f32;
        let bar_w = (slot * 0.6).min(40.0);
        let base = self.y - height;
        let show_labels = values.len() <= 16;
        for (i, v) in values.iter().enumerate() {
            let h = (*v / max) as f32 * (height - 12.0);
            let x = MARGIN + slot * i as f32 + (slot - bar_w) / 2.0;
            {
                let c = &mut self.page().content;
                c.set_fill_rgb(0.45, 0.5, 0.6).rect(x, base, bar_w, h.max(0.5)).fill_nonzero();
                c.set_fill_rgb(0.0, 0.0, 0.0);
            }
            let value = if v.fract() == 0.0 { format!("{v}") } else { format!("{v:.1}") };
            self.line_at_y(x, base + h + 2.0, &value, 7.5);
            if show_labels {
                let mut l = labels.get(i).cloned().unwrap_or_default();
                while text_width(&l, 7.0, Font::Regular) > slot - 2.0 && l.chars().count() > 1 {
                    l.pop();
                }
                self.line_at_y(MARGIN + slot * i as f32 + 1.0, base - 10.0, &l, 7.0);
            }
        }
        {
            let c = &mut self.page().content;
            c.set_stroke_rgb(0.7, 0.7, 0.7)
                .set_line_width(0.5)
                .move_to(MARGIN, base)
                .line_to(PAGE_W - MARGIN, base)
                .stroke();
        }
        self.y = base - label_h - 6.0;
    }

    fn line_at_y(&mut self, x: f32, y: f32, text: &str, size: f32) {
        let saved = self.y;
        self.y = y + size;
        self.line_at(x, text, size, Font::Regular, 0.2);
        self.y = saved;
    }

    /// A horizontal rule.
    pub fn rule(&mut self) {
        let y = self.y - 4.0;
        let c = &mut self.page().content;
        c.set_stroke_rgb(0.8, 0.8, 0.8).set_line_width(0.5).move_to(MARGIN, y).line_to(PAGE_W - MARGIN, y).stroke();
        self.y -= 10.0;
    }

    /// A table: bold header row, then rows. Cells are truncated to fit their column.
    pub fn table(&mut self, headers: &[&str], rows: &[Vec<String>], widths: &[f32]) {
        let size = 9.5;
        let row_h = 15.0;
        let draw_row = |doc: &mut Doc, cells: Vec<String>, font: Font| {
            doc.ensure(row_h);
            let mut x = MARGIN;
            for (cell, w) in cells.iter().zip(widths) {
                doc.line_at(x, &clip(cell, size, font, w - 6.0), size, font, 0.0);
                x += w;
            }
            doc.y -= row_h;
        };
        draw_row(self, headers.iter().map(|h| h.to_string()).collect(), Font::Bold);
        self.rule();
        self.y += 6.0;
        for r in rows {
            draw_row(self, r.clone(), Font::Regular);
        }
        self.space(6.0);
    }

    /// A table whose cells wrap onto more lines instead of being cut short (only a single word too
    /// long for its column is cut). Each row is as tall as its tallest cell and stays on one page.
    pub fn table_wrapped(&mut self, headers: &[&str], rows: &[Vec<String>], widths: &[f32]) {
        let size = 9.5;
        let row_h = 15.0;
        let leading = 12.0;
        let draw_row = |doc: &mut Doc, cells: &[String], font: Font| {
            let lines: Vec<Vec<String>> = cells
                .iter()
                .zip(widths)
                .map(|(cell, w)| wrap(cell, size, font, w - 6.0).iter().map(|l| clip(l, size, font, w - 6.0)).collect())
                .collect();
            let n = lines.iter().map(Vec::len).max().unwrap_or(1).max(1);
            let h = row_h + (n - 1) as f32 * leading;
            doc.ensure(h);
            let top = doc.y;
            let mut x = MARGIN;
            for (cell, w) in lines.iter().zip(widths) {
                for (i, l) in cell.iter().enumerate() {
                    doc.y = top - i as f32 * leading;
                    doc.line_at(x, l, size, font, 0.0);
                }
                x += w;
            }
            doc.y = top - h;
        };
        let head: Vec<String> = headers.iter().map(|h| h.to_string()).collect();
        draw_row(self, &head, Font::Bold);
        self.rule();
        self.y += 6.0;
        for r in rows {
            draw_row(self, r, Font::Regular);
        }
        self.space(6.0);
    }

    /// Place an image scaled to fit `max_w` × `max_h`, keeping its aspect ratio.
    pub fn image(&mut self, bytes: &[u8], max_w: f32, max_h: f32) -> CoreResult<()> {
        let img = decode_image(bytes)?;
        let k = (max_w / img.width as f32).min(max_h / img.height as f32).min(1.0);
        let (w, h) = (img.width as f32 * k, img.height as f32 * k);
        self.ensure(h + 4.0);
        let idx = self.images.len();
        self.images.push(img);
        let y = self.y - h;
        let name = format!("Im{idx}");
        let page = self.page();
        page.images.push(idx);
        page.content
            .save_state()
            .transform([w, 0.0, 0.0, h, MARGIN, y])
            .x_object(Name(name.as_bytes()))
            .restore_state();
        self.y -= h + 4.0;
        Ok(())
    }

    pub fn finish(self) -> Vec<u8> {
        let mut pdf = Pdf::new();
        let mut next = 1;
        let mut alloc = || {
            let r = Ref::new(next);
            next += 1;
            r
        };
        let (catalog, tree, info) = (alloc(), alloc(), alloc());
        let fonts = [(REGULAR, b"Helvetica".as_slice()), (BOLD, b"Helvetica-Bold"), (SERIF, b"Times-Roman")]
            .map(|(n, base)| (n, base, alloc()));
        let image_ids: Vec<Ref> = self.images.iter().map(|_| alloc()).collect();
        let page_ids: Vec<(Ref, Ref)> = self.pages.iter().map(|_| (alloc(), alloc())).collect();

        pdf.catalog(catalog).pages(tree);
        pdf.pages(tree).kids(page_ids.iter().map(|p| p.0)).count(page_ids.len() as i32);
        pdf.document_info(info).title(pdf_writer::TextStr(&self.title)).producer(pdf_writer::TextStr("Hearth"));
        for (_, base, id) in &fonts {
            pdf.type1_font(*id).base_font(Name(base)).encoding_predefined(Name(b"WinAnsiEncoding"));
        }
        for (img, id) in self.images.iter().zip(&image_ids) {
            let mut x = pdf.image_xobject(*id, &img.data);
            x.filter(if img.jpeg { Filter::DctDecode } else { Filter::FlateDecode });
            x.width(img.width as i32).height(img.height as i32).bits_per_component(8);
            if img.gray {
                x.color_space().device_gray();
            } else {
                x.color_space().device_rgb();
            }
            x.finish();
        }
        for (page, (pid, cid)) in self.pages.into_iter().zip(&page_ids) {
            let mut p = pdf.page(*pid);
            p.media_box(Rect::new(0.0, 0.0, PAGE_W, PAGE_H)).parent(tree).contents(*cid);
            let mut res = p.resources();
            let mut f = res.fonts();
            for (name, _, id) in &fonts {
                f.pair(*name, *id);
            }
            f.finish();
            if !page.images.is_empty() {
                let mut xo = res.x_objects();
                for i in &page.images {
                    xo.pair(Name(format!("Im{i}").as_bytes()), image_ids[*i]);
                }
                xo.finish();
            }
            res.finish();
            p.finish();
            pdf.stream(*cid, &page.content.finish());
        }
        pdf.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = include_bytes!("../../../../fixtures/uploads/tiny.png");

    #[test]
    fn one_page_test_document() {
        let mut d = Doc::new("Hearth test – one page");
        d.heading("Hearth", 20.0);
        d.text("A one-page test document with wrapped text, a table and an image. Curly quotes “like these” and an en dash – work.", 11.0, Font::Regular);
        d.table(&["Subject", "Days"], &[vec!["Mathematics".into(), "58".into()]], &[200.0, 80.0]);
        d.image(PNG, 120.0, 120.0).unwrap();
        assert_eq!(d.page_count(), 1);
        let bytes = d.finish();
        assert!(bytes.starts_with(b"%PDF"));
        assert!(bytes.len() > 500);
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Helvetica") && text.contains("/Im0") && text.trim_end().ends_with("%%EOF"));
    }

    #[test]
    fn long_text_flows_onto_new_pages_and_jpeg_dimensions_parse() {
        let mut d = Doc::new("Long");
        for _ in 0..120 {
            d.text("Line of text that keeps going.", 11.0, Font::Regular);
        }
        assert!(d.page_count() >= 2);
        // Minimal JPEG header: SOI, SOF0 (8-bit, 20×10, 3 components).
        let jpeg =
            [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x0A, 0x00, 0x14, 0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        assert_eq!(jpeg_info(&jpeg), Some((20, 10, 3)));
        assert!(wrap("aaa bbb ccc", 10.0, Font::Regular, 30.0).len() > 1);
        assert_eq!(encode("a–b’c✓"), b"a\x96b\x92c?");
        assert_eq!(unprintable("√2 is not ? — and π, √ again\n\t"), ['√', 'π']);
    }

    /// A wrapped table keeps every word of a long cell, on as many lines as it needs.
    #[test]
    fn wrapped_table_keeps_whole_cells() {
        let mut d = Doc::new("Wrapped");
        let long = "Introduction to Chemistry with Laboratory".to_string();
        d.table_wrapped(&["Course", "Status"], &[vec![long, "In progress".into()]], &[80.0, 60.0]);
        let text = String::from_utf8_lossy(&d.finish()).to_string();
        for s in ["(Introduction to)", "(Chemistry with)", "(Laboratory)", "(In progress)"] {
            assert!(text.contains(s), "missing {s}");
        }
        assert!(!text.contains('…'));
    }
}
