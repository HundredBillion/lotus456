//! Statistical and counting @functions (Release 4 and later).
//!
//! Each follows the definition and examples in 1-2-3's @function help;
//! where 1-2-3 offers population and sample forms, `type` 0 (the default)
//! is the population form.

use super::{column_order, mean, Call};
use crate::eval::Arg;
use crate::Value;
use lotus_file::address::letters;
use lotus_file::Address;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        "SUMXMY2" | "SUMX2MY2" | "SUMX2PY2" => {
            let (a, b) = (tri!(c.grid(0)), tri!(c.grid(1)));
            if a.len() != b.len() {
                return Value::Err;
            }
            let mut total = 0.0;
            for (x, y) in a.iter().zip(&b) {
                // Blank cells count as 0 (help, @SUMX2MY2).
                let (x, y) = (tri!(x.as_number()), tri!(y.as_number()));
                total += match name {
                    "SUMXMY2" => (x - y).powi(2),
                    "SUMX2MY2" => x * x - y * y,
                    _ => x * x + y * y,
                };
            }
            Value::number(total)
        }
        // @NSUM(offset;n;list): list[offset] + list[offset+n] + ...
        "NSUM" => {
            let (off, step) = (tri!(c.int(0)), tri!(c.int(1)));
            if off < 0 || step < 1 {
                return Value::Err;
            }
            let mut items = Vec::new();
            for i in 2..c.n() {
                match c.arg(i) {
                    Arg::Value(v) => items.push(v),
                    Arg::Ref(r) => items.extend(c.eng.cells_in_column_order(r)),
                }
            }
            let mut total = 0.0;
            // Errors in skipped cells are ignored (help).
            for v in items.iter().skip(off as usize).step_by(step as usize) {
                total += tri!(v.as_number());
            }
            Value::number(total)
        }
        // @WEIGHTAVG(data;weights;[type]): divide by the sum of the weights
        // (0) or the number of values (1).
        "WEIGHTAVG" => {
            let (d, w) = (tri!(c.grid(0)), tri!(c.grid(1)));
            if d.len() != w.len() {
                return Value::Err;
            }
            let ty = tri!(c.num_or(2, 0.0));
            let (mut sum, mut wsum) = (0.0, 0.0);
            for (x, y) in d.iter().zip(&w) {
                let (x, y) = (tri!(x.as_number()), tri!(y.as_number()));
                sum += x * y;
                wsum += y;
            }
            let div = if ty == 1.0 { d.len() as f64 } else { wsum };
            if div == 0.0 {
                Value::Err
            } else {
                Value::number(sum / div)
            }
        }
        // @MODE: the most frequent value; ERR when nothing repeats.
        "MODE" => {
            let v = tri!(c.list_from(0, false));
            let mut frequencies = std::collections::HashMap::new();
            let mut highest = 1;
            let mut first = usize::MAX;
            for (i, &x) in v.iter().enumerate() {
                if x.is_nan() {
                    continue;
                }
                let key = if x == 0.0 { 0 } else { x.to_bits() };
                let (count, index) = frequencies.entry(key).or_insert((0usize, i));
                *count += 1;
                if *count > highest || (*count == highest && *count > 1 && *index < first) {
                    highest = *count;
                    first = *index;
                }
            }
            v.get(first).copied().map_or(Value::Err, Value::Number)
        }
        // @LARGE returns ERR and @SMALL NA when n is too large (help).
        "LARGE" | "SMALL" => {
            let mut v = tri!(c.range_numbers(0, false));
            let n = tri!(c.int(1));
            v.sort_by(|a, b| a.total_cmp(b));
            if name == "LARGE" {
                v.reverse();
            }
            match v.get((n - 1).max(0) as usize) {
                Some(&x) if n >= 1 => Value::Number(x),
                _ if name == "LARGE" => Value::Err,
                _ => Value::Na,
            }
        }
        // @RANK(item;range;[order]): 0 descending (default), 1 ascending;
        // equal values share a rank.
        "RANK" => {
            let item = tri!(c.num(0));
            let v = tri!(c.range_numbers(1, false));
            if !v.contains(&item) {
                return Value::Err;
            }
            let asc = tri!(c.num_or(2, 0.0)) != 0.0;
            let before = v
                .iter()
                .filter(|&&x| if asc { x < item } else { x > item })
                .count();
            Value::Number(before as f64 + 1.0)
        }
        // @PRANK(x;range;[places]): the share of values below x, over n - 1,
        // interpolated when x is not in range; rounded to `places` (2).
        "PRANK" => {
            let x = tri!(c.num(0));
            let mut v = tri!(c.range_numbers(1, false));
            let places = tri!(c.num_or(2, 2.0)) as i32;
            v.sort_by(|a, b| a.total_cmp(b));
            let n = v.len();
            if n < 2 || x < v[0] || x > v[n - 1] {
                return Value::Err;
            }
            let rank = match v.iter().position(|&y| y >= x) {
                Some(i) if v[i] == x => i as f64,
                Some(i) => (i - 1) as f64 + (x - v[i - 1]) / (v[i] - v[i - 1]),
                None => return Value::Err,
            };
            let p = rank / (n - 1) as f64;
            let f = 10f64.powi(places);
            Value::number((p * f).round() / f)
        }
        // @PERCENTILE: labels count as 0, blanks are ignored.
        "PERCENTILE" => {
            let x = tri!(c.num(0));
            let v = tri!(c.range_numbers(1, true));
            percentile(v, x)
        }
        // @QUARTILE / @DECILE: blanks and labels count as 0 (help).
        "QUARTILE" | "DECILE" => {
            let tile = tri!(c.num(0));
            let parts = if name == "QUARTILE" { 4.0 } else { 10.0 };
            if tile < 0.0 || tile > parts || tile.fract() != 0.0 {
                return Value::Err;
            }
            let mut v = Vec::new();
            for x in tri!(c.grid(1)) {
                v.push(tri!(x.as_number()));
            }
            percentile(v, tile / parts)
        }
        // @TRIMMEAN(list;percent): drop percent of the values, half from
        // each end, rounded down to an even count.
        "TRIMMEAN" => {
            let pct = tri!(c.num(c.n() - 1));
            let mut v = {
                let all = tri!(c.list_from(0, false));
                let tail = tri!(c.list_from(c.n() - 1, false)).len();
                all[..all.len() - tail].to_vec()
            };
            if !(0.0..1.0).contains(&pct) || v.is_empty() {
                return Value::Err;
            }
            v.sort_by(|a, b| a.total_cmp(b));
            let cut = ((v.len() as f64 * pct) / 2.0).floor() as usize;
            Value::number(mean(&v[cut..v.len() - cut]))
        }
        // Standard error of the mean: sample standard deviation / sqrt(n).
        "SEMEAN" => {
            let v = tri!(c.range_numbers(0, false));
            if v.len() < 2 {
                return Value::Err;
            }
            Value::number((super::variance(&v, true) / v.len() as f64).sqrt())
        }
        "KURTOSIS" | "SKEWNESS" => {
            let v = tri!(c.range_numbers(0, false));
            let sample = tri!(c.num_or(1, 0.0)) != 0.0;
            let n = v.len() as f64;
            let m = mean(&v);
            let moment = |k: i32| v.iter().map(|x| (x - m).powi(k)).sum::<f64>() / n;
            let (m2, m3, m4) = (moment(2), moment(3), moment(4));
            if name == "KURTOSIS" {
                if v.len() < 4 || m2 == 0.0 {
                    return Value::Err;
                }
                if sample {
                    let s2 = m2 * n / (n - 1.0);
                    let sum4: f64 = v.iter().map(|x| ((x - m) / s2.sqrt()).powi(4)).sum();
                    Value::number(
                        n * (n + 1.0) / ((n - 1.0) * (n - 2.0) * (n - 3.0)) * sum4
                            - 3.0 * (n - 1.0).powi(2) / ((n - 2.0) * (n - 3.0)),
                    )
                } else {
                    Value::number(m4 / (m2 * m2) - 3.0)
                }
            } else {
                if v.len() < 3 || m2 == 0.0 {
                    return Value::Err;
                }
                let g = m3 / m2.powf(1.5);
                if sample {
                    Value::number(g * (n * (n - 1.0)).sqrt() / (n - 2.0))
                } else {
                    Value::number(g)
                }
            }
        }
        "COV" | "CORREL" | "RSQ" | "STEYX" => {
            // @RSQ and @STEYX take (y-range; x-range).
            let p = tri!(c.pairs(0, 1));
            let n = p.len() as f64;
            if p.is_empty() {
                return Value::Err;
            }
            let (mx, my) = (
                p.iter().map(|q| q.0).sum::<f64>() / n,
                p.iter().map(|q| q.1).sum::<f64>() / n,
            );
            let sxy: f64 = p.iter().map(|(x, y)| (x - mx) * (y - my)).sum();
            let sxx: f64 = p.iter().map(|(x, _)| (x - mx).powi(2)).sum();
            let syy: f64 = p.iter().map(|(_, y)| (y - my).powi(2)).sum();
            match name {
                "COV" => {
                    let sample = tri!(c.num_or(2, 0.0)) != 0.0;
                    let d = if sample { n - 1.0 } else { n };
                    if d <= 0.0 {
                        Value::Err
                    } else {
                        Value::number(sxy / d)
                    }
                }
                "CORREL" => ratio(sxy, (sxx * syy).sqrt()),
                "RSQ" => ratio(sxy * sxy, sxx * syy),
                _ => {
                    if n < 3.0 || syy == 0.0 {
                        return Value::Err;
                    }
                    // y is the first range here: roles of sxx and syy swap.
                    Value::number(((sxx - sxy * sxy / syy) / (n - 2.0)).sqrt())
                }
            }
        }
        // @FORECAST(x;y-range;x-range): the least-squares line through the pairs.
        "FORECAST" => {
            let x = tri!(c.num(0));
            let (ys, xs) = (tri!(c.grid(1)), tri!(c.grid(2)));
            if ys.len() != xs.len() || ys.is_empty() {
                return Value::Err;
            }
            let mut p = Vec::new();
            for (y, xv) in ys.iter().zip(&xs) {
                match (y, xv) {
                    (Value::Number(y), Value::Number(xv)) => p.push((*xv, *y)),
                    _ => return Value::Err,
                }
            }
            let n = p.len() as f64;
            let mx = p.iter().map(|q| q.0).sum::<f64>() / n;
            let my = p.iter().map(|q| q.1).sum::<f64>() / n;
            let sxy: f64 = p.iter().map(|(a, b)| (a - mx) * (b - my)).sum();
            let sxx: f64 = p.iter().map(|(a, _)| (a - mx).powi(2)).sum();
            if sxx == 0.0 {
                return Value::Err;
            }
            let b = sxy / sxx;
            Value::number(my + b * (x - mx))
        }
        // Blank: empty, or a label that is only a prefix or spaces.
        "COUNTBLANK" => {
            let mut n = 0;
            for v in tri!(c.grid(0)) {
                let blank = match &v {
                    Value::Blank => true,
                    Value::Text(t) => t.trim().is_empty(),
                    _ => false,
                };
                n += usize::from(blank);
            }
            Value::Number(n as f64)
        }
        "COUNTIF" | "SUMIF" => {
            let cells = tri!(c.grid(0));
            let crit = Criterion::parse(&tri!(criterion_text(&c.value(1))));
            let sums = if name == "SUMIF" && c.n() > 2 {
                let s = tri!(c.grid(2));
                if s.len() != cells.len() {
                    return Value::Err;
                }
                s
            } else {
                cells.clone()
            };
            let (mut count, mut total) = (0.0, 0.0);
            for (v, s) in cells.iter().zip(&sums) {
                if crit.matches(v) {
                    count += 1.0;
                    if let Value::Number(n) = s {
                        total += n;
                    }
                }
            }
            Value::Number(if name == "COUNTIF" { count } else { total })
        }
        // @ISBETWEEN(value;bound1;bound2;[inclusion]): 0 both ends included,
        // 1 the larger excluded, 2 the smaller excluded, 3 both excluded.
        "ISBETWEEN" => {
            let (v, a, b) = (c.value(0), c.value(1), c.value(2));
            let inc = tri!(c.num_or(3, 0.0)) as i64;
            let kind = |x: &Value| matches!(x, Value::Text(_));
            if kind(&a) != kind(&b) {
                return Value::Err;
            }
            if kind(&v) != kind(&a) {
                return Value::Number(0.0);
            }
            let (lo, hi) = match tri!(super::compare(&a, &b)) {
                std::cmp::Ordering::Greater => (b, a),
                _ => (a, b),
            };
            let above = tri!(super::compare(&v, &lo));
            let below = tri!(super::compare(&v, &hi));
            let low_ok = if inc == 2 || inc == 3 {
                above.is_gt()
            } else {
                above.is_ge()
            };
            let high_ok = if inc == 1 || inc == 3 {
                below.is_lt()
            } else {
                below.is_le()
            };
            Value::bool(low_ok && high_ok)
        }
        // @MATCH(contents;range;[type]): 0 exact (wildcards for text),
        // 1 largest <= contents (default), 2 smallest >= contents. 0-based.
        "MATCH" => {
            let want = c.value(0);
            let ty = tri!(c.num_or(2, 1.0)) as i64;
            let cells = tri!(c.grid(1));
            match ty {
                0 => {
                    let crit = match &want {
                        Value::Text(t) => Criterion::parse(&format!("={t}")),
                        other => Criterion::Compare(Op::Eq, other.clone()),
                    };
                    match cells.iter().position(|v| crit.matches(v)) {
                        Some(i) => Value::Number(i as f64),
                        None => Value::Err,
                    }
                }
                1 | 2 => {
                    let mut found = None;
                    for (i, v) in cells.iter().enumerate() {
                        if matches!(v, Value::Blank) {
                            continue;
                        }
                        let ord = tri!(super::compare(v, &want));
                        let ok = if ty == 1 { ord.is_le() } else { ord.is_ge() };
                        if ok {
                            found = Some(i);
                        } else {
                            break;
                        }
                    }
                    found.map(|i| Value::Number(i as f64)).unwrap_or(Value::Err)
                }
                _ => Value::Err,
            }
        }
        // @XINDEX(range;column-heading;row-heading;[sheet-heading]).
        "XINDEX" => {
            let r = tri!(c.range(0));
            let (ch, rh) = (c.value(1), c.value(2));
            let same = |a: &Value, b: &Value| super::compare(a, b).is_ok_and(|o| o.is_eq());
            let col = (r.start.col..=r.end.col).find(|&col| {
                same(
                    &c.eng.value(Address::new(r.start.sheet, col, r.start.row)),
                    &ch,
                )
            });
            let row = (r.start.row..=r.end.row).find(|&row| {
                same(
                    &c.eng.value(Address::new(r.start.sheet, r.start.col, row)),
                    &rh,
                )
            });
            let sheet = if c.n() > 3 {
                let sh = c.value(3);
                (r.start.sheet..=r.end.sheet)
                    .find(|&s| same(&c.eng.value(Address::new(s, r.start.col, r.start.row)), &sh))
            } else {
                Some(r.start.sheet)
            };
            match (col, row, sheet) {
                (Some(col), Some(row), Some(s)) => c.eng.value(Address::new(s, col, row)),
                _ => Value::Err,
            }
        }
        "MAXLOOKUP" | "MINLOOKUP" => {
            let mut best: Option<(f64, Address)> = None;
            for i in 0..c.n() {
                let r = tri!(c.range(i));
                for at in column_order(r) {
                    if let Value::Number(n) = c.eng.value(at) {
                        let better = match best {
                            None => true,
                            Some((b, _)) if name == "MAXLOOKUP" => n > b,
                            Some((b, _)) => n < b,
                        };
                        if better {
                            best = Some((n, at));
                        }
                    }
                }
            }
            match best {
                Some((_, at)) => Value::Text(format!(
                    "{}${}:${}${}",
                    c.eng.file_prefix(),
                    letters(at.sheet),
                    letters(at.col),
                    at.row as u32 + 1
                )),
                None => Value::Na,
            }
        }
        // Column, row and sheet numbers of a range's first cell, from 1.
        "COLUMN" => Value::Number(tri!(c.range(0)).start.col as f64 + 1.0),
        "ROW" => Value::Number(tri!(c.range(0)).start.row as f64 + 1.0),
        "SHEET" => Value::Number(tri!(c.range(0)).start.sheet as f64 + 1.0),
        _ => super::NOT_MINE,
    }
}

fn ratio(a: f64, b: f64) -> Value {
    if b == 0.0 {
        Value::Err
    } else {
        Value::number(a / b)
    }
}

/// The sample percentile with linear interpolation between ranks:
/// position x * (n - 1) in the sorted values.
fn percentile(mut v: Vec<f64>, x: f64) -> Value {
    if v.is_empty() || !(0.0..=1.0).contains(&x) {
        return Value::Err;
    }
    v.sort_by(|a, b| a.total_cmp(b));
    let pos = x * (v.len() - 1) as f64;
    let (i, f) = (pos.floor() as usize, pos.fract());
    let hi = v.get(i + 1).copied().unwrap_or(v[i]);
    Value::number(v[i] + f * (hi - v[i]))
}

fn criterion_text(v: &Value) -> Result<String, Value> {
    match v {
        Value::Text(t) => Ok(t.clone()),
        Value::Number(n) => Ok(format!("={n}")),
        Value::Blank => Ok("=".into()),
        other => Err(other.clone()),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Op {
    Eq,
    Ne,
    Lt,
    Gt,
    Le,
    Ge,
}

/// A @COUNTIF / @SUMIF / @MATCH condition: an operator and a number or
/// text, which may contain the wildcards ? and * (~ escapes them).
#[derive(Debug, Clone)]
pub(crate) enum Criterion {
    Compare(Op, Value),
    Pattern { negate: bool, pattern: Vec<PatTok> },
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PatTok {
    Char(char),
    One,
    Any,
}

impl Criterion {
    pub(crate) fn parse(s: &str) -> Self {
        let (op, rest) = [
            ("<>", Op::Ne),
            ("<=", Op::Le),
            (">=", Op::Ge),
            ("=", Op::Eq),
            ("<", Op::Lt),
            (">", Op::Gt),
        ]
        .iter()
        .find_map(|(p, op)| s.strip_prefix(p).map(|r| (*op, r)))
        .unwrap_or((Op::Eq, s));
        if let Ok(n) = rest.trim().parse::<f64>() {
            return Criterion::Compare(op, Value::Number(n));
        }
        let wild = rest.contains(['*', '?']);
        if wild && matches!(op, Op::Eq | Op::Ne) {
            let mut pattern = Vec::new();
            let mut it = rest.chars();
            while let Some(ch) = it.next() {
                pattern.push(match ch {
                    '~' => PatTok::Char(it.next().unwrap_or('~')),
                    '?' => PatTok::One,
                    '*' => PatTok::Any,
                    ch => PatTok::Char(ch),
                });
            }
            return Criterion::Pattern {
                negate: op == Op::Ne,
                pattern,
            };
        }
        let text = rest.replace("~*", "*").replace("~?", "?");
        Criterion::Compare(op, Value::Text(text))
    }

    pub(crate) fn matches(&self, v: &Value) -> bool {
        // Cells that are blank or only a label prefix never match.
        let blank = match v {
            Value::Blank => true,
            Value::Text(t) => t.is_empty(),
            _ => false,
        };
        match self {
            Criterion::Pattern { negate, pattern } => {
                let hit = match v {
                    Value::Text(t) if !blank => wildcard(pattern, &t.to_lowercase()),
                    _ => false,
                };
                hit != *negate
            }
            Criterion::Compare(op, want) => {
                if blank {
                    return false;
                }
                let ord = match (v, want) {
                    // Text compared with a number counts as 0 (help).
                    (Value::Text(_), Value::Number(n)) => 0f64.partial_cmp(n),
                    (Value::Number(_), Value::Text(_)) => return *op == Op::Ne,
                    (a, b) => super::compare(a, b).ok(),
                };
                let Some(ord) = ord else { return false };
                match op {
                    Op::Eq => ord.is_eq(),
                    Op::Ne => !ord.is_eq(),
                    Op::Lt => ord.is_lt(),
                    Op::Gt => ord.is_gt(),
                    Op::Le => ord.is_le(),
                    Op::Ge => ord.is_ge(),
                }
            }
        }
    }
}

fn wildcard(p: &[PatTok], s: &str) -> bool {
    let s: Vec<char> = s.chars().collect();
    fn go(p: &[PatTok], s: &[char]) -> bool {
        match p.first() {
            None => s.is_empty(),
            Some(PatTok::Any) => (0..=s.len()).any(|k| go(&p[1..], &s[k..])),
            Some(PatTok::One) => !s.is_empty() && go(&p[1..], &s[1..]),
            Some(PatTok::Char(c)) => {
                !s.is_empty() && c.to_lowercase().eq(s[0].to_lowercase()) && go(&p[1..], &s[1..])
            }
        }
    }
    go(p, &s)
}
