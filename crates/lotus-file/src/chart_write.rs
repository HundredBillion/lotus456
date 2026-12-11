//! Making charts in a .123 file: what 1-2-3 9.8 writes when it makes a
//! chart, found by comparing a file before and after (docs/format-notes.md,
//! "Making a chart"). A chart is:
//!
//! - its stream (class `WCHChart`, named `Chart N`): a copy of a chart of
//!   the same type that 1-2-3 made (`chart_templates.rs`), with the titles
//!   put in;
//! - range records 0x0A in the cell block, byte 3 = N;
//! - one range object per range (`0x104 00 06 1a 01`, with the range as
//!   text in record 0x643), among the workbook's range objects;
//! - a chart object (`00 12 22 01`) in its sheet's chart container (`00 02
//!   22 01`, made with the first chart on a sheet), which points at the
//!   range objects (records 0x481) and names the stream (0x500), followed
//!   by the frame (0x39A).

use crate::address::Address;
use crate::chart_templates as t;
use crate::charts::{ChartSpec, ChartType};
use crate::edit::Block;
use crate::writer::{addr4, Out, WriteError};

/// A chart to write, with its number and object ids.
pub(crate) struct NewChart<'a> {
    pub spec: &'a ChartSpec,
    /// N in its stream's name `Chart N`, and byte 3 of its range records.
    pub number: u8,
    /// Its frame's number (`Chart k` on the frame).
    pub frame_number: u32,
    /// Object ids: the chart object, and two inside it.
    pub ids: [u32; 3],
    /// Its ranges: (role in record 0x481, range object id, block).
    pub ranges: Vec<(u32, u32, Block)>,
}

/// Number the charts to make and give them object ids from `next`.
pub(crate) fn plan<'a>(
    charts: &'a [ChartSpec],
    mut number: u8,
    mut frame_number: u32,
    mut reuse: Option<u32>,
    next: &mut u32,
) -> Vec<NewChart<'a>> {
    let mut id = || {
        *next += 1;
        *next - 1
    };
    charts
        .iter()
        .map(|spec| {
            let ids = [id(), id(), id()];
            let mut ranges = vec![(0xff, id(), spec.whole())];
            for (k, (data, legend)) in spec.series.iter().enumerate().take(6) {
                ranges.push((k as u32 + 1, id(), *data));
                if let Some(l) = legend {
                    ranges.push((0x79 + k as u32, id(), *l));
                }
            }
            if let Some(x) = spec.x {
                ranges.push((0xe9, id(), x));
            }
            // The last range object (written first) takes the workbook's
            // placeholder object, as 1-2-3 does.
            if let (Some(r), Some(last)) = (reuse.take(), ranges.last_mut()) {
                last.1 = r;
            }
            let c = NewChart {
                spec,
                number,
                frame_number,
                ids,
                ranges,
            };
            number = number.saturating_add(1);
            frame_number += 1;
            c
        })
        .collect()
}

/// A chart's range records (0x0A), as 1-2-3 orders them: series, X,
/// legends, then the whole range.
pub(crate) fn range_records(c: &NewChart, w: &mut Out) -> Result<(), WriteError> {
    let mut roles: Vec<(u8, Block)> = Vec::new();
    for (k, (data, _)) in c.spec.series.iter().enumerate().take(6) {
        roles.push((0x39 + k as u8, *data));
    }
    if let Some(x) = c.spec.x {
        roles.push((0x3F, x));
    }
    for (k, (_, legend)) in c.spec.series.iter().enumerate().take(6) {
        if let Some(l) = legend {
            roles.push((0x46 + k as u8, *l));
        }
    }
    roles.push((0x5B, c.spec.whole()));
    for (role, b) in roles {
        let mut p = vec![
            0, 0, 0x19, c.number, 0x47, role, 0, 3, 0xc4, 0x32, 0xe8, 0x01,
        ];
        p.extend([0x1f, 0, 0, 0, 8, 0]);
        p.extend(addr4(b.start));
        p.extend(addr4(b.end));
        w.rec(0x0A, &p, b.start)?;
    }
    Ok(())
}

/// The range text 1-2-3 stores for a block.
fn text(b: Block) -> String {
    crate::workbook::range_text(b.start, b.end)
}

/// A chart's range objects. `sheet_object` gives the id of a sheet's
/// inner object (`00 02 1a 01`), which each range object refers to;
/// `version` is the file's record 0x642 (3 when it has none).
pub(crate) fn range_objects(
    c: &NewChart,
    sheet_object: &impl Fn(u8) -> u32,
    version: Option<&[u8]>,
    w: &mut Out,
) -> Result<(), WriteError> {
    // In the reverse of the chart's order, as 1-2-3 writes them.
    for &(_, id, b) in c.ranges.iter().rev() {
        let owner = sheet_object(b.start.sheet);
        range_object(id, &text(b), owner, version, b.start, w)?;
    }
    Ok(())
}

/// A range object (`00 06 1a 01`): its id, its range as text, and the
/// sheet object owning it. `version` is the file's record 0x642 (3 when
/// it has none).
pub(crate) fn range_object(
    id: u32,
    range: &str,
    owner: u32,
    version: Option<&[u8]>,
    at: Address,
    w: &mut Out,
) -> Result<(), WriteError> {
    let owner = owner.to_le_bytes();
    w.rec(0x104, &[0, 6, 0x1a, 1], at)?;
    w.rec(0x100, &id.to_le_bytes(), at)?;
    w.rec(0x642, version.unwrap_or(&[3, 0, 0, 0]), at)?;
    let mut t = crate::text::encode_lmbcs(range);
    t.push(0);
    w.rec(0x643, &t, at)?;
    w.rec(0x106, &[], at)?;
    let mut flags = vec![0u8; 20];
    flags[0] = 1;
    w.rec(0x304, &flags, at)?;
    w.rec(0x107, &[], at)?;
    w.rec(0x10B, &owner, at)?;
    w.rec(0x285, &owner, at)?;
    w.rec(0x105, &[0, 6, 0x1a, 1], at)?;
    Ok(())
}

/// A sheet's chart container, holding `charts`. `ids` are the container's
/// and its first inner object's; `sheet_41a` the sheet's `00 04 1a 01`
/// object, which the container refers to.
pub(crate) fn container(
    charts: &[&NewChart],
    drawn: &[Vec<(u16, Vec<u8>)>],
    ids: [u32; 2],
    sheet_41a: u32,
    w: &mut Out,
) -> Result<(), WriteError> {
    let at = Address::default();
    w.rec(0x104, &[0, 2, 0x22, 1], at)?;
    w.rec(0x100, &ids[0].to_le_bytes(), at)?;
    w.rec(0x106, &[], at)?;
    w.rec(0x104, &[0, 6, 0x22, 1], at)?;
    w.rec(0x100, &ids[1].to_le_bytes(), at)?;
    w.rec(0x103, &sheet_41a.to_le_bytes(), at)?;
    w.rec(0x105, &[0, 6, 0x22, 1], at)?;
    w.rec(0x107, &[], at)?;
    w.rec(0x10B, &ids[0].to_le_bytes(), at)?;
    w.rec(0x381, t::REC_381, at)?;
    w.rec(0x385, t::REC_385, at)?;
    w.rec(0x106, &[], at)?;
    for c in charts {
        chart_object(c, ids, w)?;
    }
    for d in drawn {
        for (op, p) in d {
            w.rec(*op, p, at)?;
        }
    }
    w.rec(0x107, &[], at)?;
    w.rec(0x386, &[], at)?;
    w.rec(0x105, &[0, 2, 0x22, 1], at)
}

/// A chart object and its frame, inside the container whose ids are
/// `container`.
pub(crate) fn chart_object(
    c: &NewChart,
    container: [u32; 2],
    w: &mut Out,
) -> Result<(), WriteError> {
    let at = Address::new(c.spec.sheet, 0, 0);
    let [obj, d, e] = c.ids;
    w.rec(0x104, &[0, 0x12, 0x22, 1], at)?;
    w.rec(0x100, &obj.to_le_bytes(), at)?;
    w.rec(0x10B, &container[0].to_le_bytes(), at)?;
    w.rec(0x106, &[], at)?;
    let mut flags = vec![0u8; 20];
    flags[0] = 1;
    w.rec(0x304, &flags, at)?;
    w.rec(0x107, &[], at)?;
    w.rec(0x106, &[], at)?;
    w.rec(0x104, &[0, 2, 0x56, 1], at)?;
    w.rec(0x100, &d.to_le_bytes(), at)?;
    w.rec(0x106, &[], at)?;
    w.rec(0x104, &[0, 4, 0x56, 1], at)?;
    w.rec(0x100, &e.to_le_bytes(), at)?;
    w.rec(0x103, &container[1].to_le_bytes(), at)?;
    w.rec(0x105, &[0, 4, 0x56, 1], at)?;
    w.rec(0x107, &[], at)?;
    let n = c.number as u32;
    let mut p = 1u32.to_le_bytes().to_vec();
    p.extend((n - 1).to_le_bytes());
    p.extend(n.to_le_bytes());
    w.rec(0x502, &p, at)?;
    w.rec(0x480, &(c.ranges.len() as u32).to_le_bytes(), at)?;
    for &(role, id, _) in &c.ranges {
        let mut p = role.to_le_bytes().to_vec();
        p.extend((if role == 0xff { 1u32 } else { 3 }).to_le_bytes());
        p.extend(id.to_le_bytes());
        w.rec(0x481, &p, at)?;
    }
    let name = format!("Chart {}", c.number);
    let mut p = vec![0, 0, 0, 0];
    p.extend((name.len() as u16).to_le_bytes());
    p.extend(name.as_bytes());
    w.rec(0x500, &p, at)?;
    w.rec(0x503, &[], at)?;
    w.rec(0x105, &[0, 2, 0x56, 1], at)?;
    w.rec(0x107, &[], at)?;
    w.rec(0x384, &[], at)?;
    w.rec(0x105, &[0, 0x12, 0x22, 1], at)?;
    w.rec(0x39A, &frame(c), at)
}

/// The frame record: the template's, with the frame's number and name,
/// position, and the ids of the chart object's two inner objects (18
/// and 4 bytes from its end).
fn frame(c: &NewChart) -> Vec<u8> {
    let tpl = t::REC_39A;
    let old = u16::from_le_bytes([tpl[14], tpl[15]]) as usize;
    let mut name = format!("Chart {}", c.frame_number).into_bytes();
    name.push(0);
    let mut p = c.frame_number.to_le_bytes().to_vec();
    p.extend(&tpl[4..14]);
    p.extend((name.len() as u16).to_le_bytes());
    p.extend(&name);
    p.extend(&tpl[16 + old..]);
    let at = 16 + name.len() + 48;
    for (i, v) in c.spec.frame.iter().enumerate() {
        p[at + 4 * i..at + 4 * i + 4].copy_from_slice(&v.to_le_bytes());
    }
    let n = p.len();
    p[n - 18..n - 14].copy_from_slice(&c.ids[1].to_le_bytes());
    p[n - 4..].copy_from_slice(&c.ids[2].to_le_bytes());
    p
}

/// The chart's stream: the template for its type with the titles (0x12
/// strings 12 and 13) and axis titles (9 and 10) put in.
pub(crate) fn stream(spec: &ChartSpec) -> Vec<u8> {
    let tpl = match spec.kind {
        ChartType::Line => t::STREAM_LINE,
        ChartType::Area => t::STREAM_AREA,
        ChartType::Mixed => t::STREAM_MIXED,
        ChartType::Pie => t::STREAM_PIE,
        ChartType::Hlco => t::STREAM_HLCO,
        ChartType::Xy => t::STREAM_XY,
        ChartType::Bar | ChartType::Other(_) => t::STREAM_BAR,
    };
    // Header: `00 02 04 00 .cht`, u16 name length, name, u32, u32 length
    // of the records that follow; after them comes a record 0x2AF4.
    let n = u16::from_le_bytes([tpl[8], tpl[9]]) as usize;
    let body_at = 8 + 2 + n + 8;
    let len = u32::from_le_bytes(tpl[body_at - 4..body_at].try_into().unwrap()) as usize;
    let end = body_at + len;
    let mut body = Vec::new();
    let mut i = body_at;
    while i + 4 <= end {
        let op = u16::from_le_bytes([tpl[i], tpl[i + 1]]);
        let len = u16::from_le_bytes([tpl[i + 2], tpl[i + 3]]) as usize;
        let p = &tpl[i + 4..i + 4 + len];
        let idx = (op == 0x12 && len >= 2).then(|| u16::from_be_bytes([p[0], p[1]]));
        let new = match idx {
            Some(9) => Some(spec.x_axis_title.as_deref().unwrap_or("")),
            Some(10) => Some(spec.y_axis_title.as_deref().unwrap_or("")),
            Some(12) => Some(spec.title[0].as_deref().unwrap_or("")),
            Some(13) => Some(spec.title[1].as_deref().unwrap_or("")),
            _ => None,
        };
        match new {
            Some(text) => {
                let mut q = p[..2].to_vec();
                if !text.is_empty() {
                    for u in text.encode_utf16().chain([0]) {
                        q.extend(u.to_le_bytes());
                    }
                }
                body.extend(0x12u16.to_le_bytes());
                body.extend((q.len() as u16).to_le_bytes());
                body.extend(q);
            }
            None => body.extend(&tpl[i..i + 4 + len]),
        }
        i += 4 + len;
    }
    let mut out = tpl[..body_at - 4].to_vec();
    out.extend((body.len() as u32).to_le_bytes());
    out.extend(body);
    out.extend(&tpl[end..]);
    out
}
