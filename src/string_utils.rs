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
}
