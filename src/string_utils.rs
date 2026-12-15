// Ports of routines from KiCad's `common/string_utils.cpp`.

// upstream: anonymous-namespace ParseAlphaNumericPin in common/string_utils.cpp
// parity_status: same
// local_kind: upstream-native
// divergence: none; upstream's `-1` "no numeric suffix" sentinel is `None` here, and a numeric
//   suffix that overflows `ToLong` is likewise `None`
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn parse_alpha_numeric_pin(pin_num: &str) -> (&str, Option<i64>) {
    let mut num_start = pin_num.len();

    for (index, ch) in pin_num.char_indices().rev() {
        if !ch.is_ascii_digit() {
            num_start = index + ch.len_utf8();
            break;
        }

        if index == 0 {
            num_start = 0;
        }
    }

    if num_start < pin_num.len() {
        (
            &pin_num[..num_start],
            pin_num[num_start..].parse::<i64>().ok(),
        )
    } else {
        ("", None)
    }
}

// upstream: EscapeString( aSource, CTX_NETNAME )
// parity_status: same
// local_kind: upstream-native
// divergence: only the CTX_NETNAME context is ported
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn escape_string_netname(source: &str) -> String {
    let mut converted = String::with_capacity(source.len());

    for ch in source.chars() {
        match ch {
            '/' => converted.push_str("{slash}"),
            '\n' | '\r' => {}
            _ => converted.push(ch),
        }
    }

    converted
}

// upstream: UnescapeString( aSource )
// parity_status: same
// local_kind: upstream-native
// divergence: recursive decoding preserves input unchanged after 64 nested brace groups
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub(crate) fn unescape_string_netname(source: &str) -> String {
    // Unknown brace groups are decoded recursively so recognized escapes inside them
    // still work. Bound that recursion: malformed project text must not be able to
    // exhaust the process stack, and the bound also caps repeated nested rescanning.
    fn decode(source: &str, previous: Option<char>, recursion_depth: usize) -> String {
        if recursion_depth >= 64 {
            return source.to_string();
        }

        let chars = source.chars().collect::<Vec<_>>();
        let mut output = String::with_capacity(source.len());
        let mut index = 0;
        let mut previous_source = previous;
        while index < chars.len() {
            if chars[index] != '{' {
                output.push(chars[index]);
                previous_source = Some(chars[index]);
                index += 1;
                continue;
            }
            let start = index + 1;
            let mut brace_depth = 1usize;
            index = start;
            while index < chars.len() && brace_depth > 0 {
                match chars[index] {
                    '{' => brace_depth += 1,
                    '}' => brace_depth -= 1,
                    _ => {}
                }
                index += 1;
            }
            let terminated = brace_depth == 0;
            let end = if terminated { index - 1 } else { index };
            let token = chars[start..end].iter().collect::<String>();
            if !terminated || matches!(previous_source, Some('$' | '~' | '^' | '_')) {
                output.push('{');
                output.push_str(&decode(&token, None, recursion_depth + 1));
                if terminated {
                    output.push('}');
                }
            } else if let Some(decoded) = match token.as_str() {
                "dblquote" => Some('"'),
                "quote" => Some('\''),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "backslash" => Some('\\'),
                "slash" => Some('/'),
                "bar" => Some('|'),
                "comma" => Some(','),
                "colon" => Some(':'),
                "space" => Some(' '),
                "dollar" => Some('$'),
                "tab" => Some('\t'),
                "return" => Some('\n'),
                "brace" => Some('{'),
                _ => None,
            } {
                output.push(decoded);
            } else {
                output.push('{');
                output.push_str(&decode(&token, None, recursion_depth + 1));
                output.push('}');
            }
            previous_source = Some(if terminated {
                '}'
            } else {
                *chars.last().unwrap_or(&'{')
            });
        }
        output
    }
    decode(source, None, 0)
}

// upstream: ExpandStackedPinNotation
// parity_status: same
// local_kind: upstream-native
// divergence: none; the `aValid` out-parameter is returned as the tuple's second element
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn expand_stacked_pin_notation(pin_name: &str) -> (Vec<String>, bool) {
    let has_open_bracket = pin_name.contains('[');
    let has_close_bracket = pin_name.contains(']');

    if (has_open_bracket || has_close_bracket)
        && (!pin_name.starts_with('[') || !pin_name.ends_with(']'))
    {
        return (vec![pin_name.to_string()], false);
    }

    if !pin_name.starts_with('[') || !pin_name.ends_with(']') {
        return (vec![pin_name.to_string()], true);
    }

    let inner = &pin_name[1..pin_name.len() - 1];
    let mut expanded = Vec::new();

    for part in inner.split(',') {
        let part = part.trim();

        if part.is_empty() {
            continue;
        }

        if let Some(dash_pos) = part.find('-') {
            let start_txt = part[..dash_pos].trim();
            let end_txt = part[dash_pos + 1..].trim();

            let (start_prefix, start_val) = parse_alpha_numeric_pin(start_txt);
            let (end_prefix, end_val) = parse_alpha_numeric_pin(end_txt);

            let (Some(start_val), Some(end_val)) = (start_val, end_val) else {
                return (vec![pin_name.to_string()], false);
            };

            if start_prefix != end_prefix || start_val > end_val {
                return (vec![pin_name.to_string()], false);
            }

            for ii in start_val..=end_val {
                expanded.push(format!("{start_prefix}{ii}"));
            }
        } else {
            expanded.push(part.to_string());
        }
    }

    if expanded.is_empty() {
        return (vec![pin_name.to_string()], false);
    }

    (expanded, true)
}

/// Allocation-free equivalent of
/// `expand_stacked_pin_notation(pin_name).0.contains(needle)`.
///
/// Mirrors every branch of the expanding version, including the
/// early returns that discard already-expanded values (invalid
/// range parts, empty expansion) by falling back to `[pin_name]`.
/// Range membership checks the needle against the canonical
/// decimal formatting `format!("{prefix}{ii}")` would produce,
/// without building the expansion.
pub(crate) fn stacked_pin_notation_contains(pin_name: &str, needle: &str) -> bool {
    if !pin_name.starts_with('[') || !pin_name.ends_with(']') {
        return pin_name == needle;
    }

    let inner = &pin_name[1..pin_name.len() - 1];
    let mut matched = false;
    let mut expanded_any = false;

    for part in inner.split(',') {
        let part = part.trim();

        if part.is_empty() {
            continue;
        }

        if let Some(dash_pos) = part.find('-') {
            let start_txt = part[..dash_pos].trim();
            let end_txt = part[dash_pos + 1..].trim();

            let (start_prefix, start_val) = parse_alpha_numeric_pin(start_txt);
            let (end_prefix, end_val) = parse_alpha_numeric_pin(end_txt);

            let (Some(start_val), Some(end_val)) = (start_val, end_val) else {
                return pin_name == needle;
            };

            if start_prefix != end_prefix || start_val > end_val {
                return pin_name == needle;
            }

            expanded_any = true;
            if !matched {
                if let Some(rest) = needle.strip_prefix(start_prefix) {
                    if !rest.is_empty()
                        && rest.bytes().all(|byte| byte.is_ascii_digit())
                        && (rest.len() == 1 || !rest.starts_with('0'))
                    {
                        if let Ok(value) = rest.parse::<i64>() {
                            if (start_val..=end_val).contains(&value) {
                                matched = true;
                            }
                        }
                    }
                }
            }
        } else {
            expanded_any = true;
            if part == needle {
                matched = true;
            }
        }
    }

    if !expanded_any {
        return pin_name == needle;
    }

    matched
}

/// Allocation-free equivalent of
/// `expand_stacked_pin_notation(pin_name).1`, mirroring every
/// branch (malformed brackets invalid, bracket-free valid,
/// invalid range parts invalid, empty expansion invalid).
pub(crate) fn stacked_pin_notation_valid(pin_name: &str) -> bool {
    let has_open_bracket = pin_name.contains('[');
    let has_close_bracket = pin_name.contains(']');

    if (has_open_bracket || has_close_bracket)
        && (!pin_name.starts_with('[') || !pin_name.ends_with(']'))
    {
        return false;
    }

    if !pin_name.starts_with('[') || !pin_name.ends_with(']') {
        return true;
    }

    let inner = &pin_name[1..pin_name.len() - 1];
    let mut expanded_any = false;

    for part in inner.split(',') {
        let part = part.trim();

        if part.is_empty() {
            continue;
        }

        if let Some(dash_pos) = part.find('-') {
            let start_txt = part[..dash_pos].trim();
            let end_txt = part[dash_pos + 1..].trim();

            let (start_prefix, start_val) = parse_alpha_numeric_pin(start_txt);
            let (end_prefix, end_val) = parse_alpha_numeric_pin(end_txt);

            let (Some(start_val), Some(end_val)) = (start_val, end_val) else {
                return false;
            };

            if start_prefix != end_prefix || start_val > end_val {
                return false;
            }
        }

        expanded_any = true;
    }

    expanded_any
}

/// First element of `expand_stacked_pin_notation(pin_name).0` when
/// valid, otherwise `pin_name` itself — the exact value
/// `reduced_effective_pad_number` derives from the expansion.
/// The scan validates every part before committing to the first
/// candidate, because an invalid later range makes the whole
/// notation invalid and the expansion falls back to `[pin_name]`.
/// Literal first values borrow from `pin_name`; a range first
/// value is the one formatted allocation.
pub(crate) fn stacked_pin_notation_first(pin_name: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;

    if !pin_name.starts_with('[') || !pin_name.ends_with(']') {
        return Cow::Borrowed(pin_name);
    }

    enum First<'a> {
        Literal(&'a str),
        Range(&'a str, i64),
    }

    let inner = &pin_name[1..pin_name.len() - 1];
    let mut first: Option<First<'_>> = None;
    let mut expanded_any = false;

    for part in inner.split(',') {
        let part = part.trim();

        if part.is_empty() {
            continue;
        }

        if let Some(dash_pos) = part.find('-') {
            let start_txt = part[..dash_pos].trim();
            let end_txt = part[dash_pos + 1..].trim();

            let (start_prefix, start_val) = parse_alpha_numeric_pin(start_txt);
            let (end_prefix, end_val) = parse_alpha_numeric_pin(end_txt);

            let (Some(start_val), Some(end_val)) = (start_val, end_val) else {
                return Cow::Borrowed(pin_name);
            };

            if start_prefix != end_prefix || start_val > end_val {
                return Cow::Borrowed(pin_name);
            }

            if first.is_none() {
                first = Some(First::Range(start_prefix, start_val));
            }
        } else if first.is_none() {
            first = Some(First::Literal(part));
        }

        expanded_any = true;
    }

    if !expanded_any {
        return Cow::Borrowed(pin_name);
    }

    match first {
        Some(First::Literal(literal)) => Cow::Borrowed(literal),
        Some(First::Range(prefix, value)) => Cow::Owned(format!("{prefix}{value}")),
        None => Cow::Borrowed(pin_name),
    }
}

/// Lazy iterator over `expand_stacked_pin_notation(pin_name).0`:
/// the same values in the same order, produced on demand
/// instead of as one allocating `Vec<String>`. Validity is
/// established up front (the full notation must validate,
/// since an invalid later range discards earlier values);
/// plain and invalid names yield the single fallback value
/// `pin_name`, exactly as the expansion does. Literal values
/// borrow from `pin_name`; range values format per item.
pub(crate) fn stacked_pin_notation_values(
    pin_name: &str,
) -> StackedPinNotationValues<'_> {
    if !pin_name.starts_with('[')
        || !pin_name.ends_with(']')
        || !stacked_pin_notation_valid(pin_name)
    {
        return StackedPinNotationValues {
            fallback: Some(pin_name),
            parts: "".split(','),
            current_range: None,
        };
    }

    let inner = &pin_name[1..pin_name.len() - 1];
    StackedPinNotationValues {
        fallback: None,
        parts: inner.split(','),
        current_range: None,
    }
}

pub(crate) struct StackedPinNotationValues<'a> {
    fallback: Option<&'a str>,
    parts: std::str::Split<'a, char>,
    current_range: Option<(&'a str, i64, i64)>,
}

impl<'a> Iterator for StackedPinNotationValues<'a> {
    type Item = std::borrow::Cow<'a, str>;

    fn next(&mut self) -> Option<Self::Item> {
        if let Some(pin_name) = self.fallback.take() {
            return Some(std::borrow::Cow::Borrowed(pin_name));
        }

        loop {
            if let Some((prefix, value, end)) = self.current_range {
                if value == end {
                    self.current_range = None;
                } else {
                    // value < end <= i64::MAX, so value + 1 cannot overflow.
                    self.current_range = Some((prefix, value + 1, end));
                }
                return Some(std::borrow::Cow::Owned(format!("{prefix}{value}")));
            }

            let part = self.parts.next()?.trim();
            if part.is_empty() {
                continue;
            }

            if let Some(dash_pos) = part.find('-') {
                let start_txt = part[..dash_pos].trim();
                let end_txt = part[dash_pos + 1..].trim();

                let (start_prefix, start_val) = parse_alpha_numeric_pin(start_txt);
                let (_end_prefix, end_val) = parse_alpha_numeric_pin(end_txt);

                // Validity was established by the constructor, so
                // both values are present and start <= end.
                if let (Some(start_val), Some(end_val)) = (start_val, end_val) {
                    self.current_range = Some((start_prefix, start_val, end_val));
                    continue;
                }
            } else {
                return Some(std::borrow::Cow::Borrowed(part));
            }
        }
    }
}

// upstream: NUMERIC_EVALUATOR::IsOldSchoolDecimalSeparator( wxUniChar, double* )
// parity_status: same
// local_kind: upstream-native
// divergence: the siScaler out-parameter is discarded by the only local caller
//   (SplitString), so it is not returned
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn is_old_school_decimal_separator(ch: char) -> bool {
    matches!(
        ch,
        'p' | 'n' | 'µ' | 'μ' | 'u' | 'm' | 'L' | 'R' | 'F' | 'k' | 'K' | 'M' | 'G' | 'T'
    )
}

// upstream: ApplyModifier( double&, const wxString& )
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn apply_modifier(value: &mut f64, text: &str) -> bool {
    const MODIFIERS: &[char] = &[
        'a', 'f', 'p', 'n', 'u', 'µ', 'μ', 'm', 'L', 'R', 'F', 'k', 'K', 'M', 'G', 'T', 'P', 'E',
    ];

    if text.is_empty() {
        return false;
    }

    let mut chars = text.chars();
    let first = chars.next().expect("non-empty");
    let (modifier, units) = if MODIFIERS.contains(&first) {
        (first, chars.as_str().trim().to_string())
    } else {
        (' ', text.trim().to_string())
    };

    if !units.is_empty()
        && !units.eq_ignore_ascii_case("F")
        && !units.eq_ignore_ascii_case("hz")
        && !units.eq_ignore_ascii_case("W")
        && !units.eq_ignore_ascii_case("V")
        && !units.eq_ignore_ascii_case("A")
        && !units.eq_ignore_ascii_case("H")
    {
        return false;
    }

    match modifier {
        'a' => *value *= 1e-18,
        'f' => *value *= 1e-15,
        'p' => *value *= 1e-12,
        'n' => *value *= 1e-9,
        'u' | 'µ' | 'μ' => *value *= 1e-6,
        'm' | 'L' => *value *= 1e-3,
        'R' | 'F' => {}
        'k' | 'K' => *value *= 1e3,
        'M' => *value *= 1e6,
        'G' => *value *= 1e9,
        'T' => *value *= 1e12,
        'P' => *value *= 1e15,
        'E' => *value *= 1e18,
        _ => {}
    }

    true
}

// upstream: convertSeparators( wxString* ) in common/string_utils.cpp
// parity_status: partial
// local_kind: upstream-native
// divergence: the locale fallback for a fully ambiguous value assumes a '.' decimal
//   separator (the C locale), matching the local process locale; upstream reads the
//   current C locale via localeconv()
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn convert_separators(value: &mut String) {
    *value = value.replace(' ', "");

    let mut ambiguous_separator: Option<char> = None;
    let mut thousands_separator: Option<char> = None;
    let mut thousands_found = false;
    let mut decimal_separator: Option<char> = None;
    let mut decimal_found = false;
    let mut digits = 0usize;

    let chars: Vec<char> = value.chars().collect();

    for (ii, ch) in chars.iter().enumerate().rev() {
        let c = *ch;

        if c.is_ascii_digit() {
            digits += 1;
        } else if c == '.' || c == ',' {
            if decimal_separator.is_some() || thousands_separator.is_some() {
                if Some(c) == decimal_separator {
                    if thousands_found || decimal_found {
                        return;
                    }
                    decimal_found = true;
                } else if Some(c) == thousands_separator {
                    if digits != 3 {
                        return;
                    }
                    thousands_found = true;
                }
            } else if let Some(ambiguous) = ambiguous_separator {
                if c == ambiguous {
                    thousands_separator = Some(ambiguous);
                    thousands_found = true;
                    decimal_separator = Some(if c == '.' { ',' } else { '.' });
                    decimal_found = true;
                } else {
                    decimal_separator = Some(ambiguous);
                    decimal_found = true;
                    thousands_separator = Some(c);
                    thousands_found = true;
                }
            } else if (ii == 1 && chars[0] == '0') || digits != 3 {
                decimal_separator = Some(c);
                decimal_found = true;
                thousands_separator = Some(if c == '.' { ',' } else { '.' });
            } else {
                ambiguous_separator = Some(c);
            }

            digits = 0;
        } else {
            digits = 0;
        }
    }

    if decimal_separator.is_none() && thousands_separator.is_none() {
        decimal_separator = Some('.');
        thousands_separator = Some(',');
    }

    if let Some(thousands) = thousands_separator {
        *value = value.replace(thousands, "");
    }
    if let Some(decimal) = decimal_separator {
        *value = value.replace(decimal, ".");
    }
}

// upstream: SplitString( const wxString&, wxString*, wxString*, wxString* )
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
fn split_string(text: &str) -> (String, String, String) {
    if text.is_empty() {
        return (String::new(), String::new(), String::new());
    }

    let chars: Vec<char> = text.chars().collect();

    let mut ii = chars.len() as i64 - 1;
    while ii >= 0 && !chars[ii as usize].is_ascii_digit() {
        ii -= 1;
    }

    if ii < 0 {
        return (text.to_string(), String::new(), String::new());
    }

    let mut end: String = chars[(ii as usize + 1)..].iter().collect();
    let position = (ii + 1) as usize;
    let mut infix: Option<char> = None;

    while ii >= 0 {
        let c = chars[ii as usize];

        if c.is_ascii_digit() {
            ii -= 1;
            continue;
        }
        if infix.is_none() && is_old_school_decimal_separator(c) {
            infix = Some(c);
            ii -= 1;
            continue;
        } else if c == '.' || c == ',' {
            ii -= 1;
            continue;
        } else {
            break;
        }
    }

    let (beginning, digits) = if ii < 0 {
        (String::new(), chars[..position].iter().collect::<String>())
    } else {
        (
            chars[..(ii as usize + 1)].iter().collect::<String>(),
            chars[(ii as usize + 1)..position].iter().collect::<String>(),
        )
    };

    let mut digits = digits;
    if let Some(infix) = infix {
        digits = digits.replace(infix, ".");
        end = format!("{infix}{end}");
    }

    (beginning, digits, end)
}

// upstream: ValueStringCompare( const wxString&, const wxString& )
// parity_status: partial
// local_kind: upstream-native
// divergence: relies on the C-locale fallback in convert_separators; ToCDouble failure
//   leaves the number at 0, matching wxString::ToCDouble's out-parameter behavior
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn value_string_compare(a: &str, b: &str) -> std::cmp::Ordering {
    use std::cmp::Ordering;

    let f_word = unescape_string_netname(a);
    let s_word = unescape_string_netname(b);
    let (f_beg, mut f_mid, f_end) = split_string(&f_word);
    let (s_beg, mut s_mid, s_end) = split_string(&s_word);

    match f_beg.to_lowercase().cmp(&s_beg.to_lowercase()) {
        Ordering::Greater => return Ordering::Greater,
        Ordering::Less => return Ordering::Less,
        Ordering::Equal => {}
    }

    convert_separators(&mut f_mid);
    convert_separators(&mut s_mid);

    let mut first: f64 = f_mid.trim().parse().unwrap_or(0.0);
    let mut second: f64 = s_mid.trim().parse().unwrap_or(0.0);

    let mut ending_is_modifier = apply_modifier(&mut first, &f_end);
    ending_is_modifier |= apply_modifier(&mut second, &s_end);

    if first > second {
        Ordering::Greater
    } else if first < second {
        Ordering::Less
    } else if !ending_is_modifier {
        f_end
            .to_lowercase()
            .cmp(&s_end.to_lowercase())
    } else {
        Ordering::Equal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn expand(pin: &str) -> (Vec<String>, bool) {
        expand_stacked_pin_notation(pin)
    }

    #[test]
    fn plain_pin_numbers_are_valid_and_unchanged() {
        assert_eq!(expand("1"), (vec!["1".to_string()], true));
        assert_eq!(expand(" A1 "), (vec![" A1 ".to_string()], true));
        assert_eq!(expand(""), (vec![String::new()], true));
    }

    #[test]
    fn ranges_and_lists_expand_in_order() {
        assert_eq!(expand("[1-3,7]").0, ["1", "2", "3", "7"]);
        assert_eq!(expand("[A1-A3]").0, ["A1", "A2", "A3"]);
        assert_eq!(expand("[ 1 , ,2 ]"), (vec!["1".into(), "2".into()], true));
    }

    #[test]
    fn stacked_contains_matches_expansion_membership() {
        let pins = [
            "1",
            " A1 ",
            "",
            "[1-3,7]",
            "[A1-A3]",
            "[ 1 , ,2 ]",
            "[A1B2-A1B4]",
            "[A1B2-A2B4]",
            "[]",
            "[,]",
            "[1-",
            "[-3]",
            "[A-3]",
            "[1-2-3]",
            "[3-1,2]",
            "[2,3-1]",
            "[A01-A03]",
            "[µ1-µ3]",
            "[10-12]",
            "[[1]",
            "[1]]",
            "[0-2]",
        ];
        let needles = [
            "0", "1", "01", "2", "3", "7", "10", "11", "12", "A1", "A01", "A2", "A3",
            "A1B2", "A1B3", "A1B4", "", " ", "[1-3,7]", "[]", "[1]", "µ2", "A",
        ];
        for pin in pins {
            let expanded = expand(pin).0;
            for needle in needles {
                assert_eq!(
                    stacked_pin_notation_contains(pin, needle),
                    expanded.contains(&needle.to_string()),
                    "pin={pin:?} needle={needle:?}"
                );
            }
        }
    }

    #[test]
    fn stacked_valid_and_first_match_expansion() {
        let pins = [
            "1", " A1 ", "", "[1-3,7]", "[A1-A3]", "[ 1 , ,2 ]", "[A1B2-A1B4]",
            "[A1B2-A2B4]", "[]", "[,]", "[1-", "[-3]", "[A-3]", "[1-2-3]",
            "[3-1,2]", "[2,3-1]", "[A01-A03]", "[µ1-µ3]", "[10-12]", "[[1]",
            "[1]]", "[0-2]", "[7,1-3]", "[,5]", "[ 9 ]",
        ];
        for pin in pins {
            let (expanded, valid) = expand(pin);
            assert_eq!(stacked_pin_notation_valid(pin), valid, "pin={pin:?}");
            let expected_first: &str = if valid {
                expanded.first().map(String::as_str).unwrap_or(pin)
            } else {
                pin
            };
            assert_eq!(
                stacked_pin_notation_first(pin),
                expected_first,
                "pin={pin:?}"
            );
        }
    }

    #[test]
    fn stacked_values_match_expansion() {
        let pins = [
            "1", " A1 ", "", "[1-3,7]", "[A1-A3]", "[ 1 , ,2 ]", "[A1B2-A1B4]",
            "[A1B2-A2B4]", "[]", "[,]", "[1-", "[-3]", "[A-3]", "[1-2-3]",
            "[3-1,2]", "[2,3-1]", "[A01-A03]", "[µ1-µ3]", "[10-12]", "[[1]",
            "[1]]", "[0-2]", "[7,1-3]", "[,5]", "[ 9 ]", "[5,5]", "[B2-B2]",
        ];
        for pin in pins {
            let expected = expand(pin).0;
            let actual: Vec<String> = stacked_pin_notation_values(pin)
                .map(|value| value.into_owned())
                .collect();
            assert_eq!(actual, expected, "pin={pin:?}");
        }
    }

    #[test]
    fn prefix_is_everything_before_the_trailing_digits() {
        assert_eq!(expand("[A1B2-A1B4]").0, ["A1B2", "A1B3", "A1B4"]);
        assert!(!expand("[A1B2-A2B4]").1);
    }

    #[test]
    fn malformed_notation_is_invalid_and_returns_the_input() {
        for pin in [
            "1]", "[1", "x[1]", "[3-1]", "[A1-B2]", "[A-B]", "[]", "[ , ]",
        ] {
            assert_eq!(expand(pin), (vec![pin.to_string()], false), "{pin}");
        }
    }

    #[test]
    fn value_string_compare_orders_numeric_suffixes_and_si_modifiers() {
        use std::cmp::Ordering;

        // Beginning sections compare case-insensitively first.
        assert_eq!(value_string_compare("abc", "abd"), Ordering::Less);
        assert_eq!(value_string_compare("10k", "2k"), Ordering::Greater);
        // SI suffix scales the trailing number.
        assert_eq!(value_string_compare("1M", "999k"), Ordering::Greater);
        assert_eq!(value_string_compare("1M", "1000k"), Ordering::Equal);
        assert_eq!(value_string_compare("4.7k", "4.70k"), Ordering::Equal);
        // A leading R is an old-school infix decimal separator in SplitString, so
        // "R10" parses as the number 0.10 with an R modifier.
        assert_eq!(value_string_compare("R10", "R2"), Ordering::Less);
        // Non-modifier endings fall back to case-insensitive text order.
        assert_eq!(value_string_compare("10x", "10y"), Ordering::Less);
    }
}
