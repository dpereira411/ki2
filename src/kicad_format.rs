// Port of KiCad's `common/io/kicad/kicad_io_utils.cpp` `KICAD_FORMAT` namespace.

// upstream: KICAD_FORMAT::FORMAT_MODE
// parity_status: same
// local_kind: upstream-native
// divergence: none
// local_only_reason: none
// replaced_by: none
// remove_when: none
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatMode {
    Normal,
    CompactTextProperties,
    LibraryTable,
}

// upstream: KICAD_FORMAT::Prettify
// parity_status: same
// local_kind: upstream-native
// divergence: none; operates on UTF-8 bytes exactly as upstream walks its std::string, so
//   column counts are byte counts in both implementations
// local_only_reason: none
// replaced_by: none
// remove_when: none
pub fn prettify(source: &str, mode: FormatMode) -> String {
    const QUOTE_CHAR: u8 = b'"';
    const INDENT_CHAR: u8 = b'\t';
    const INDENT_SIZE: usize = 1;
    const XY_SPECIAL_CASE_COLUMN_LIMIT: usize = 99;
    const CONSECUTIVE_TOKEN_WRAP_THRESHOLD: usize = 72;

    let text_special_case = mode == FormatMode::CompactTextProperties;
    let lib_special_case = mode == FormatMode::LibraryTable;

    let src = source.as_bytes();
    let mut formatted: Vec<u8> = Vec::with_capacity(src.len());

    let mut list_depth: usize = 0;
    let mut lib_depth: usize = 0;
    let mut last_non_whitespace: u8 = 0;
    let mut in_quote = false;
    let mut has_inserted_space = false;
    let mut in_multi_line_list = false;
    let mut in_xy = false;
    let mut in_short_form = false;
    let mut in_lib_row = false;
    let mut short_form_depth: usize = 0;
    let mut column: usize = 0;
    let mut backslash_count: usize = 0;

    let is_whitespace = |c: u8| c == b' ' || c == b'\t' || c == b'\n' || c == b'\r';

    let next_non_whitespace = |at: usize| -> u8 {
        let mut seek = at;
        while seek < src.len() && is_whitespace(src[seek]) {
            seek += 1;
        }
        if seek == src.len() { 0 } else { src[seek] }
    };

    let is_xy = |at: usize| -> bool { src.get(at + 1..at + 4) == Some(b"xy ".as_slice()) };

    let leading_token = |at: usize| -> &[u8] {
        let start = at + 1;
        let mut end = start;
        while end < src.len() && src[end].is_ascii_alphabetic() {
            end += 1;
        }
        &src[start.min(src.len())..end]
    };

    let is_short_form = |at: usize| -> bool {
        matches!(
            leading_token(at),
            b"font" | b"stroke" | b"fill" | b"teardrop" | b"offset" | b"rotate" | b"scale"
        )
    };

    let is_lib = |at: usize| -> bool { leading_token(at) == b"lib" };

    let indent = |depth: usize| vec![INDENT_CHAR; depth * INDENT_SIZE];

    let mut cursor = 0;
    while cursor < src.len() {
        let current = src[cursor];
        let next = next_non_whitespace(cursor);

        if is_whitespace(current) && !in_quote {
            if !has_inserted_space
                && list_depth > 0
                && last_non_whitespace != b'('
                && next != b')'
                && next != b'('
            {
                if in_xy || column < CONSECUTIVE_TOKEN_WRAP_THRESHOLD {
                    formatted.push(b' ');
                    column += 1;
                } else if in_short_form || in_lib_row {
                    formatted.push(b' ');
                } else {
                    formatted.push(b'\n');
                    formatted.extend(indent(list_depth));
                    column = list_depth * INDENT_SIZE;
                    in_multi_line_list = true;
                }

                has_inserted_space = true;
            }
        } else {
            has_inserted_space = false;

            if current == b'(' && !in_quote {
                let current_is_xy = is_xy(cursor);
                let current_is_short_form = text_special_case && is_short_form(cursor);
                let current_is_lib = lib_special_case && is_lib(cursor);

                if formatted.is_empty() {
                    formatted.push(b'(');
                    column += 1;
                } else if in_xy && current_is_xy && column < XY_SPECIAL_CASE_COLUMN_LIMIT {
                    formatted.extend_from_slice(b" (");
                    column += 2;
                } else if in_short_form || in_lib_row {
                    formatted.extend_from_slice(b" (");
                    column += 2;
                } else {
                    formatted.push(b'\n');
                    formatted.extend(indent(list_depth));
                    formatted.push(b'(');
                    column = list_depth * INDENT_SIZE + 1;
                }

                in_xy = current_is_xy;

                if current_is_short_form {
                    in_short_form = true;
                    short_form_depth = list_depth;
                } else if current_is_lib {
                    in_lib_row = true;
                    lib_depth = list_depth;
                }

                list_depth += 1;
            } else if current == b')' && !in_quote {
                if list_depth > 0 {
                    list_depth -= 1;
                }

                if in_short_form {
                    formatted.push(b')');
                    column += 1;
                } else if in_lib_row && list_depth == lib_depth {
                    formatted.push(b')');
                    in_lib_row = false;
                } else if last_non_whitespace == b')' || in_multi_line_list {
                    formatted.push(b'\n');
                    formatted.extend(indent(list_depth));
                    formatted.push(b')');
                    column = list_depth * INDENT_SIZE + 1;
                    in_multi_line_list = false;
                } else {
                    formatted.push(b')');
                    column += 1;
                }

                if short_form_depth == list_depth {
                    in_short_form = false;
                    short_form_depth = 0;
                }
            } else {
                // A quote preceded by an odd number of backslashes is escaped.
                if current == b'\\' {
                    backslash_count += 1;
                } else if current == QUOTE_CHAR && backslash_count & 1 == 0 {
                    in_quote = !in_quote;
                }

                if current != b'\\' {
                    backslash_count = 0;
                }

                formatted.push(current);
                column += 1;
            }

            last_non_whitespace = current;
        }

        cursor += 1;
    }

    formatted.push(b'\n');

    // Only ASCII bytes are inserted or removed, so multi-byte sequences stay intact.
    String::from_utf8(formatted).expect("prettify preserves UTF-8 sequences")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prettify_puts_each_list_on_its_own_tab_indented_line() {
        let raw = "(export (version \"E\")\n(design\n(source \"a b\")\n(title_block\n(title)))\n)";
        assert_eq!(
            prettify(raw, FormatMode::Normal),
            "(export\n\t(version \"E\")\n\t(design\n\t\t(source \"a b\")\n\t\t(title_block\n\t\t\t(title)\n\t\t)\n\t)\n)\n"
        );
    }

    #[test]
    fn prettify_keeps_escaped_quotes_and_parens_inside_strings() {
        let raw = "(a (b \"x \\\" (y)\") (c \"\\\\\"))";
        assert_eq!(
            prettify(raw, FormatMode::Normal),
            "(a\n\t(b \"x \\\" (y)\")\n\t(c \"\\\\\")\n)\n"
        );
    }

    #[test]
    fn prettify_wraps_long_token_runs_after_threshold() {
        let tokens: Vec<String> = (0..30).map(|i| format!("\"tok{i:02}\"")).collect();
        let raw = format!("(a (members {}))", tokens.join(" "));
        let pretty = prettify(&raw, FormatMode::Normal);
        let lines: Vec<&str> = pretty.lines().collect();
        assert!(lines[1].starts_with("\t(members \"tok00\""), "{pretty}");
        assert!(
            lines
                .iter()
                .skip(2)
                .any(|line| line.starts_with("\t\t\"tok")),
            "{pretty}"
        );
        assert!(lines.iter().any(|line| *line == "\t)"), "{pretty}");
    }

    #[test]
    fn prettify_compacts_xy_runs_until_column_limit() {
        let raw = "(pts (xy 1 2) (xy 3 4) (xy 5 6))";
        assert_eq!(
            prettify(raw, FormatMode::Normal),
            "(pts\n\t(xy 1 2) (xy 3 4) (xy 5 6)\n)\n"
        );
    }
}
