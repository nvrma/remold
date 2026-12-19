//! CSV and TSV, read by remold itself: counting rows for the plan, turning
//! tabs into commas, and rows into JSON records.

use serde_json::{Map, Value};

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

/// A field as JSON: numbers and true/false as themselves, an empty field as
/// null, anything else as text. `007` stays text, so codes keep their zeros.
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
    let digits = t.trim_start_matches('-');
    let leading_zero = digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0.");
    if !leading_zero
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
