//! Writing laid-out pages as PDF. Text is set in the system's Arial and
//! Times faces (or the Liberation fonts that share their metrics),
//! embedded whole so the file prints the same anywhere, and searchable.
//! Without them, the PDF's built-in Helvetica is used.

use crate::fonts::{self, Family};
use crate::{Align, Item, Page, Rect};
use lotus_file::colors::{rgb, LineStyle};
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Ref, Str};
use std::collections::{BTreeMap, HashMap};

/// Gap between a cell's edge and its text.
const PAD: f32 = 2.0;

/// A face, loaded from a font file.
struct Face {
    data: Vec<u8>,
    upem: f32,
    ascent: f32,
    descent: f32,
    /// Glyphs used, with their advance (1/1000 em) and the character.
    used: BTreeMap<u16, (f32, char)>,
}

impl Face {
    fn load(data: Vec<u8>) -> Option<Face> {
        let f = ttf_parser::Face::parse(&data, 0).ok()?;
        let upem = f.units_per_em() as f32;
        let (ascent, descent) = (f.ascender() as f32 / upem, f.descender() as f32 / upem);
        Some(Face {
            data,
            upem,
            ascent,
            descent,
            used: BTreeMap::new(),
        })
    }

    /// Glyph ids for `text`, noted as used, and the width in ems.
    fn shape(&mut self, text: &str) -> (Vec<u16>, f32) {
        let f = ttf_parser::Face::parse(&self.data, 0).expect("parsed before");
        let mut ids = Vec::new();
        let mut width = 0.0;
        for c in text.chars() {
            let g = f
                .glyph_index(c)
                .or_else(|| f.glyph_index('?'))
                .map_or(0, |g| g.0);
            let adv = f.glyph_hor_advance(ttf_parser::GlyphId(g)).unwrap_or(0) as f32 / self.upem;
            self.used.entry(g).or_insert((adv * 1000.0, c));
            ids.push(g);
            width += adv;
        }
        (ids, width)
    }
}

/// The faces of a document: (family, bold, italic) → face, or `None`
/// when no file was found (Helvetica is used then).
struct Faces {
    faces: HashMap<(Family, bool, bool), Option<Face>>,
}

impl Faces {
    fn get(&mut self, family: Family, bold: bool, italic: bool) -> Option<&mut Face> {
        self.faces
            .entry((family, bold, italic))
            .or_insert_with(|| fonts::load(family, bold, italic).and_then(Face::load))
            .as_mut()
    }
}

/// Helvetica's width when no font file is found: an average letter.
const FALLBACK_EM: f32 = 0.55;

fn name_of(family: Family, bold: bool, italic: bool) -> Vec<u8> {
    format!(
        "F{}{}{}",
        if family == Family::Serif { "s" } else { "a" },
        if bold { "b" } else { "" },
        if italic { "i" } else { "" }
    )
    .into_bytes()
}

/// The pages as a PDF file.
pub fn write(pages: &[Page]) -> Vec<u8> {
    let mut faces = Faces {
        faces: HashMap::new(),
    };
    let mut next = 1;
    let mut id = || {
        let r = Ref::new(next);
        next += 1;
        r
    };
    let catalog = id();
    let tree = id();
    let helvetica = id();
    let mut pdf = Pdf::new();
    let mut page_ids = Vec::new();
    let mut used_fonts: Vec<(Family, bool, bool)> = Vec::new();
    let mut needs_helvetica = false;
    let mut streams = Vec::new();
    for page in pages {
        let mut c = Content::new();
        for item in &page.items {
            draw(
                &mut c,
                page.height,
                item,
                &mut faces,
                &mut used_fonts,
                &mut needs_helvetica,
            );
        }
        let page_id = id();
        let content_id = id();
        page_ids.push(page_id);
        streams.push((page_id, content_id, page.width, page.height, c.finish()));
    }
    // Font objects, now that the glyphs used are known.
    let mut font_refs = Vec::new();
    for key in &used_fonts {
        let face = faces.faces.get(key).and_then(Option::as_ref);
        let Some(face) = face else { continue };
        let (type0, cid, desc, file, cmap) = (id(), id(), id(), id(), id());
        let face_name = [b"Lotus456-".as_slice(), &name_of(key.0, key.1, key.2)].concat();
        let base = Name(&face_name);
        pdf.type0_font(type0)
            .base_font(base)
            .encoding_predefined(Name(b"Identity-H"))
            .descendant_font(cid)
            .to_unicode(cmap);
        let mut cf = pdf.cid_font(cid);
        cf.subtype(CidFontType::Type2)
            .base_font(base)
            .system_info(SystemInfo {
                registry: Str(b"Adobe"),
                ordering: Str(b"Identity"),
                supplement: 0,
            })
            .font_descriptor(desc)
            .default_width(0.0)
            .cid_to_gid_map_predefined(Name(b"Identity"));
        {
            let mut w = cf.widths();
            for (g, (adv, _)) in &face.used {
                w.consecutive(*g, [*adv]);
            }
        }
        cf.finish();
        let mut flags = FontFlags::NON_SYMBOLIC;
        if key.0 == Family::Serif {
            flags |= FontFlags::SERIF;
        }
        if key.2 {
            flags |= FontFlags::ITALIC;
        }
        pdf.font_descriptor(desc)
            .name(base)
            .flags(flags)
            .bbox(pdf_writer::Rect::new(-600.0, -300.0, 2000.0, 1000.0))
            .italic_angle(if key.2 { -12.0 } else { 0.0 })
            .ascent(face.ascent * 1000.0)
            .descent(face.descent * 1000.0)
            .cap_height(face.ascent * 700.0)
            .stem_v(if key.1 { 140.0 } else { 80.0 })
            .font_file2(file);
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&face.data, 6);
        pdf.stream(file, &packed)
            .filter(Filter::FlateDecode)
            .pair(Name(b"Length1"), face.data.len() as i32);
        let mut map = pdf_writer::types::UnicodeCmap::new(
            Name(b"Lotus456-UTF16"),
            SystemInfo {
                registry: Str(b"Adobe"),
                ordering: Str(b"UCS"),
                supplement: 0,
            },
        );
        for (g, (_, ch)) in &face.used {
            map.pair(*g, *ch);
        }
        pdf.cmap(cmap, &map.finish());
        font_refs.push((name_of(key.0, key.1, key.2), type0));
    }
    if needs_helvetica {
        pdf.type1_font(helvetica)
            .base_font(Name(b"Helvetica"))
            .encoding_predefined(Name(b"WinAnsiEncoding"));
    }
    for (page_id, content_id, w, h, data) in streams {
        let mut p = pdf.page(page_id);
        p.media_box(pdf_writer::Rect::new(0.0, 0.0, w, h))
            .parent(tree)
            .contents(content_id);
        {
            let mut res = p.resources();
            let mut f = res.fonts();
            for (name, r) in &font_refs {
                f.pair(Name(name), *r);
            }
            if needs_helvetica {
                f.pair(Name(b"Fh"), helvetica);
            }
        }
        p.finish();
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&data, 6);
        pdf.stream(content_id, &packed).filter(Filter::FlateDecode);
    }
    pdf.pages(tree)
        .kids(page_ids.iter().copied())
        .count(page_ids.len() as i32);
    pdf.catalog(catalog).pages(tree);
    pdf.finish()
}

fn draw(
    c: &mut Content,
    h: f32,
    item: &Item,
    faces: &mut Faces,
    used: &mut Vec<(Family, bool, bool)>,
    helvetica: &mut bool,
) {
    let y = |v: f32| h - v;
    match item {
        Item::Fill { rect, fill } => {
            if let Some([r, g, b]) = fill.average_rgb() {
                c.set_fill_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                c.rect(rect.x0, y(rect.y1), rect.x1 - rect.x0, rect.y1 - rect.y0);
                c.fill_nonzero();
            }
        }
        Item::Shade { rect } => {
            c.set_fill_gray(0.93);
            c.rect(rect.x0, y(rect.y1), rect.x1 - rect.x0, rect.y1 - rect.y0);
            c.fill_nonzero();
        }
        Item::Rule { from, to } => {
            c.set_stroke_gray(0.7);
            c.set_line_width(0.3);
            c.set_dash_pattern([], 0.0);
            c.move_to(from.0, y(from.1));
            c.line_to(to.0, y(to.1));
            c.stroke();
        }
        Item::Border {
            from,
            to,
            line,
            scale,
        } => {
            let Some([r, g, b]) = rgb(line.color) else {
                return;
            };
            c.set_stroke_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
            let s = *scale;
            let (width, dash): (f32, &[f32]) = match line.style {
                LineStyle::Thick => (1.5, &[]),
                LineStyle::FineDash => (0.75, &[2.25, 1.5]),
                LineStyle::Dotted => (0.75, &[0.75, 0.75]),
                LineStyle::Dashed => (0.75, &[6.75, 3.75]),
                LineStyle::DashDot => (0.75, &[6.0, 1.5, 2.25, 1.5]),
                LineStyle::Double => (0.5, &[]),
                _ => (0.75, &[]),
            };
            c.set_line_width(width * s);
            c.set_dash_pattern(dash.iter().map(|d| d * s), 0.0);
            let horizontal = from.1 == to.1;
            let offsets: &[f32] = if line.style == LineStyle::Double {
                &[-0.75, 0.75]
            } else {
                &[0.0]
            };
            for o in offsets {
                let (dx, dy) = if horizontal {
                    (0.0, o * s)
                } else {
                    (o * s, 0.0)
                };
                c.move_to(from.0 + dx, y(from.1 + dy));
                c.line_to(to.0 + dx, y(to.1 + dy));
                c.stroke();
            }
            c.set_dash_pattern([], 0.0);
        }
        Item::Chart {
            rect,
            clip,
            data,
            unit,
        } => {
            c.save_state();
            clip_to(c, h, clip);
            let mut canvas = PdfCanvas {
                c,
                h,
                faces,
                used,
                helvetica,
            };
            crate::chart::render(&mut canvas, *rect, data, *unit);
            c.restore_state();
        }
        Item::Text {
            rect,
            clip,
            text,
            align,
            font,
            rgb: [r, g, b],
        } => {
            let family = Family::of(font.typeface.as_deref());
            let Encoded {
                bytes,
                width,
                ascent,
                descent,
                name,
            } = encode(faces, used, helvetica, family, font.bold, font.italic, text);
            let size = font.size;
            let width = width * size;
            let x = match align {
                Align::Left => rect.x0 + PAD,
                Align::Right => rect.x1 - PAD - width,
                Align::Center => (rect.x0 + rect.x1 - width) / 2.0,
            };
            let mid = (rect.y0 + rect.y1) / 2.0;
            let base = mid + (ascent + descent) / 2.0 * size;
            c.save_state();
            clip_to(c, h, clip);
            c.set_fill_rgb(*r as f32 / 255.0, *g as f32 / 255.0, *b as f32 / 255.0);
            c.begin_text();
            c.set_font(Name(&name), size);
            c.set_text_matrix([1.0, 0.0, 0.0, 1.0, x, y(base)]);
            c.show(Str(&bytes));
            c.end_text();
            if font.underline {
                c.set_stroke_rgb(*r as f32 / 255.0, *g as f32 / 255.0, *b as f32 / 255.0);
                c.set_line_width(size * 0.06);
                let uy = y(base + size * 0.12);
                c.move_to(x, uy);
                c.line_to(x + width, uy);
                c.stroke();
            }
            c.restore_state();
        }
    }
}

/// Text ready for a content stream in a given face.
struct Encoded {
    bytes: Vec<u8>,
    /// In ems.
    width: f32,
    ascent: f32,
    descent: f32,
    name: Vec<u8>,
}

fn encode(
    faces: &mut Faces,
    used: &mut Vec<(Family, bool, bool)>,
    helvetica: &mut bool,
    family: Family,
    bold: bool,
    italic: bool,
    text: &str,
) -> Encoded {
    match faces.get(family, bold, italic) {
        Some(face) => {
            let (ids, width) = face.shape(text);
            if !used.contains(&(family, bold, italic)) {
                used.push((family, bold, italic));
            }
            Encoded {
                bytes: ids.iter().flat_map(|g| g.to_be_bytes()).collect(),
                width,
                ascent: face.ascent,
                descent: face.descent,
                name: name_of(family, bold, italic),
            }
        }
        None => {
            *helvetica = true;
            Encoded {
                bytes: text
                    .chars()
                    .map(|ch| if (ch as u32) < 256 { ch as u8 } else { b'?' })
                    .collect(),
                width: FALLBACK_EM * text.chars().count() as f32,
                ascent: 0.72,
                descent: -0.21,
                name: b"Fh".to_vec(),
            }
        }
    }
}

/// A chart drawn into a page's content stream.
struct PdfCanvas<'a> {
    c: &'a mut Content,
    h: f32,
    faces: &'a mut Faces,
    used: &'a mut Vec<(Family, bool, bool)>,
    helvetica: &'a mut bool,
}

fn rgb_f([r, g, b]: [u8; 3]) -> (f32, f32, f32) {
    (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

impl crate::chart::Canvas for PdfCanvas<'_> {
    fn fill_rect(&mut self, r: Rect, rgb: [u8; 3]) {
        let (cr, cg, cb) = rgb_f(rgb);
        self.c.set_fill_rgb(cr, cg, cb);
        self.c.rect(r.x0, self.h - r.y1, r.x1 - r.x0, r.y1 - r.y0);
        self.c.fill_nonzero();
    }
    fn stroke_rect(&mut self, r: Rect, rgb: [u8; 3], width: f32) {
        let (cr, cg, cb) = rgb_f(rgb);
        self.c.set_stroke_rgb(cr, cg, cb);
        self.c.set_line_width(width);
        self.c.rect(r.x0, self.h - r.y1, r.x1 - r.x0, r.y1 - r.y0);
        self.c.stroke();
    }
    fn polygon(&mut self, pts: &[(f32, f32)], fill: [u8; 3], outline: Option<([u8; 3], f32)>) {
        let Some(&(x, y)) = pts.first() else { return };
        let (cr, cg, cb) = rgb_f(fill);
        self.c.set_fill_rgb(cr, cg, cb);
        self.c.move_to(x, self.h - y);
        for &(x, y) in &pts[1..] {
            self.c.line_to(x, self.h - y);
        }
        self.c.close_path();
        match outline {
            Some((rgb, w)) => {
                let (sr, sg, sb) = rgb_f(rgb);
                self.c.set_stroke_rgb(sr, sg, sb);
                self.c.set_line_width(w);
                self.c.fill_nonzero_and_stroke();
            }
            None => {
                self.c.fill_nonzero();
            }
        }
    }
    fn polyline(&mut self, pts: &[(f32, f32)], rgb: [u8; 3], width: f32) {
        let Some(&(x, y)) = pts.first() else { return };
        let (cr, cg, cb) = rgb_f(rgb);
        self.c.set_stroke_rgb(cr, cg, cb);
        self.c.set_line_width(width);
        self.c.move_to(x, self.h - y);
        for &(x, y) in &pts[1..] {
            self.c.line_to(x, self.h - y);
        }
        self.c.stroke();
    }
    fn text(
        &mut self,
        at: (f32, f32),
        h: Align,
        v: crate::chart::VAlign,
        text: &str,
        size: f32,
        bold: bool,
        upward: bool,
    ) {
        use crate::chart::VAlign;
        let e = encode(
            self.faces,
            self.used,
            self.helvetica,
            Family::Sans,
            bold,
            false,
            text,
        );
        let width = e.width * size;
        self.c.set_fill_rgb(0.0, 0.0, 0.0);
        self.c.begin_text();
        self.c.set_font(Name(&e.name), size);
        if upward {
            // Reading upwards, centred on `at`.
            let xb = at.0 + (e.ascent + e.descent) / 2.0 * size;
            let yb = self.h - at.1 - width / 2.0;
            self.c.set_text_matrix([0.0, 1.0, -1.0, 0.0, xb, yb]);
        } else {
            let x = match h {
                Align::Left => at.0,
                Align::Center => at.0 - width / 2.0,
                Align::Right => at.0 - width,
            };
            let base = match v {
                VAlign::Top => at.1 + e.ascent * size,
                VAlign::Center => at.1 + (e.ascent + e.descent) / 2.0 * size,
                VAlign::Bottom => at.1 + e.descent * size,
            };
            self.c
                .set_text_matrix([1.0, 0.0, 0.0, 1.0, x, self.h - base]);
        }
        self.c.show(Str(&e.bytes));
        self.c.end_text();
    }
    fn text_width(&mut self, text: &str, size: f32) -> f32 {
        encode(
            self.faces,
            self.used,
            self.helvetica,
            Family::Sans,
            false,
            false,
            text,
        )
        .width
            * size
    }
}

fn clip_to(c: &mut Content, h: f32, r: &Rect) {
    c.rect(r.x0, h - r.y1, r.x1 - r.x0, r.y1 - r.y0);
    c.clip_nonzero();
    c.end_path();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{paginate, PageSetup};
    use lotus_file::{Address, Cell, LabelPrefix, Workbook};

    #[test]
    fn writes_a_pdf() {
        let mut wb = Workbook::default();
        wb.set(
            Address::new(0, 0, 0),
            Cell::Label {
                prefix: LabelPrefix::Left,
                text: "Budget 2026 – café".into(),
            },
        );
        wb.set(Address::new(0, 1, 1), Cell::Number(42.5));
        let setup = PageSetup {
            header: "|Page #".into(),
            gridlines: true,
            frame: true,
            ..Default::default()
        };
        let pages = paginate(&wb, 0, &setup, "01-Jan-26");
        let bytes = write(&pages);
        assert!(bytes.starts_with(b"%PDF-"));
        assert!(bytes.ends_with(b"%%EOF") || bytes.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&bytes);
        assert!(text.contains("/Count 1"));
        assert!(text.contains("/MediaBox [0 0 612 792]"));
    }
}
