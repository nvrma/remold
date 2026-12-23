//! CSV and TSV, read by remold itself: counting rows for the plan, turning
//! tabs into commas, and rows into JSON records.

use serde_json::{Map, Value};

/// Text in the encodings files really come in: UTF-8, the UTF-16 some
/// programs call "Unicode", and otherwise Windows' Western European one,
/// which is what Excel saves a plain CSV as.
pub fn decode(bytes: &[u8]) -> String {
    let utf16 = |b: &[u8], join: fn([u8; 2]) -> u16| {
        let units = b.as_chunks::<2>().0.iter().map(|p| join(*p));
        char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect()
    };
    match bytes {
        [0xef, 0xbb, 0xbf, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        [0xff, 0xfe, rest @ ..] => utf16(rest, u16::from_le_bytes),
        [0xfe, 0xff, rest @ ..] => utf16(rest, u16::from_be_bytes),
        _ => match std::str::from_utf8(bytes) {
            Ok(s) => s.to_string(),
            Err(_) => bytes.iter().map(|b| windows_1252(*b)).collect(),
        },
    }
}

fn windows_1252(b: u8) -> char {
    // 0x80 to 0x9f, where it isn't Latin-1.
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9f => HIGH[(b - 0x80) as usize],
        b => b as char,
    }
}

/// A CSV or TSV file as text, and what separates its fields. Where a comma
/// is the decimal point, spreadsheets write "CSV" with semicolons, so the
/// header row decides; Excel's own `sep=;` line wins and isn't data.
pub fn read(bytes: &[u8], format: &str) -> (String, char) {
    let text = decode(bytes);
    if let Some(rest) = text.strip_prefix("sep=") {
        let mut chars = rest.chars();
        if let Some(sep) = chars.next().filter(char::is_ascii) {
            let body = chars.as_str();
            if let Some(body) = body.strip_prefix("\r\n").or_else(|| body.strip_prefix('\n')) {
                return (body.to_string(), sep);
            }
        }
    }
    let usual = if format == "tsv" { '\t' } else { ',' };
    let (mut counts, mut quoted) = ([(usual, 0), (',', 0), (';', 0), ('\t', 0), ('|', 0)], false);
    for c in text.trim_start().chars() {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => break,
            c if !quoted => counts.iter_mut().filter(|(s, _)| *s == c).for_each(|(_, n)| *n += 1),
            _ => {}
        }
    }
    let most = counts.iter().map(|(_, n)| *n).max().unwrap_or(0);
    let sep = counts.iter().find(|(_, n)| *n == most).map(|(s, _)| *s).unwrap_or(usual);
    (text, sep)
}

/// Rows of fields, as RFC 4180 says: quotes around fields that hold the
/// separator, a quote or a line break, and `""` for a quote inside one.
pub fn parse(text: &str, sep: char) -> Vec<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut started = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            match c {
                '"' if chars.peek() == Some(&'"') => {
                    field.push('"');
                    chars.next();
                }
                '"' => quoted = false,
                c => field.push(c),
            }
            continue;
        }
        match c {
            '"' if field.is_empty() => {
                quoted = true;
                started = true;
            }
            c if c == sep => {
                row.push(std::mem::take(&mut field));
                started = true;
            }
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
                started = false;
            }
            c => {
                field.push(c);
                started = true;
            }
        }
    }
    if started || !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    // Lines with nothing on them aren't rows.
    rows.retain(|r| !(r.len() == 1 && r[0].is_empty()));
    rows
}

/// One field for a CSV file: quoted when it has to be.
fn quote(f: &str) -> String {
    if f.contains([',', '"', '\n', '\r']) || f.starts_with(' ') || f.ends_with(' ') {
        format!("\"{}\"", f.replace('"', "\"\""))
    } else {
        f.to_string()
    }
}

pub fn to_csv(rows: &[Vec<String>]) -> String {
    let mut out = String::new();
    for r in rows {
        out.push_str(&r.iter().map(|f| quote(f)).collect::<Vec<_>>().join(","));
        out.push('\n');
    }
    out
}

/// Digits that would come out different as a number: `007`, `+91 98…`
/// written together, a card number longer than a number can hold exactly,
/// and the part code `12E4`.
fn is_code(t: &str) -> bool {
    let digits = t.trim_start_matches('-');
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '.' | 'e' | 'E' | '+')) {
        return false;
    }
    let mantissa = digits.split(['e', 'E']).next().unwrap_or("");
    let long = mantissa.chars().filter(char::is_ascii_digit).collect::<String>();
    (digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0.") && !digits.starts_with("0e"))
        || (digits.starts_with('+') && long.len() >= 8)
        || long.trim_start_matches('0').len() > 15
        || (mantissa.len() < digits.len() && !mantissa.contains('.') && !digits.contains(['+', '-']))
}

/// The columns that hold codes, which a spreadsheet has to read as text or
/// it drops their zeros and rounds their last digits.
pub fn code_columns(rows: &[Vec<String>]) -> Vec<usize> {
    let width = rows.iter().map(Vec::len).max().unwrap_or(0);
    (0..width)
        .filter(|i| rows.iter().skip(1).any(|r| r.get(*i).is_some_and(|f| is_code(f.trim()) && !is_date(f.trim()))))
        .collect()
}

/// `01-02-2026` or `01.02.2026`: starts with a zero, but it's a date.
fn is_date(t: &str) -> bool {
    let parts: Vec<&str> = t.split(['-', '.']).collect();
    parts.len() == 3 && parts.iter().all(|p| (1..=4).contains(&p.len()) && p.chars().all(|c| c.is_ascii_digit()))
}

/// A field as JSON: numbers and true/false as themselves, an empty field as
/// null, anything else as text. Codes stay text, so they keep every digit.
fn value(f: &str) -> Value {
    let t = f.trim();
    if t.is_empty() {
        return Value::Null;
    }
    match t {
        "true" | "TRUE" | "True" => return Value::Bool(true),
        "false" | "FALSE" | "False" => return Value::Bool(false),
        _ => {}
    }
    if !is_code(t)
        && t.chars().all(|c| c.is_ascii_digit() || matches!(c, '-' | '.' | 'e' | 'E' | '+'))
        && let Ok(n) = t.parse::<f64>()
        && n.is_finite()
    {
        if let Ok(i) = t.parse::<i64>() {
            return Value::from(i);
        }
        if let Some(num) = serde_json::Number::from_f64(n) {
            return Value::Number(num);
        }
    }
    Value::String(f.to_string())
}

/// The first row names the fields; every other row is a record.
pub fn to_json(rows: &[Vec<String>]) -> Value {
    let Some((head, body)) = rows.split_first() else { return Value::Array(vec![]) };
    let mut names: Vec<String> = Vec::new();
    for (i, h) in head.iter().enumerate() {
        let mut n = h.trim().to_string();
        if n.is_empty() {
            n = format!("column {}", i + 1);
        }
        // Two columns with one name: the second gets a number.
        let base = n.clone();
        let mut k = 2;
        while names.contains(&n) {
            n = format!("{base} {k}");
            k += 1;
        }
        names.push(n);
    }
    let width = body.iter().map(Vec::len).max().unwrap_or(0).max(names.len());
    while names.len() < width {
        names.push(format!("column {}", names.len() + 1));
    }
    Value::Array(
        body.iter()
            .map(|r| {
                let mut m = Map::new();
                for (i, name) in names.iter().enumerate() {
                    m.insert(name.clone(), r.get(i).map(|f| value(f)).unwrap_or(Value::Null));
                }
                Value::Object(m)
            })
            .collect(),
    )
}

/// Rows and columns, for the plan: `(rows, columns)` with the header counted.
pub fn shape(text: &str, sep: char) -> (u64, u32) {
    let rows = parse(text, sep);
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    (rows.len() as u64, cols as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_fields_hold_commas_quotes_and_lines() {
        let rows = parse("name,note\n\"Lee, J\",\"said \"\"hi\"\"\"\nAsha,\"two\nlines\"\r\n\n", ',');
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[1], vec!["Lee, J", "said \"hi\""]);
        assert_eq!(rows[2], vec!["Asha", "two\nlines"]);
        assert_eq!(parse("a,,c", ','), vec![vec!["a", "", "c"]]);
    }

    #[test]
    fn tabs_become_commas_and_back_again() {
        let rows = parse("a\tb, c\n1\t2\n", '\t');
        assert_eq!(to_csv(&rows), "a,\"b, c\"\n1,2\n");
        assert_eq!(parse(&to_csv(&rows), ','), rows);
    }

    #[test]
    fn text_is_read_in_the_encoding_it_was_saved_in() {
        assert_eq!(decode("José".as_bytes()), "José");
        assert_eq!(decode(b"\xef\xbb\xbfJos\xc3\xa9"), "José", "UTF-8 with a mark");
        assert_eq!(decode(b"Jos\xe9, 5 \x80"), "José, 5 €", "Excel's CSV on Windows");
        assert_eq!(decode(b"\xff\xfeJ\0o\0\xe9\0"), "Joé", "Excel's Unicode text");
        assert_eq!(decode(b"\xfe\xff\0J\0o\0\xe9"), "Joé");
    }

    #[test]
    fn the_header_says_what_separates_fields() {
        let sep = |t: &str, f: &str| read(t.as_bytes(), f).1;
        assert_eq!(sep("name,age\nLee;x;y;z,3\n", "csv"), ',');
        assert_eq!(sep("name;amount;code\nJosé;1,5;007\n", "csv"), ';');
        assert_eq!(sep("\"a;b;c\",d\n1,2\n", "csv"), ',', "not the ones inside quotes");
        assert_eq!(sep("a\tb\n", "csv"), '\t');
        assert_eq!(sep("just one column\n1,5\n", "csv"), ',');
        assert_eq!(sep("a,b\tc\n", "tsv"), '\t', "a tie goes to what the name says");
        assert_eq!(read(b"sep=;\r\na,b;c\r\n", "csv"), ("a,b;c\r\n".into(), ';'));
    }

    #[test]
    fn codes_keep_every_digit() {
        for code in ["007", "+919876543210", "4111111111111111", "12E4", "00.5"] {
            assert_eq!(value(code), Value::String(code.into()), "{code}");
        }
        for (n, want) in [
            ("0", 0.0),
            ("-12", -12.0),
            ("0.5", 0.5),
            ("+5", 5.0),
            ("1.5e-3", 0.0015),
            ("123456789012345", 1.23456789012345e14),
        ] {
            assert_eq!(value(n).as_f64(), Some(want), "{n}");
        }
        let rows = parse("id,phone,when,n\n1,0091987,01-02-2026,3\n2,,3-4-2026,0.25\n", ',');
        assert_eq!(code_columns(&rows), vec![1], "dates and numbers are left to the spreadsheet");
    }

    #[test]
    fn records_are_named_by_the_header() {
        let rows = parse("id,name,,id,ok\n007,Asha,x,1.5,true\n2,\"Lee\"\n", ',');
        let v = to_json(&rows);
        assert_eq!(v[0]["id"], "007", "leading zeros stay text");
        assert_eq!(v[0]["column 3"], "x");
        assert_eq!(v[0]["id 2"], 1.5);
        assert_eq!(v[0]["ok"], true);
        assert_eq!(v[1]["id"], 2);
        assert_eq!(v[1]["ok"], Value::Null);
        assert_eq!(shape("a,b\n1,2\n3,4,5\n", ','), (3, 3));
    }
}
