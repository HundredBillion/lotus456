//! Charts in .123 files (1-2-3 9.8), as far as they are decoded: type,
//! data ranges, legends, titles and where the chart sits on the sheet.
//!
//! A chart is spread over three places (see docs/format-notes.md,
//! "Charts"):
//! - its ranges are main-stream records 0x0A whose byte 4 is `G` (0x47);
//!   byte 5 says what the range is for, and each chart's set ends with the
//!   whole charted range;
//! - its own records are an embedded `.cht` stream ([`Workbook::embedded`]):
//!   type, series types, typed titles;
//! - its frame is a main-stream record 0x39A: name and position in twips.
//!
//! The three are tied together by the stream's name in the file's
//! directory ("Chart 2"): the frame's chart object names it (record
//! 0x500) and the range records carry its number (byte 3).

use crate::{Address, Block, Workbook};

/// The chart type (record 0x2710, byte 15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChartType {
    Bar,
    Line,
    Area,
    Mixed,
    Pie,
    Hlco,
    Xy,
    Other(u8),
}

impl ChartType {
    fn from_code(c: u8) -> Self {
        match c {
            0x00 => ChartType::Bar,
            0x0A => ChartType::Line,
            0x0B => ChartType::Area,
            0x0C => ChartType::Mixed,
            0x0D => ChartType::Pie,
            0x19 => ChartType::Hlco,
            0x1B => ChartType::Xy,
            n => ChartType::Other(n),
        }
    }
}

/// How one series is drawn (record 0x27E2, byte 1), which matters in mixed
/// charts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeriesType {
    Line,
    Bar,
    Area,
    Hlco,
    Other(u8),
}

impl SeriesType {
    fn from_code(c: u8) -> Self {
        match c {
            1 => SeriesType::Line,
            2 => SeriesType::Bar,
            4 => SeriesType::Area,
            8 => SeriesType::Hlco,
            n => SeriesType::Other(n),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub data: Block,
    /// The cell holding the legend text.
    pub legend: Option<Block>,
    pub kind: SeriesType,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chart {
    /// "Chart 1"...
    pub name: String,
    pub kind: ChartType,
    /// Category labels (or X values for an XY chart).
    pub x: Option<Block>,
    pub series: Vec<Series>,
    /// Title lines typed into the chart.
    pub title: [Option<String>; 2],
    /// Title lines taken from cells.
    pub title_cells: [Option<Block>; 2],
    pub x_axis_title: Option<String>,
    pub y_axis_title: Option<String>,
    /// Where the chart is: left, top, right, bottom in twips from the
    /// sheet's top-left corner.
    pub frame: Option<[u32; 4]>,
    /// The sheet it is on (255: on a sheet since deleted).
    pub sheet: u8,
    /// The name of its stream in the file ("Chart 2"), for a chart read
    /// from one.
    pub stream: Option<String>,
    /// For a chart made since: its place in [`Workbook::new_charts`].
    pub added: Option<usize>,
}

/// Range roles (byte 5 of a chart's 0x0A record).
const SERIES_FIRST: u8 = 0x39;
const SERIES_LAST: u8 = 0x3E;
const X_RANGE: u8 = 0x3F;
const LEGEND_FIRST: u8 = 0x46;
const LEGEND_LAST: u8 = 0x4B;
const TITLE_1: u8 = 0x52;
const TITLE_2: u8 = 0x53;
const WHOLE: u8 = 0x5B;

/// A chart range record: its role and block.
fn range_record(p: &[u8]) -> Option<(u8, Block)> {
    if p.len() < 26 || p[4] != 0x47 {
        return None;
    }
    let at = |i: usize| Address::new(p[i + 2], p[i + 3], u16::from_le_bytes([p[i], p[i + 1]]));
    Some((p[5], Block::new(at(18), at(22))))
}

/// The records of an embedded stream.
fn stream_records(s: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut i = 0;
    std::iter::from_fn(move || {
        let op = u16::from_le_bytes(s.get(i..i + 2)?.try_into().ok()?);
        let len = u16::from_le_bytes(s.get(i + 2..i + 4)?.try_into().ok()?) as usize;
        let p = s.get(i + 4..i + 4 + len)?;
        i += 4 + len;
        Some((op, p))
    })
}

/// A 0x12 string record: (index, text). The index is big-endian; the
/// text is UTF-16LE up to a NUL.
fn string_record(p: &[u8]) -> Option<(u16, String)> {
    let idx = u16::from_be_bytes(p.get(0..2)?.try_into().ok()?);
    let units: Vec<u16> = p[2..]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|&u| u != 0)
        .collect();
    Some((idx, String::from_utf16_lossy(&units)))
}

/// A chart as Lotus 456 makes it: what it shows and where.
#[derive(Debug, Clone, PartialEq)]
pub struct ChartSpec {
    pub sheet: u8,
    pub kind: ChartType,
    /// Category labels (or X values for an XY chart).
    pub x: Option<Block>,
    /// Each series' data and the cell holding its legend.
    pub series: Vec<(Block, Option<Block>)>,
    /// Title lines.
    pub title: [Option<String>; 2],
    pub x_axis_title: Option<String>,
    pub y_axis_title: Option<String>,
    /// Left, top, right, bottom in twips from the sheet's top-left corner.
    pub frame: [u32; 4],
}

impl ChartSpec {
    /// A chart of `block` as 1-2-3's Create > Chart makes it: with more
    /// columns than rows (or as many), each row after the first is a
    /// series, its first cell the legend, and the first row the X labels;
    /// otherwise the same by columns. It is placed to the right of the
    /// block, 4 inches by 2.5.
    pub fn of_block(wb: &Workbook, block: Block, kind: ChartType) -> ChartSpec {
        let (s, e) = (block.start, block.end);
        let by_rows = (e.col - s.col) >= (e.row - s.row) as u8 || e.row - s.row > 255;
        let mut series = Vec::new();
        let x;
        if by_rows {
            let first = if e.col > s.col { s.col + 1 } else { s.col };
            x = (e.row > s.row).then(|| {
                Block::new(
                    Address::new(s.sheet, first, s.row),
                    Address::new(s.sheet, e.col, s.row),
                )
            });
            let top = if e.row > s.row { s.row + 1 } else { s.row };
            for r in top..=e.row {
                let data = Block::new(
                    Address::new(s.sheet, first, r),
                    Address::new(s.sheet, e.col, r),
                );
                let legend = (e.col > s.col).then(|| Block::cell(Address::new(s.sheet, s.col, r)));
                series.push((data, legend));
            }
        } else {
            let first = if e.row > s.row { s.row + 1 } else { s.row };
            x = (e.col > s.col).then(|| {
                Block::new(
                    Address::new(s.sheet, s.col, first),
                    Address::new(s.sheet, s.col, e.row),
                )
            });
            let left = if e.col > s.col { s.col + 1 } else { s.col };
            for c in left..=e.col {
                let data = Block::new(
                    Address::new(s.sheet, c, first),
                    Address::new(s.sheet, c, e.row),
                );
                let legend = (e.row > s.row).then(|| Block::cell(Address::new(s.sheet, c, s.row)));
                series.push((data, legend));
            }
        }
        series.truncate(6);
        let left = wb.col_left_twips(s.sheet, e.col.saturating_add(1));
        let top = wb.row_top_twips(s.sheet, s.row);
        ChartSpec {
            sheet: s.sheet,
            kind,
            x,
            series,
            title: [None, None],
            x_axis_title: None,
            y_axis_title: None,
            frame: [left, top, left + 5760, top + 3600],
        }
    }

    /// The whole range charted: every range's corners.
    pub fn whole(&self) -> Block {
        let mut blocks = self
            .series
            .iter()
            .flat_map(|(d, l)| [Some(*d), *l])
            .flatten()
            .chain(self.x);
        let first = blocks
            .next()
            .unwrap_or(Block::cell(Address::new(self.sheet, 0, 0)));
        blocks.fold(first, |a, b| {
            Block::new(
                Address::new(
                    a.start.sheet.min(b.start.sheet),
                    a.start.col.min(b.start.col),
                    a.start.row.min(b.start.row),
                ),
                Address::new(
                    a.end.sheet.max(b.end.sheet),
                    a.end.col.max(b.end.col),
                    a.end.row.max(b.end.row),
                ),
            )
        })
    }
}

/// The number in a chart stream's name ("Chart 2" -> 2), which its range
/// records carry in byte 3.
fn stream_number(name: &str) -> Option<u8> {
    name.strip_prefix("Chart ")?.parse().ok()
}

impl Workbook {
    /// The charts: those in the file (less any deleted), then those made
    /// since.
    pub fn charts(&self) -> Vec<Chart> {
        let mut out = self.file_charts();
        out.retain(|c| {
            !c.stream
                .as_ref()
                .is_some_and(|s| self.removed_charts.contains(s))
        });
        for (k, spec) in self.new_charts.iter().enumerate() {
            out.push(Chart {
                name: format!("New chart {}", k + 1),
                kind: spec.kind,
                x: spec.x,
                series: spec
                    .series
                    .iter()
                    .map(|&(data, legend)| Series {
                        data,
                        legend,
                        kind: SeriesType::Bar,
                    })
                    .collect(),
                title: spec.title.clone(),
                title_cells: [None, None],
                x_axis_title: spec.x_axis_title.clone(),
                y_axis_title: spec.y_axis_title.clone(),
                frame: Some(spec.frame),
                sheet: spec.sheet,
                stream: None,
                added: Some(k),
            });
        }
        out
    }

    /// Add a chart (written into the file on the next .123 save).
    pub fn add_chart(&mut self, spec: ChartSpec) {
        self.new_charts.push(spec);
    }

    /// Delete chart `c` (one of [`Workbook::charts`]).
    pub fn delete_chart(&mut self, c: &Chart) {
        if let Some(k) = c.added {
            if k < self.new_charts.len() {
                self.new_charts.remove(k);
            }
        } else if let Some(s) = &c.stream {
            if !self.removed_charts.contains(s) {
                self.removed_charts.push(s.clone());
            }
        }
    }

    /// Replace chart `c` with `spec`. A chart from the file is deleted and
    /// made again.
    pub fn change_chart(&mut self, c: &Chart, spec: ChartSpec) {
        match c.added {
            Some(k) if k < self.new_charts.len() => self.new_charts[k] = spec,
            _ => {
                self.delete_chart(c);
                self.new_charts.push(spec);
            }
        }
    }

    /// The charts in the file. With the file's directory read, a chart's
    /// stream, frame and ranges are matched by the stream's name ("Chart
    /// 2"; its ranges carry the 2); otherwise they are taken in order.
    fn file_charts(&self) -> Vec<Chart> {
        let streams: Vec<_> = self.embedded.iter().filter(|e| e.kind == ".cht").collect();
        let ranges: Vec<(u8, u8, Block)> = self
            .chart_ranges
            .iter()
            .filter_map(|p| range_record(p).map(|(role, b)| (p[3], role, b)))
            .collect();
        // By order: each chart's ranges end with its whole range.
        let mut groups: Vec<Vec<(u8, Block)>> = vec![Vec::new()];
        for &(_, role, b) in &ranges {
            groups.last_mut().unwrap().push((role, b));
            if role == WHOLE {
                groups.push(Vec::new());
            }
        }
        groups.retain(|g| !g.is_empty());
        let named = !streams.is_empty() && streams.iter().all(|s| !s.stream_name.is_empty());
        let n = if named {
            streams.len()
        } else {
            streams.len().max(groups.len())
        };
        let mut charts: Vec<(usize, Chart)> = (0..n)
            .map(|i| {
                let stream = streams.get(i).copied();
                let frame_index = match (named, stream) {
                    (true, Some(s)) => self
                        .chart_frame_streams
                        .iter()
                        .position(|f| *f == s.stream_name),
                    _ => Some(i),
                };
                let group: Vec<(u8, Block)> = match (named, stream) {
                    (true, Some(s)) => {
                        let num = stream_number(&s.stream_name);
                        ranges
                            .iter()
                            .filter(|(k, ..)| Some(*k) == num)
                            .map(|&(_, r, b)| (r, b))
                            .collect()
                    }
                    _ => groups.get(i).cloned().unwrap_or_default(),
                };
                (
                    frame_index.unwrap_or(usize::MAX),
                    self.chart_from(stream, frame_index, &group, i),
                )
            })
            .collect();
        // In the order of their frames, which is the order 1-2-3 draws
        // them in.
        charts.sort_by_key(|(k, _)| *k);
        charts.into_iter().map(|(_, c)| c).collect()
    }

    fn chart_from(
        &self,
        stream: Option<&crate::Embedded>,
        frame_index: Option<usize>,
        group: &[(u8, Block)],
        i: usize,
    ) -> Chart {
        let frame_rec = frame_index.and_then(|k| self.chart_frames.get(k));
        let name = frame_rec
            .and_then(|p| p.get(16..))
            .map(|n| {
                let end = n.iter().position(|&c| c == 0).unwrap_or(n.len());
                String::from_utf8_lossy(&n[..end]).into_owned()
            })
            .unwrap_or_else(|| format!("Chart {}", i + 1));
        let mut c = Chart {
            name,
            kind: ChartType::Bar,
            x: None,
            series: Vec::new(),
            title: [None, None],
            title_cells: [None, None],
            x_axis_title: None,
            y_axis_title: None,
            frame: frame_rec.and_then(|p| frame_edges(p)),
            sheet: frame_index
                .and_then(|k| self.chart_frame_sheets.get(k))
                .copied()
                .unwrap_or(0),
            stream: stream
                .map(|s| s.stream_name.clone())
                .filter(|s| !s.is_empty()),
            added: None,
        };
        let mut series_types = Vec::new();
        if let Some(s) = stream {
            for (op, p) in stream_records(&s.stream) {
                match op {
                    0x2710 if p.len() > 15 => c.kind = ChartType::from_code(p[15]),
                    0x27E2 if p.len() > 1 => series_types.push(p[1]),
                    0x12 => match string_record(p) {
                        Some((9, t)) if !t.is_empty() => c.x_axis_title = Some(t),
                        Some((10, t)) if !t.is_empty() => c.y_axis_title = Some(t),
                        Some((12, t)) if !t.is_empty() => c.title[0] = Some(t),
                        Some((13, t)) if !t.is_empty() => c.title[1] = Some(t),
                        _ => {}
                    },
                    _ => {}
                }
            }
        }
        let mut series: Vec<(u8, Block)> = Vec::new();
        let mut legends: Vec<(u8, Block)> = Vec::new();
        for &(role, b) in group {
            match role {
                SERIES_FIRST..=SERIES_LAST => series.push((role - SERIES_FIRST, b)),
                X_RANGE => c.x = Some(b),
                LEGEND_FIRST..=LEGEND_LAST => legends.push((role - LEGEND_FIRST, b)),
                TITLE_1 => c.title_cells[0] = Some(b),
                TITLE_2 => c.title_cells[1] = Some(b),
                _ => {}
            }
        }
        series.sort_by_key(|(k, _)| *k);
        c.series = series
            .into_iter()
            .map(|(k, data)| Series {
                data,
                legend: legends.iter().find(|(j, _)| *j == k).map(|(_, b)| *b),
                kind: series_types
                    .get(k as usize)
                    .map_or(SeriesType::Bar, |&t| SeriesType::from_code(t)),
            })
            .collect();
        c
    }
}

/// Where a frame record's left, top, right and bottom (u32 twips) are:
/// 48 bytes after its name (u16 length at 14, the name at 16).
pub(crate) fn frame_offset(p: &[u8]) -> Option<usize> {
    let n = u16::from_le_bytes(p.get(14..16)?.try_into().ok()?) as usize;
    let at = 16 + n + 48;
    (p.len() >= at + 16).then_some(at)
}

fn frame_edges(p: &[u8]) -> Option<[u32; 4]> {
    let at = frame_offset(p)?;
    let u = |i: usize| u32::from_le_bytes(p[at + 4 * i..at + 4 * i + 4].try_into().unwrap());
    Some([u(0), u(1), u(2), u(3)])
}

impl Chart {
    /// What it shows and where, to change it or make it again.
    pub fn spec(&self) -> ChartSpec {
        ChartSpec {
            sheet: self.sheet,
            kind: self.kind,
            x: self.x,
            series: self.series.iter().map(|s| (s.data, s.legend)).collect(),
            title: self.title.clone(),
            x_axis_title: self.x_axis_title.clone(),
            y_axis_title: self.y_axis_title.clone(),
            frame: self.frame.unwrap_or([0, 0, 5760, 3600]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Embedded;

    /// A 0x0A chart range record as 1-2-3 9.8 writes it.
    fn range(role: u8, a: (u16, u8), b: (u16, u8)) -> Vec<u8> {
        let mut p = vec![0, 0, 0x19, 0x02, 0x47, role, 0, 3, 0xC4, 0x32, 0xE8, 0x01];
        p.extend([0x1F, 0, 0, 0, 8, 0]);
        p.extend(a.0.to_le_bytes());
        p.extend([0, a.1]);
        p.extend(b.0.to_le_bytes());
        p.extend([0, b.1]);
        p
    }

    fn rec(op: u16, p: &[u8]) -> Vec<u8> {
        let mut v = op.to_le_bytes().to_vec();
        v.extend((p.len() as u16).to_le_bytes());
        v.extend(p);
        v
    }

    fn text(idx: u16, t: &str) -> Vec<u8> {
        let mut p = idx.to_be_bytes().to_vec();
        for u in t.encode_utf16().chain([0]) {
            p.extend(u.to_le_bytes());
        }
        rec(0x12, &p)
    }

    #[test]
    fn a_mixed_chart_and_a_pie_chart() {
        // Chart 1: two series in rows 2-3, X in row 1, legends in A.
        let chart_ranges = vec![
            range(0x39, (1, 1), (1, 4)),
            range(0x3A, (2, 1), (2, 4)),
            range(0x3F, (0, 1), (0, 4)),
            range(0x46, (1, 0), (1, 0)),
            range(0x47, (2, 0), (2, 0)),
            range(0x52, (0, 0), (0, 0)),
            range(0x5B, (0, 0), (2, 4)),
            // Chart 2: one series.
            range(0x39, (1, 1), (1, 4)),
            range(0x5B, (0, 0), (1, 4)),
            // Another feature's range: not a chart's.
            [
                &range(0x30, (5, 0), (9, 0))[..4],
                &[0x53],
                &range(0x30, (5, 0), (9, 0))[5..],
            ]
            .concat(),
        ];
        let mut wb = Workbook {
            chart_ranges,
            ..Default::default()
        };
        let mut t2710 = vec![0; 138];
        t2710[15] = 0x0C;
        let mut s1 = rec(0x2710, &t2710);
        s1.extend(rec(0x27E2, &[0, 2]));
        s1.extend(rec(0x27E2, &[1, 1]));
        s1.extend(text(9, "Quarter"));
        let mut t2710 = vec![0; 138];
        t2710[15] = 0x0D;
        let mut s2 = rec(0x2710, &t2710);
        s2.extend(text(12, "Sales"));
        s2.extend(text(13, "by region"));
        for s in [s1, s2] {
            wb.embedded.push(Embedded {
                kind: ".cht".into(),
                name: "Lotus Chart".into(),
                stream: s,
                stream_name: String::new(),
            });
        }
        let mut frame = vec![0u8; 134];
        frame[14] = 8;
        frame[16..24].copy_from_slice(b"Chart 1\0");
        for (i, v) in [6480u32, 240, 12960, 3840].into_iter().enumerate() {
            frame[72 + 4 * i..76 + 4 * i].copy_from_slice(&v.to_le_bytes());
        }
        wb.chart_frames = vec![frame];

        let charts = wb.charts();
        assert_eq!(charts.len(), 2);
        let c = &charts[0];
        assert_eq!(c.name, "Chart 1");
        assert_eq!(c.kind, ChartType::Mixed);
        assert_eq!(c.frame, Some([6480, 240, 12960, 3840]));
        assert_eq!(c.series.len(), 2);
        assert_eq!(c.series[0].kind, SeriesType::Bar);
        assert_eq!(c.series[1].kind, SeriesType::Line);
        assert_eq!(c.series[1].legend, Some(Block::cell(Address::new(0, 0, 2))));
        assert_eq!(
            c.x,
            Some(Block::new(Address::new(0, 1, 0), Address::new(0, 4, 0)))
        );
        assert_eq!(c.title_cells[0], Some(Block::cell(Address::new(0, 0, 0))));
        assert_eq!(c.x_axis_title.as_deref(), Some("Quarter"));
        let p = &charts[1];
        assert_eq!(p.kind, ChartType::Pie);
        assert_eq!(p.name, "Chart 2");
        assert_eq!(p.title, [Some("Sales".into()), Some("by region".into())]);
        assert_eq!(p.series.len(), 1);
        assert_eq!(p.frame, None);
    }
}
