//! Writes numbers the way a spreadsheet does, by codes such as `#,##0.00` or `yyyy/m/d`.

pub fn format(value: f64, code: &str) -> String {
    let code = code.trim();
    if code.is_empty() || code.eq_ignore_ascii_case("general") || code == "@" {
        return general(value);
    }
    // Up to three parts, for positive numbers, negative numbers and zero.
    let parts: Vec<&str> = code.split(';').collect();
    let (code, value) = match parts.as_slice() {
        [_, _, zero, ..] if value == 0.0 && !zero.is_empty() => (*zero, value),
        [_, negative, ..] if value < 0.0 && !negative.is_empty() => (*negative, -value),
        [first, ..] => (*first, value),
        [] => (code, value),
    };
    let pieces = pieces(code);
    let plain: String = pieces.iter().filter(|p| !p.1).map(|p| p.0.as_str()).collect();
    if plain.contains(['y', 'Y', 'd', 'D']) || plain.to_lowercase().contains("mmm") {
        return date(value, &pieces);
    }
    if plain.contains(['E', 'e']) {
        return format!("{value:.2e}");
    }

    let is_digit = |c: char| matches!(c, '0' | '#' | '?');
    let decimals = plain.split_once('.').map_or(0, |(_, after)| after.chars().take_while(|c| is_digit(*c)).count());
    let has_groups = plain.contains(',');
    let value = if plain.contains('%') { value * 100.0 } else { value };
    let mut number = format!("{:.*}", decimals.min(15), value.abs());
    // `#` only shows digits that say something.
    let optional = plain.split_once('.').map_or(0, |(_, after)| after.matches('#').count());
    for _ in 0..optional.min(decimals) {
        match number.strip_suffix('0') {
            Some(shorter) => number.truncate(shorter.len()),
            None => break,
        }
    }
    let mut number = number.trim_end_matches('.').to_owned();
    if has_groups {
        number = grouped(&number);
    }
    let is_zero = number.chars().all(|c| matches!(c, '0' | '.' | ','));
    if value < 0.0 && !is_zero {
        number.insert(0, '-');
    }

    let mut out = String::new();
    let mut is_done = false;
    for (piece, is_quoted) in pieces {
        for c in piece.chars() {
            if !is_quoted && (is_digit(c) || matches!(c, '.' | ',')) {
                if !is_done {
                    out.push_str(&number);
                    is_done = true;
                }
            } else {
                out.push(c);
            }
        }
    }
    if is_done { out.trim().to_owned() } else { format!("{out}{number}").trim().to_owned() }
}

fn general(value: f64) -> String {
    if value != 0.0 && !(1e-6..1e15).contains(&value.abs()) {
        return format!("{value:.2e}");
    }
    let text = format!("{value:.6}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0".to_owned() } else { text.to_owned() }
}

/// 1234567.5 -> 1,234,567.5
fn grouped(number: &str) -> String {
    let (whole, rest) = number.split_at(number.find('.').unwrap_or(number.len()));
    let mut out = String::new();
    for (index, c) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out + rest
}

/// Takes a code apart. The second value is true for text to copy as it is.
fn pieces(code: &str) -> Vec<(String, bool)> {
    let mut pieces: Vec<(String, bool)> = vec![(String::new(), false)];
    let mut add = |c: char, is_quoted: bool| match pieces.last_mut() {
        Some((text, last)) if *last == is_quoted => text.push(c),
        _ => pieces.push((c.to_string(), is_quoted)),
    };
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => chars.by_ref().take_while(|c| *c != '"').for_each(|c| add(c, true)),
            '\\' => chars.next().into_iter().for_each(|c| add(c, true)),
            // A space as wide as the next letter, and a letter to repeat.
            '_' | '*' => _ = chars.next(),
            // Colors, conditions, and currencies such as [$$-409].
            '[' => {
                let inside: String = chars.by_ref().take_while(|c| *c != ']').collect();
                if let Some(money) = inside.strip_prefix('$') {
                    let sign = money.split('-').next().unwrap_or_default();
                    sign.chars().for_each(|c| add(c, true));
                }
            }
            c => add(c, false),
        }
    }
    pieces
}

/// Spreadsheets count days from the end of 1899.
fn date(value: f64, pieces: &[(String, bool)]) -> String {
    let (year, month, day) = calendar(value.floor() as i64 - 25_569);
    const MONTHS: [&str; 12] = [
        "January", "February", "March", "April", "May", "June", "July", "August", "September",
        "October", "November", "December",
    ];
    let name = MONTHS[(month - 1) as usize];
    let mut out = String::new();
    for (piece, is_quoted) in pieces {
        if *is_quoted {
            out.push_str(piece);
            continue;
        }
        let chars: Vec<char> = piece.to_lowercase().chars().collect();
        for run in chars.chunk_by(|a, b| a == b) {
            match (run[0], run.len()) {
                ('y', 1 | 2) => out.push_str(&format!("{:02}", year.rem_euclid(100))),
                ('y', _) => out.push_str(&year.to_string()),
                ('m', 1) => out.push_str(&month.to_string()),
                ('m', 2) => out.push_str(&format!("{month:02}")),
                ('m', 3) => out.push_str(&name[..3]),
                ('m', _) => out.push_str(name),
                ('d', 1) => out.push_str(&day.to_string()),
                ('d', _) => out.push_str(&format!("{day:02}")),
                ('h' | 's' | '@', _) => {}
                (c, count) => out.extend(std::iter::repeat_n(c, count)),
            }
        }
    }
    out.trim().trim_end_matches([':', ' ']).to_owned()
}

/// The date of today, such as 12/31/2026.
#[cfg(windows)]
pub fn today() -> String {
    // Safety: this only reads the clock.
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    format!("{}/{}/{}", now.wMonth, now.wDay, now.wYear)
}

/// The same without knowing the time zone.
#[cfg(not(windows))]
pub fn today() -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let (year, month, day) = calendar((now.as_secs() / 86_400) as i64);
    format!("{month}/{day}/{year}")
}

/// The year, month and day that is this many days after the start of 1970.
pub fn calendar(days: i64) -> (i64, i64, i64) {
    // Years begin in March here, so that the day that is sometimes missing comes last.
    let days = days + 719_468;
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let rest = day - (365 * year + year / 4 - year / 100);
    let month = (5 * rest + 2) / 153;
    let day = rest - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (year + era * 400 + (month <= 2) as i64, month, day)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_follow_their_code() {
        for (value, code, text) in [
            (1234.5, "General", "1234.5"),
            (0.1 + 0.2, "", "0.3"),
            (1234567.891, "#,##0", "1,234,568"),
            (1234.5, "#,##0.00", "1,234.50"),
            (0.256, "0%", "26%"),
            (0.256, "0.0%", "25.6%"),
            (-5.0, "0.0", "-5.0"),
            (-5.0, "0;(0)", "(5)"),
            (1200.0, "\"$\"#,##0", "$1,200"),
            (1200.0, "[$NT$-404]#,##0", "NT$1,200"),
            (3.5, "0.##", "3.5"),
            (3.0, "0.##", "3"),
            (3.0, "_(* #,##0_);_(* \\(#,##0\\);_(* \"-\"??_);_(@_)", "3"),
            (12.0, "0\" kg\"", "12 kg"),
            (-0.001, "0.0", "0.0"),
        ] {
            assert_eq!(format(value, code), text, "{value} {code}");
        }
    }

    #[test]
    fn dates_count_from_1900() {
        assert_eq!(format(46_381.0, "yyyy/m/d"), "2026/12/25");
        assert_eq!(format(37_261.0, "m/d/yyyy"), "1/5/2002");
        assert_eq!(format(43_890.0, "d-mmm-yy"), "29-Feb-20");
    }
}
