//! The layout of a .123 file, so that saving can start from the file a
//! workbook was read from and keep everything Lotus 456 does not model.
//!
//! A .123 file is a small container of streams. The file ends with a
//! 24-byte header: the magic `a4 43 4d a5 48 64 72 d7`, 8 bytes (`01 01 01
//! 00 02 00 00 00` in every sample) and the offset and length (u32 each)
//! of a directory that says where each stream lies.
//!
//! The directory (4-byte aligned, `ff` padding before it) is `01`, a u32,
//! then entries `01 <u32> <u32> <u32 type>` (the first) or `02 <u32 key>
//! <u32 type>` (the rest), then objects `01 <u16 id> <10 bytes>`, then
//! `18` and `ff` padding. Each entry and object ends with a chain of
//! tagged values: `04`/`0d` (4 bytes) or `05`/`06` (a u32 file offset and
//! a u32 length). The chain ends with `05` or `0d`. A chain's `05`/`06`
//! values are the pieces of one stream, in order.
//!
//! The entries: the first holds the number of objects (`0d`, low u16);
//! key 4 is the directory itself and key 5 the whole file. The objects
//! form a small store: a *name* object (10 bytes `01 00 18 00 00 00 15 00
//! 00 00`) or *class* object (`01 00 17 ...`) holds a NUL-terminated
//! string such as `Chart 2` or `WCHChart`; a *value* object (`01 00 <name
//! id> 01 00 <class id> 01 00`) holds a stream under that name and class.
//!
//! The streams: the worksheet's records (BOF to EOF; the only stream that
//! starts at offset 0), one per chart (class `WCHChart`, named `Chart N`;
//! `00 02 04 00 .cht`, its name, length and records), the document
//! properties, and one span covering the whole file. 1-2-3 writes the
//! records first and puts each chart in the middle of them, wherever it
//! was when the chart was saved (between records, or inside one:
//! `budget.12m`), so the records are in pieces; the other streams and the
//! directory follow the records.
//!
//! Source: every .123 on the 1-2-3 9.8 disc and the files 1-2-3 9.8 saves
//! under Wine fit this layout.

const MAGIC: [u8; 8] = [0xa4, 0x43, 0x4d, 0xa5, 0x48, 0x64, 0x72, 0xd7];

/// Object heads of name and class objects.
const NAME_HEAD: [u8; 10] = [1, 0, 0x18, 0, 0, 0, 0x15, 0, 0, 0];
const CLASS_HEAD: [u8; 10] = [1, 0, 0x17, 0, 0, 0, 0x15, 0, 0, 0];

/// One record as it lies in the records stream.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Piece<'a> {
    pub op: u16,
    pub payload: &'a [u8],
    /// Every byte of it, header included.
    pub raw: &'a [u8],
    /// Its offset in the records stream.
    pub at: usize,
}

/// A span of the file: one piece of a stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Span {
    pub offset: usize,
    pub len: usize,
}

/// A value in a directory chain.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Value {
    /// `04`, `0c` or `0d` and its four bytes.
    Word(u8, [u8; 4]),
    /// `05` or `06`: a piece of a stream.
    Span(Span),
}

/// An entry or object of the directory: what comes before its chain, and
/// the chain.
#[derive(Debug, Clone)]
struct Node {
    head: Vec<u8>,
    values: Vec<Value>,
}

impl Node {
    fn iter_spans(&self) -> impl Iterator<Item = Span> + '_ {
        self.values.iter().filter_map(|v| match v {
            Value::Span(s) => Some(*s),
            Value::Word(..) => None,
        })
    }

    fn spans(&self) -> Vec<Span> {
        self.iter_spans().collect()
    }

    /// An object's 10 bytes after its id.
    fn object_head(&self) -> &[u8] {
        &self.head[3..]
    }

    /// A value object's name and class object ids.
    fn name_and_class(&self) -> Option<(u16, u16)> {
        let h = self.object_head();
        (h.len() == 10 && h[0..2] == [1, 0] && h[4..6] == [1, 0] && h[8..10] == [1, 0]).then(|| {
            (
                u16::from_le_bytes([h[2], h[3]]),
                u16::from_le_bytes([h[6], h[7]]),
            )
        })
    }
}

#[derive(Debug)]
pub(crate) struct Layout<'a> {
    pub bytes: &'a [u8],
    /// The directory's first five bytes (`01` and a u32).
    prefix: Vec<u8>,
    entries: Vec<Node>,
    objects: Vec<Node>,
    /// Which object (or entry, counted after the objects) holds the records.
    records_node: usize,
    /// The records stream, its pieces joined.
    pub records: Vec<u8>,
    /// The directory's offset and length.
    dir: Span,
    /// The 8 bytes after the end header's magic.
    header_mid: Vec<u8>,
}

/// A stream to add to the file on a save: its name and class (each
/// stored as a name object, shared with an existing one of the same
/// text), and its bytes.
#[derive(Debug, Clone)]
pub(crate) struct NewStream {
    pub name: String,
    pub class: String,
    pub bytes: Vec<u8>,
}

/// What a save changes in the file besides its records.
#[derive(Debug, Clone, Default)]
pub(crate) struct Changes {
    /// Streams to add.
    pub add: Vec<NewStream>,
    /// Streams to drop, by name (with their name objects).
    pub remove: Vec<String>,
    /// Where the added streams go: an offset in the new records, which
    /// the records' pieces are split at (1-2-3 keeps charts right after
    /// record 0x10C). Otherwise they go after the records.
    pub insert_at: Option<usize>,
}

fn u16_at(b: &[u8], i: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

/// The records of `b` from BOF to its first EOF.
pub(crate) fn pieces(b: &[u8]) -> Option<Vec<Piece<'_>>> {
    let mut out = Vec::new();
    let mut pos = 0;
    loop {
        let op = u16_at(b, pos)?;
        let len = u16_at(b, pos + 2)? as usize;
        let payload = b.get(pos + 4..pos + 4 + len)?;
        out.push(Piece {
            op,
            payload,
            raw: &b[pos..pos + 4 + len],
            at: pos,
        });
        pos += 4 + len;
        if op == 0x01 {
            return Some(out);
        }
    }
}

/// Read the chain at `i`; returns it and where it ends.
fn chain(b: &[u8], mut i: usize) -> Option<(Vec<Value>, usize)> {
    let mut values = Vec::new();
    loop {
        let tag = *b.get(i)?;
        i += 1;
        match tag {
            0x05 | 0x06 => {
                values.push(Value::Span(Span {
                    offset: u32_at(b, i)?,
                    len: u32_at(b, i + 4)?,
                }));
                i += 8;
            }
            0x04 | 0x0c | 0x0d => {
                values.push(Value::Word(tag, b.get(i..i + 4)?.try_into().ok()?));
                i += 4;
            }
            _ => return None,
        }
        if matches!(tag, 0x05 | 0x0d) {
            return Some((values, i));
        }
    }
}

fn write_chain(values: &[Value], out: &mut Vec<u8>) {
    let n = values.len();
    for (k, v) in values.iter().enumerate() {
        match v {
            Value::Word(tag, w) => {
                out.push(*tag);
                out.extend_from_slice(w);
            }
            Value::Span(s) => {
                out.push(if k + 1 == n { 0x05 } else { 0x06 });
                out.extend_from_slice(&(s.offset as u32).to_le_bytes());
                out.extend_from_slice(&(s.len as u32).to_le_bytes());
            }
        }
    }
}

impl<'a> Layout<'a> {
    /// The layout of `b`, or None when it does not fit what is known.
    pub fn of(b: &'a [u8]) -> Option<Self> {
        let h = b.len().checked_sub(24)?;
        if b[h..h + 8] != MAGIC {
            return None;
        }
        let dir = Span {
            offset: u32_at(b, h + 16)?,
            len: u32_at(b, h + 20)?,
        };
        let end = dir.offset.checked_add(dir.len)?;
        if end > h {
            return None;
        }
        let mut i = dir.offset;
        while b.get(i) == Some(&0xff) {
            i += 1;
        }
        if b.get(i) != Some(&0x01) {
            return None;
        }
        let prefix = b.get(i..i + 5)?.to_vec();
        i += 5;
        let node = |i: usize, head: usize| -> Option<(Node, usize)> {
            let (values, after) = chain(b, i + head)?;
            let head = b.get(i..i + head)?.to_vec();
            Some((Node { head, values }, after))
        };
        // The first entry has one more u32 than the others.
        let mut entries = Vec::new();
        let (n, after) = node(i, 8)?;
        entries.push(n);
        i = after;
        while b.get(i) == Some(&0x02) {
            let (n, after) = node(i, 9)?;
            entries.push(n);
            i = after;
        }
        let mut objects = Vec::new();
        while b.get(i) == Some(&0x01) {
            let (n, after) = node(i, 13)?;
            objects.push(n);
            i = after;
        }
        if b.get(i) != Some(&0x18) || i >= end || b[i + 1..end].iter().any(|&x| x != 0xff) {
            return None;
        }
        // Objects are numbered in order.
        if objects
            .iter()
            .enumerate()
            .any(|(k, o)| u16_at(&o.head, 1) != Some(k as u16))
        {
            return None;
        }
        let whole = |s: &Span| s.offset == 0 && s.len == b.len();
        let all: Vec<&Node> = objects.iter().chain(&entries).collect();
        for s in all.iter().flat_map(|n| n.spans()) {
            if s.offset.checked_add(s.len)? > b.len() {
                return None;
            }
        }
        let mut starts_at_0 = all.iter().enumerate().filter(|(_, n)| {
            let s = n.spans();
            !s.is_empty() && s[0].offset == 0 && !whole(&s[0])
        });
        let (records_node, _) = starts_at_0.next()?;
        if starts_at_0.next().is_some() {
            return None;
        }
        // The records' pieces come in file order; every other span lies
        // in one of the gaps between them or after them.
        let segs = all[records_node].spans();
        if segs
            .windows(2)
            .any(|w| w[0].offset + w[0].len > w[1].offset)
        {
            return None;
        }
        for (k, n) in all.iter().enumerate() {
            for s in n.spans() {
                if k == records_node || whole(&s) {
                    continue;
                }
                let overlaps = segs
                    .iter()
                    .any(|g| s.offset < g.offset + g.len && s.offset + s.len.max(1) > g.offset);
                if overlaps {
                    return None;
                }
            }
        }
        let last = segs.last()?;
        if dir.offset < last.offset + last.len {
            return None;
        }
        let mut records = Vec::new();
        for g in &segs {
            records.extend_from_slice(&b[g.offset..g.offset + g.len]);
        }
        Some(Layout {
            bytes: b,
            prefix,
            entries,
            objects,
            records_node,
            records,
            dir,
            header_mid: b[h + 8..h + 16].to_vec(),
        })
    }

    fn node(&self, k: usize) -> &Node {
        if k < self.objects.len() {
            &self.objects[k]
        } else {
            &self.entries[k - self.objects.len()]
        }
    }

    fn segments(&self) -> Vec<Span> {
        self.node(self.records_node).spans()
    }

    fn read_stream(&self, node: &Node, remaining: &mut usize) -> Option<Vec<u8>> {
        let before = *remaining;
        for span in node.iter_spans() {
            *remaining = remaining.checked_sub(span.len)?;
        }
        let mut bytes = Vec::with_capacity(before - *remaining);
        for span in node.iter_spans() {
            bytes.extend_from_slice(&self.bytes[span.offset..span.offset + span.len]);
        }
        Some(bytes)
    }

    /// A name or class object's text.
    fn text(&self, id: u16) -> Option<String> {
        let n = self.objects.get(id as usize)?;
        if n.object_head() != NAME_HEAD && n.object_head() != CLASS_HEAD {
            return None;
        }
        let s = self.read_stream(n, &mut self.bytes.len())?;
        let s = s.strip_suffix(&[0]).unwrap_or(&s);
        Some(String::from_utf8_lossy(s).into_owned())
    }

    /// Visit matching streams in file order. Charge each materialization
    /// against the input size, including repeated references to shared text.
    pub fn visit_streams(
        &self,
        class: &str,
        visit: impl FnMut(String, Vec<u8>),
    ) -> Result<(), crate::ReadError> {
        self.visit_with_budget(class, self.bytes.len(), visit)
    }

    fn visit_with_budget(
        &self,
        class: &str,
        mut remaining: usize,
        mut visit: impl FnMut(String, Vec<u8>),
    ) -> Result<(), crate::ReadError> {
        let mut read_stream = |node: &Node| {
            self.read_stream(node, &mut remaining)
                .ok_or(crate::ReadError::StreamBudget)
        };
        let mut classes = std::collections::HashMap::new();
        let mut found = Vec::new();
        for (k, node) in self.objects.iter().enumerate() {
            if k == self.records_node {
                continue;
            }
            let Some((name, cls)) = node.name_and_class() else {
                continue;
            };
            let Some(class_node) = self.objects.get(cls as usize) else {
                continue;
            };
            let Some(name_node) = self.objects.get(name as usize) else {
                continue;
            };
            let is_text = |n: &Node| n.object_head() == NAME_HEAD || n.object_head() == CLASS_HEAD;
            if !is_text(class_node) || !is_text(name_node) {
                continue;
            }
            let matches = match classes.entry(cls) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let bytes = read_stream(class_node)?;
                    *e.insert(bytes.strip_suffix(&[0]).unwrap_or(&bytes) == class.as_bytes())
                }
            };
            if matches {
                if let Some(first) = node.iter_spans().next() {
                    found.push((first.offset, name_node, node));
                }
            }
        }
        found.sort_by_key(|(at, ..)| *at);
        for (_, name_node, node) in found {
            let name = read_stream(name_node)?;
            let name =
                String::from_utf8_lossy(name.strip_suffix(&[0]).unwrap_or(&name)).into_owned();
            visit(name, read_stream(node)?);
        }
        Ok(())
    }

    #[cfg(test)]
    fn streams_of_class(&self, class: &str) -> Vec<(String, Vec<u8>)> {
        let mut streams = Vec::new();
        self.visit_streams(class, |name, bytes| streams.push((name, bytes)))
            .unwrap();
        streams
    }

    /// The file with `records` as its records stream. `place` gives, for
    /// an offset in the old records stream where one of its pieces ends,
    /// the matching offset in `records`. Everything else in the file is
    /// kept where it was among the records, apart from what `changes`
    /// adds or removes, and the directory written to match.
    pub fn rebuild(
        &self,
        records: &[u8],
        place: impl Fn(usize) -> Option<usize>,
        changes: &Changes,
    ) -> Option<Vec<u8>> {
        let b = self.bytes;
        let segs = self.segments();
        // The objects that stay, and the streams that go.
        let mut objects: Vec<Node> = self.objects.clone();
        let mut dropped_spans: Vec<Span> = Vec::new();
        let mut gone = vec![false; objects.len()];
        for (k, n) in self.objects.iter().enumerate() {
            let Some((name, _)) = n.name_and_class() else {
                continue;
            };
            if k == self.records_node {
                continue;
            }
            if self.text(name).is_some_and(|t| changes.remove.contains(&t)) {
                gone[k] = true;
                gone[name as usize] = true;
                dropped_spans.extend(n.spans());
                dropped_spans.extend(self.objects[name as usize].spans());
            }
        }
        // A gap among the records that only a dropped stream used goes.
        let gap_dropped = |start: usize, end: usize| {
            start < end
                && dropped_spans
                    .iter()
                    .any(|s| s.offset == start && s.offset + s.len == end)
        };

        let mut out = Vec::with_capacity(b.len() + records.len());
        // (old start, old end, new start) of each run of the file kept.
        let mut kept: Vec<(usize, usize, usize)> = Vec::new();
        let mut new_segs = Vec::new();
        // Where each added stream went, when inserted among the records.
        let mut added_at: Vec<Span> = Vec::new();
        let (mut file_at, mut old_at, mut new_at) = (0usize, 0usize, 0usize);
        for (k, g) in segs.iter().enumerate() {
            if !gap_dropped(file_at, g.offset) {
                kept.push((file_at, g.offset, out.len()));
                out.extend_from_slice(&b[file_at..g.offset]);
            }
            let old_end = old_at + g.len;
            let new_end = if k + 1 == segs.len() {
                records.len()
            } else {
                place(old_end)?
            };
            if new_end < new_at || new_end > records.len() {
                return None;
            }
            // Split here for the added streams.
            if let Some(p) = changes
                .insert_at
                .filter(|&p| added_at.is_empty() && p > new_at && p <= new_end && p < records.len())
            {
                new_segs.push(Span {
                    offset: out.len(),
                    len: p - new_at,
                });
                out.extend_from_slice(&records[new_at..p]);
                for a in &changes.add {
                    added_at.push(Span {
                        offset: out.len(),
                        len: a.bytes.len(),
                    });
                    out.extend_from_slice(&a.bytes);
                }
                new_at = p;
            }
            // (A piece left empty by the split is not kept.)
            if new_end > new_at || new_segs.is_empty() || k + 1 == segs.len() {
                new_segs.push(Span {
                    offset: out.len(),
                    len: new_end - new_at,
                });
            }
            out.extend_from_slice(&records[new_at..new_end]);
            file_at = g.offset + g.len;
            (old_at, new_at) = (old_end, new_end);
        }
        // 1-2-3 keeps the streams after the records 4-byte aligned.
        while (out.len() as i64 - file_at as i64).rem_euclid(4) != 0 {
            out.push(0);
        }
        kept.push((file_at, self.dir.offset, out.len()));
        out.extend_from_slice(&b[file_at..self.dir.offset]);
        let moved = |o: usize| -> usize {
            kept.iter()
                .rev()
                .find(|&&(start, end, _)| start <= o && o <= end)
                .map_or(o, |&(start, _, new)| new + (o - start))
        };
        let whole = |s: &Span| s.offset == 0 && s.len == b.len();
        let is_dir = |s: &Span| *s == self.dir;
        let respan = |k: Option<usize>, n: &Node| -> Vec<Value> {
            if k == Some(self.records_node) {
                return new_segs.iter().map(|s| Value::Span(*s)).collect();
            }
            n.values
                .iter()
                .map(|v| match v {
                    Value::Span(s) if whole(s) || is_dir(s) => Value::Span(*s),
                    Value::Span(s) => Value::Span(Span {
                        offset: moved(s.offset),
                        len: s.len,
                    }),
                    w => w.clone(),
                })
                .collect()
        };
        for (k, n) in objects.iter_mut().enumerate() {
            n.values = respan(Some(k), &self.objects[k]);
        }
        let mut entries: Vec<Node> = self
            .entries
            .iter()
            .enumerate()
            .map(|(e, n)| Node {
                head: n.head.clone(),
                values: respan(Some(self.objects.len() + e), n),
            })
            .collect();

        // Renumber the objects that stay.
        let mut new_id = vec![0u16; objects.len()];
        let mut kept_objects = Vec::new();
        for (k, n) in objects.into_iter().enumerate() {
            if !gone[k] {
                new_id[k] = kept_objects.len() as u16;
                kept_objects.push(n);
            }
        }
        for n in &mut kept_objects {
            if let Some((name, class)) = n.name_and_class() {
                let (a, c) = (new_id[name as usize], new_id[class as usize]);
                n.head[5..7].copy_from_slice(&a.to_le_bytes());
                n.head[9..11].copy_from_slice(&c.to_le_bytes());
            }
        }
        for (k, n) in kept_objects.iter_mut().enumerate() {
            n.head[1..3].copy_from_slice(&(k as u16).to_le_bytes());
        }

        // Added streams, each with a name and a class object.
        let mut texts: Vec<(String, [u8; 10], u16)> = self
            .objects
            .iter()
            .enumerate()
            .filter(|(k, _)| !gone[*k])
            .filter_map(|(k, n)| {
                let head: [u8; 10] = n.object_head().try_into().ok()?;
                Some((self.text(k as u16)?, head, new_id[k]))
            })
            .collect();
        let base = kept_objects.len();
        // 1-2-3 lists a chart's objects after the records' (and after the
        // other charts'), before the document properties.
        let chart_class = texts
            .iter()
            .find(|(t, h, _)| t == "WCHChart" && *h == CLASS_HEAD)
            .map(|(_, _, id)| *id);
        let pos = kept_objects
            .iter()
            .rposition(|n| {
                n.name_and_class()
                    .is_some_and(|(_, c)| Some(c) == chart_class)
            })
            .or_else(|| {
                (self.records_node < self.objects.len()).then(|| new_id[self.records_node] as usize)
            })
            .map_or(base, |k| k + 1);
        let mut add_object =
            |head: [u8; 10], bytes: &[u8], placed: Option<Span>, out: &mut Vec<u8>| -> u16 {
                let id = kept_objects.len() as u16;
                let mut h = vec![1];
                h.extend_from_slice(&id.to_le_bytes());
                h.extend_from_slice(&head);
                let span = placed.unwrap_or_else(|| {
                    let s = Span {
                        offset: out.len(),
                        len: bytes.len(),
                    };
                    out.extend_from_slice(bytes);
                    s
                });
                kept_objects.push(Node {
                    head: h,
                    values: vec![Value::Span(span)],
                });
                id
            };
        for (k, add) in changes.add.iter().enumerate() {
            let mut text_id = |t: &str, head: [u8; 10], out: &mut Vec<u8>| -> u16 {
                if let Some((_, _, id)) = texts.iter().find(|(x, h, _)| x == t && *h == head) {
                    return *id;
                }
                let mut z = t.as_bytes().to_vec();
                z.push(0);
                let id = add_object(head, &z, None, out);
                texts.push((t.to_string(), head, id));
                id
            };
            let name = text_id(&add.name, NAME_HEAD, &mut out);
            let class = text_id(&add.class, CLASS_HEAD, &mut out);
            let mut head = [1, 0, 0, 0, 1, 0, 0, 0, 1, 0];
            head[2..4].copy_from_slice(&name.to_le_bytes());
            head[6..8].copy_from_slice(&class.to_le_bytes());
            add_object(head, &add.bytes, added_at.get(k).copied(), &mut out);
        }

        // Move the added objects to `pos`, renumbering.
        if pos < base && kept_objects.len() > base {
            let added = kept_objects.split_off(base);
            let n = added.len();
            let map = |i: u16| -> u16 {
                let i = i as usize;
                (if i < pos {
                    i
                } else if i < base {
                    i + n
                } else {
                    pos + (i - base)
                }) as u16
            };
            kept_objects.splice(pos..pos, added);
            for (k, node) in kept_objects.iter_mut().enumerate() {
                if let Some((name, class)) = node.name_and_class() {
                    node.head[5..7].copy_from_slice(&map(name).to_le_bytes());
                    node.head[9..11].copy_from_slice(&map(class).to_le_bytes());
                }
                node.head[1..3].copy_from_slice(&(k as u16).to_le_bytes());
            }
        }

        // The object count, in the first entry's `0d` value.
        let count = kept_objects.len() as u16;
        for v in &mut entries[0].values {
            if let Value::Word(0x0d, w) = v {
                w[..2].copy_from_slice(&count.to_le_bytes());
            }
        }

        // The directory, aligned, then the end header.
        while out.len() % 4 != 0 {
            out.push(0xff);
        }
        let dir_at = out.len();
        let mut d = self.prefix.clone();
        for n in entries.iter().chain(&kept_objects) {
            d.extend_from_slice(&n.head);
            write_chain(&n.values, &mut d);
        }
        d.push(0x18);
        while (dir_at + d.len()) % 4 != 0 {
            d.push(0xff);
        }
        let dir = Span {
            offset: dir_at,
            len: d.len(),
        };
        let file_len = dir_at + d.len() + 24;
        // The spans for the directory itself and the whole file.
        let fix = |n: &mut Node, d: &mut Vec<u8>, at: &mut usize| {
            *at += n.head.len();
            for v in &mut n.values {
                if let Value::Span(s) = v {
                    if is_dir(s) || *s == dir {
                        *s = dir;
                        d[*at + 1..*at + 5].copy_from_slice(&(dir.offset as u32).to_le_bytes());
                        d[*at + 5..*at + 9].copy_from_slice(&(dir.len as u32).to_le_bytes());
                    } else if whole(s) {
                        d[*at + 5..*at + 9].copy_from_slice(&(file_len as u32).to_le_bytes());
                    }
                }
                *at += if matches!(v, Value::Span(_)) { 9 } else { 5 };
            }
        };
        let mut at = self.prefix.len();
        for n in entries.iter_mut().chain(kept_objects.iter_mut()) {
            fix(n, &mut d, &mut at);
        }
        out.extend_from_slice(&d);
        out.extend_from_slice(&MAGIC);
        out.extend_from_slice(&self.header_mid);
        out.extend_from_slice(&(dir.offset as u32).to_le_bytes());
        out.extend_from_slice(&(dir.len as u32).to_le_bytes());
        debug_assert_eq!(out.len(), file_len);
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::skeleton_123::SHELLNEW;

    #[test]
    fn the_blank_workbook_fits() {
        let l = Layout::of(SHELLNEW).expect("layout");
        assert_eq!(l.records.len(), 2715);
        assert_eq!(&l.records[..], &SHELLNEW[..2715]);
        assert_eq!(pieces(&l.records).unwrap().last().unwrap().op, 0x01);
        assert_eq!(l.objects.len(), 8);
        assert_eq!(l.text(0).as_deref(), Some("123 Property"));
    }

    #[test]
    fn rebuilding_unchanged_gives_the_same_file() {
        let l = Layout::of(SHELLNEW).unwrap();
        let out = l.rebuild(&l.records, Some, &Changes::default()).unwrap();
        assert_eq!(out, SHELLNEW);
    }

    #[test]
    fn rebuilding_moves_every_offset() {
        let l = Layout::of(SHELLNEW).unwrap();
        // A five-byte record after the BOF (the rest padded to eight).
        let bof = pieces(&l.records).unwrap()[0].raw.len();
        let mut records = l.records.clone();
        records.splice(bof..bof, [0x77, 0x77, 1, 0, 0]);
        let out = l
            .rebuild(&records, |o| Some(o + 5), &Changes::default())
            .unwrap();
        assert_eq!(out.len(), SHELLNEW.len() + 8);
        let n = Layout::of(&out).expect("the rebuilt file parses");
        assert_eq!(n.records, records);
        for k in 0..l.objects.len() as u16 {
            assert_eq!(n.text(k), l.text(k));
        }
        assert_eq!(out[2720..2723], [0, 0, 0]);
        assert_eq!(out[2723..2733], SHELLNEW[2715..2725]);
    }

    #[test]
    fn streams_are_added_and_removed() {
        let l = Layout::of(SHELLNEW).unwrap();
        let add = |name: &str| NewStream {
            name: name.into(),
            class: "WCHChart".into(),
            bytes: format!("stream of {name}").into_bytes(),
        };
        let changes = Changes {
            add: vec![add("Chart 2"), add("Chart 3")],
            remove: Vec::new(),
            insert_at: None,
        };
        let out = l.rebuild(&l.records, Some, &changes).unwrap();
        let n = Layout::of(&out).expect("parses");
        assert_eq!(n.records, l.records);
        let charts = n.streams_of_class("WCHChart");
        assert_eq!(
            charts,
            vec![
                ("Chart 2".to_string(), b"stream of Chart 2".to_vec()),
                ("Chart 3".to_string(), b"stream of Chart 3".to_vec()),
            ]
        );
        // One class object for both.
        assert_eq!(n.objects.len(), l.objects.len() + 5);

        let changes = Changes {
            add: Vec::new(),
            remove: vec!["Chart 2".into()],
            insert_at: None,
        };
        let out = n.rebuild(&n.records, Some, &changes).unwrap();
        let m = Layout::of(&out).expect("parses");
        assert_eq!(
            m.streams_of_class("WCHChart"),
            vec![("Chart 3".to_string(), b"stream of Chart 3".to_vec())]
        );
        assert_eq!(m.objects.len(), l.objects.len() + 3);
    }

    #[test]
    fn a_stream_in_the_middle_of_the_records_stays_there() {
        // Records BOF, X, EOF, with a 6-byte stream between X and EOF.
        let mut b = Vec::new();
        b.extend([0, 0, 2, 0, 9, 9]); // BOF
        b.extend([0x22, 0, 1, 0, 7]); // X
        let records_1 = b.len();
        b.extend(*b"STREAM");
        let eof_at = b.len();
        b.extend([1, 0, 0, 0]);
        let records_end = b.len();
        let name_at = b.len();
        b.extend(*b"S\0");
        let class_at = b.len();
        b.extend(*b"C\0");
        while b.len() % 4 != 0 {
            b.push(0xff);
        }
        let dir = b.len();
        let span = |tag: u8, o: usize, l: usize| {
            let mut v = vec![tag];
            v.extend((o as u32).to_le_bytes());
            v.extend((l as u32).to_le_bytes());
            v
        };
        let mut d = vec![1, 1, 0, 0, 0, 2, 0, 0, 0, 0x13, 0, 0, 0];
        d.extend([0x0d, 4, 0, 1, 0]);
        // The records (two pieces), name, class, and the stream.
        d.extend([1, 0, 0, 1, 0, 1, 0, 1, 0, 2, 0, 1, 0]);
        d.extend(span(6, 0, records_1));
        d.extend(span(5, eof_at, records_end - eof_at));
        d.extend([1, 1, 0]);
        d.extend(NAME_HEAD);
        d.extend(span(5, name_at, 2));
        d.extend([1, 2, 0]);
        d.extend(CLASS_HEAD);
        d.extend(span(5, class_at, 2));
        d.extend([1, 3, 0, 1, 0, 1, 0, 1, 0, 2, 0, 1, 0]);
        d.extend(span(5, records_1, 6));
        d.push(0x18);
        while (dir + d.len()) % 4 != 0 {
            d.push(0xff);
        }
        b.extend(&d);
        b.extend(MAGIC);
        b.extend([1, 1, 1, 0, 2, 0, 0, 0]);
        b.extend((dir as u32).to_le_bytes());
        b.extend((d.len() as u32).to_le_bytes());

        let l = Layout::of(&b).expect("layout");
        assert_eq!(l.records.len(), records_1 + 4);
        assert_eq!(
            l.streams_of_class("C"),
            vec![("S".to_string(), b"STREAM".to_vec())]
        );
        // The class and name each occupy two bytes, and the payload six.
        let mut delivered = 0;
        assert!(matches!(
            l.visit_with_budget("C", 9, |_, _| delivered += 1),
            Err(crate::ReadError::StreamBudget)
        ));
        assert_eq!(delivered, 0);
        l.visit_with_budget("C", 10, |_, _| delivered += 1).unwrap();
        assert_eq!(delivered, 1);
        // X grows by two bytes.
        let mut records = l.records.clone();
        records.splice(6..11, [0x22, 0, 3, 0, 7, 7, 7]);
        let place = |o| Some(if o >= 11 { o + 2 } else { o });
        let out = l.rebuild(&records, place, &Changes::default()).unwrap();
        let n = Layout::of(&out).expect("the rebuilt file parses");
        assert_eq!(n.records, records);
        assert_eq!(
            n.streams_of_class("C"),
            vec![("S".to_string(), b"STREAM".to_vec())]
        );
        assert_eq!(&out[13..19], b"STREAM");
        // Dropping the stream drops its gap.
        let changes = Changes {
            add: Vec::new(),
            remove: vec!["S".into()],
            insert_at: None,
        };
        let out = l.rebuild(&records, place, &changes).unwrap();
        let n = Layout::of(&out).expect("parses");
        assert_eq!(n.records, records);
        assert!(n.streams_of_class("C").is_empty());
        assert!(!out.windows(6).any(|w| w == b"STREAM"));
    }
}
