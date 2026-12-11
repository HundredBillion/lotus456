//! Numbers and dates spelled out in Thai (@TNUMBERSTRING, @TDOW,
//! @TDATESTRING, @TLDATESTRING) and Japanese (@NUMBERSTRING).
//!
//! The help gives no examples, so the rules are 1-2-3 9.8's own, read off
//! its results under Wine (`tools/wine/calc-probe.sh`). English 1-2-3
//! builds the Thai text in TIS-620 and saves those bytes as if they were
//! Western European characters; Lotus 456 gives the Thai text itself.

use super::Call;
use crate::date;
use crate::Value;

pub(super) fn call(c: &Call, name: &str) -> Option<Value> {
    super::mine(eval(c, name))
}

fn eval(c: &Call, name: &str) -> Value {
    match name {
        "TNUMBERSTRING" => match baht(tri!(c.num(0)).abs()) {
            Some(t) => Value::Text(t),
            None => Value::Err,
        },
        "TDOW" | "TDATESTRING" | "TLDATESTRING" => {
            // A date number only: a label is ERR here, not 0.
            let Value::Number(d) = c.value(0) else {
                return Value::Err;
            };
            if !(1.0..2958466.0).contains(&d) {
                return Value::Err;
            }
            let (Some((y, m, day)), Some(wd)) = (date::ymd(d), date::weekday(d)) else {
                return Value::Err;
            };
            let be = y + 543;
            let m = (m - 1) as usize;
            Value::Text(match name {
                "TDOW" => THAI_DAYS[wd as usize].to_string(),
                // The year's last two digits, unpadded, except that 1-2-3
                // shows a year ending in 00 as "00" (2501 is "1").
                "TDATESTRING" => match be % 100 {
                    0 => format!("{day} {} 00", THAI_MONTHS_SHORT[m]),
                    yy => format!("{day} {} {yy}", THAI_MONTHS_SHORT[m]),
                },
                _ => format!("{day} {} {be}", THAI_MONTHS[m]),
            })
        }
        "NUMBERSTRING" => {
            let n = tri!(c.num(0));
            let kind = tri!(c.num(1)).trunc();
            // Taken to 15 significant digits first, as for @TNUMBERSTRING
            // (1234567890123456 is spelled ...460), then rounded half up.
            // 1-2-3 9.8 itself crashes on a negative number.
            let n: f64 = format!("{n:.14e}").parse().unwrap_or(n);
            let n = (n.abs() + 0.5).floor().copysign(n);
            if !(0.0..1e16).contains(&n) || !(1.0..=4.0).contains(&kind) {
                return Value::Err;
            }
            Value::Text(kanji(n as u64, kind as u8))
        }
        _ => super::NOT_MINE,
    }
}

const THAI_DIGITS: [&str; 10] = [
    "ศูนย์",
    "หนึ่ง",
    "สอง",
    "สาม",
    "สี่",
    "ห้า",
    "หก",
    "เจ็ด",
    "แปด",
    "เก้า",
];
/// Monday first, as `date::weekday` counts.
const THAI_DAYS: [&str; 7] = ["จันทร์", "อังคาร", "พุธ", "พฤหัสบดี", "ศุกร์", "เสาร์", "อาทิตย์"];
const THAI_MONTHS: [&str; 12] = [
    "มกราคม",
    "กุมภาพันธ์",
    "มีนาคม",
    "เมษายน",
    "พฤษภาคม",
    "มิถุนายน",
    "กรกฎาคม",
    "สิงหาคม",
    "กันยายน",
    "ตุลาคม",
    "พฤศจิกายน",
    "ธันวาคม",
];
const THAI_MONTHS_SHORT: [&str; 12] = [
    "ม.ค.",
    "ก.พ.",
    "มี.ค.",
    "เม.ย.",
    "พ.ค.",
    "มิ.ย.",
    "ก.ค.",
    "ส.ค.",
    "ก.ย.",
    "ต.ค.",
    "พ.ย.",
    "ธ.ค.",
];

/// An amount in baht and satang: "หนึ่งร้อยบาทถ้วน" (100 baht exactly),
/// "ศูนย์บาทยี่สิบห้าสตางค์" (25 satang). The amount is first taken to 15
/// significant digits, then rounded half up to whole satang, so 1.005 is
/// one baht one satang although the stored double is just below it.
fn baht(x: f64) -> Option<String> {
    let s = format!("{x:.14e}");
    let (mantissa, exp) = s.split_once('e')?;
    let digits: u128 = mantissa.replace('.', "").parse().ok()?;
    let shift = exp.parse::<i32>().ok()? - 12;
    let satang = if shift >= 0 {
        digits.checked_mul(10u128.checked_pow(shift as u32)?)?
    } else if shift < -20 {
        0
    } else {
        let p = 10u128.pow((-shift) as u32);
        (digits + p / 2) / p
    };
    let (b, s) = (satang / 100, satang % 100);
    let mut out = if b == 0 {
        THAI_DIGITS[0].to_string()
    } else {
        thai(b)
    };
    out.push_str("บาท");
    if s == 0 {
        out.push_str("ถ้วน");
    } else {
        out.push_str(&thai(s));
        out.push_str("สตางค์");
    }
    Some(out)
}

/// A whole number above 0 in Thai words, millions (ล้าน) repeating.
fn thai(n: u128) -> String {
    const PLACES: [&str; 6] = ["", "สิบ", "ร้อย", "พัน", "หมื่น", "แสน"];
    let mut out = String::new();
    if n >= 1_000_000 {
        out.push_str(&thai(n / 1_000_000));
        out.push_str("ล้าน");
    }
    let low = (n % 1_000_000) as usize;
    let tens = low / 10 % 10;
    for p in (0..6).rev() {
        let d = low / 10usize.pow(p as u32) % 10;
        match (p, d) {
            (_, 0) => {}
            (1, 1) => out.push_str("สิบ"),
            (1, 2) => out.push_str("ยี่สิบ"),
            // 11, 21, 111: เอ็ด; but 101 and 1,000,001 end in หนึ่ง.
            (0, 1) if tens != 0 => out.push_str("เอ็ด"),
            _ => {
                out.push_str(THAI_DIGITS[d]);
                out.push_str(PLACES[p]);
            }
        }
    }
    out
}

/// @NUMBERSTRING's kinds: 1 everyday kanji (百二十三), 2 the formal
/// kanji used on cheques (百弐拾参), 3 and 4 digit by digit (一二三).
fn kanji(n: u64, kind: u8) -> String {
    let digits: [char; 10] = if kind == 2 {
        ['零', '壱', '弐', '参', '四', '五', '六', '七', '八', '九']
    } else {
        ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九']
    };
    if kind >= 3 {
        return n
            .to_string()
            .bytes()
            .map(|b| {
                ['〇', '一', '二', '三', '四', '五', '六', '七', '八', '九'][(b - b'0') as usize]
            })
            .collect();
    }
    if n == 0 {
        return digits[0].to_string();
    }
    let ten = if kind == 2 { '拾' } else { '十' };
    let mut out = String::new();
    for (g, big) in ["兆", "億", "万", ""].iter().enumerate() {
        let group = (n / 10u64.pow(4 * (3 - g as u32)) % 10_000) as usize;
        if group == 0 {
            continue;
        }
        let [th, h, t, u] = [group / 1000, group / 100 % 10, group / 10 % 10, group % 10];
        // 千 keeps its 一 (一千, 壱千); 百 and 十 drop it (百, 十).
        if th > 0 {
            out.push(digits[th]);
            out.push('千');
        }
        for (d, unit) in [(h, '百'), (t, ten)] {
            if d > 1 {
                out.push(digits[d]);
            }
            if d > 0 {
                out.push(unit);
            }
        }
        if u > 0 {
            out.push(digits[u]);
        }
        out.push_str(big);
    }
    out
}

#[cfg(test)]
mod tests {
    use crate::{Engine, Value};
    use lotus_file::{Address, Workbook};

    fn text(f: &str) -> Value {
        let wb = Workbook::default();
        Engine::new(&wb).evaluate(f, Address::new(0, 0, 0)).unwrap()
    }

    fn t(s: &str) -> Value {
        Value::Text(s.into())
    }

    /// @DATESTRING, @DATEVALUE and @TIMEVALUE under other regional
    /// settings (probes/locale: de-2digit.out, entry-dmy12.out).
    #[test]
    fn date_functions_follow_the_system() {
        use crate::intl::{scoped, DateOrder, Intl};
        assert_eq!(text("@DATESTRING(36174)"), t("01/14/99"));
        let de = Intl {
            order: DateOrder::Dmy,
            date_sep: '.',
            ..Intl::default()
        };
        scoped(de, || assert_eq!(text("@DATESTRING(36174)"), t("14.01.99")));
        let nl = Intl {
            order: DateOrder::Dmy,
            century: true,
            am: "vm".into(),
            pm: "nm".into(),
            ..Intl::default()
        };
        scoped(nl, || {
            assert_eq!(text("@DATESTRING(36161)"), t("01/01/1999"));
            assert_eq!(text("@DATEVALUE(\"14/01/1999\")"), Value::Number(36174.0));
            assert_eq!(text("@DATEVALUE(\"1/14/1999\")"), Value::Err);
            assert_eq!(text("@TIMEVALUE(\"6:00 nm\")"), Value::Number(0.75));
        });
    }

    /// Results 1-2-3 9.8 gave under Wine.
    #[test]
    fn thai_amounts() {
        for (n, want) in [
            ("0", "ศูนย์บาทถ้วน"),
            ("11", "สิบเอ็ดบาทถ้วน"),
            ("21", "ยี่สิบเอ็ดบาทถ้วน"),
            ("101", "หนึ่งร้อยหนึ่งบาทถ้วน"),
            ("1000001", "หนึ่งล้านหนึ่งบาทถ้วน"),
            ("11000000", "สิบเอ็ดล้านบาทถ้วน"),
            ("1234567", "หนึ่งล้านสองแสนสามหมื่นสี่พันห้าร้อยหกสิบเจ็ดบาทถ้วน"),
            ("1E+20", "หนึ่งร้อยล้านล้านล้านบาทถ้วน"),
            (
                "1234567890123456",
                "หนึ่งพันสองร้อยสามสิบสี่ล้านห้าแสนหกหมื่นเจ็ดพันแปดร้อยเก้าสิบล้านหนึ่งแสนสองหมื่นสามพันสี่ร้อยหกสิบบาทถ้วน",
            ),
            ("21.75", "ยี่สิบเอ็ดบาทเจ็ดสิบห้าสตางค์"),
            ("1.005", "หนึ่งบาทหนึ่งสตางค์"),
            ("1.004", "หนึ่งบาทถ้วน"),
            ("1.995", "สองบาทถ้วน"),
            ("-0.25", "ศูนย์บาทยี่สิบห้าสตางค์"),
            ("\"12\"", "ศูนย์บาทถ้วน"),
        ] {
            assert_eq!(text(&format!("@TNUMBERSTRING({n})")), t(want), "{n}");
        }
    }

    #[test]
    fn thai_dates() {
        assert_eq!(text("@TDOW(36526)"), t("เสาร์"));
        assert_eq!(text("@TDOW(1)"), t("อาทิตย์"));
        assert_eq!(text("@TDATESTRING(45000)"), t("15 มี.ค. 66"));
        assert_eq!(text("@TDATESTRING(@DATE(57;1;1))"), t("1 ม.ค. 00"));
        assert_eq!(text("@TDATESTRING(@DATE(58;1;1))"), t("1 ม.ค. 1"));
        assert_eq!(text("@TLDATESTRING(45000)"), t("15 มีนาคม 2566"));
        assert_eq!(text("@TLDATESTRING(60)"), t("29 กุมภาพันธ์ 2443"));
        assert_eq!(text("@TLDATESTRING(2958465)"), t("31 ธันวาคม 10542"));
        for d in ["0", "-1", "2958466", "\"x\""] {
            assert_eq!(text(&format!("@TDATESTRING({d})")), Value::Err, "{d}");
        }
    }

    #[test]
    fn japanese_numbers() {
        for (args, want) in [
            ("0;1", "〇"),
            ("0;2", "零"),
            ("10;1", "十"),
            ("10;2", "拾"),
            ("10;3", "一〇"),
            ("1000;1", "一千"),
            ("1000;2", "壱千"),
            ("10101;2", "壱万百壱"),
            ("12345;2", "壱万弐千参百四拾五"),
            (
                "1234567890123;1",
                "一兆二千三百四十五億六千七百八十九万百二十三",
            ),
            ("123;4", "一二三"),
            ("2.5;1", "三"),
            ("1;1.5", "一"),
            ("\"x\";1", "〇"),
        ] {
            assert_eq!(text(&format!("@NUMBERSTRING({args})")), t(want), "{args}");
        }
        for args in ["1;0", "1;5", "-1;1", "9999999999999999;1"] {
            assert_eq!(
                text(&format!("@NUMBERSTRING({args})")),
                Value::Err,
                "{args}"
            );
        }
    }
}
