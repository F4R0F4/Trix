use lsp_types::{Position, Range};
use trix::lexer::Span;

fn clamp_to_char_boundary(source: &str, byte_offset: usize) -> usize {
    let mut offset = byte_offset.min(source.len());
    while offset > 0 && !source.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Converts a UTF-8 byte offset into an LSP UTF-16 `Position` (0-based line and character).
/// Handles accented UTF-8 characters, surrogate pairs (emojis), `\n`, `\r\n`, and standalone `\r`.
pub fn offset_to_position(source: &str, byte_offset: usize) -> Position {
    let target = clamp_to_char_boundary(source, byte_offset);
    let mut line: u32 = 0;
    let mut character: u32 = 0;
    let mut iter = source[..target].char_indices().peekable();

    while let Some((idx, ch)) = iter.next() {
        match ch {
            '\n' => {
                line += 1;
                character = 0;
            }
            '\r' => {
                if source.as_bytes().get(idx + 1) == Some(&b'\n') {
                    // Part of a `\r\n` terminator: ignore `\r` and let `\n` advance the line
                    // (or keep `character` at end-of-line if `target` fell between `\r` and `\n`).
                    if iter.peek().is_some_and(|&(_, next)| next == '\n') {
                        iter.next();
                        line += 1;
                        character = 0;
                    }
                } else {
                    line += 1;
                    character = 0;
                }
            }
            c => {
                character += c.len_utf16() as u32;
            }
        }
    }

    Position { line, character }
}

/// Converts an LSP UTF-16 `Position` (0-based line and character) into a UTF-8 byte offset.
/// Never splits a multi-byte UTF-8 character or a UTF-16 surrogate pair; clamps out-of-range
/// lines/columns to line end or EOF.
pub fn position_to_offset(source: &str, pos: Position) -> usize {
    let mut current_line: u32 = 0;
    let mut line_start: usize = 0;
    let bytes = source.as_bytes();
    let mut i: usize = 0;

    while current_line < pos.line && i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                current_line += 1;
                i += 1;
                line_start = i;
            }
            b'\r' => {
                current_line += 1;
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 2;
                } else {
                    i += 1;
                }
                line_start = i;
            }
            _ => {
                i += 1;
            }
        }
    }

    if current_line < pos.line {
        return source.len();
    }

    let mut utf16_col: u32 = 0;
    for (rel_idx, ch) in source[line_start..].char_indices() {
        if ch == '\n' || ch == '\r' {
            return line_start + rel_idx;
        }
        let ch_utf16 = ch.len_utf16() as u32;
        if utf16_col >= pos.character || utf16_col + ch_utf16 > pos.character {
            return line_start + rel_idx;
        }
        utf16_col += ch_utf16;
    }

    source.len()
}

/// Converts a Trix byte-offset `Span` into an LSP UTF-16 `Range`.
pub fn span_to_range(source: &str, span: Span) -> Range {
    let start = clamp_to_char_boundary(source, span.start);
    let end = clamp_to_char_boundary(source, span.end).max(start);
    Range {
        start: offset_to_position(source, start),
        end: offset_to_position(source, end),
    }
}

/// Converts a 1-based `(line, char_column)` (as returned by `trix::diagnostics::span_to_line_col`)
/// into a 0-based LSP UTF-16 `Position`.
pub fn line_col_to_position(source: &str, line_1based: usize, col_char_1based: usize) -> Position {
    let target_line = line_1based.saturating_sub(1);
    let target_col_chars = col_char_1based.saturating_sub(1);

    let mut current_line = 0usize;
    let mut line_start = 0usize;
    let bytes = source.as_bytes();
    let mut i = 0usize;

    while current_line < target_line && i < bytes.len() {
        match bytes[i] {
            b'\n' => {
                current_line += 1;
                i += 1;
                line_start = i;
            }
            b'\r' => {
                current_line += 1;
                if bytes.get(i + 1) == Some(&b'\n') {
                    i += 2;
                } else {
                    i += 1;
                }
                line_start = i;
            }
            _ => {
                i += 1;
            }
        }
    }

    if current_line < target_line {
        return offset_to_position(source, source.len());
    }

    let mut character: u32 = 0;
    for (seen, ch) in source[line_start..].chars().enumerate() {
        if seen >= target_col_chars || ch == '\n' || ch == '\r' {
            break;
        }
        character += ch.len_utf16() as u32;
    }

    Position {
        line: target_line as u32,
        character,
    }
}

/// Returns the LSP `Range` covering the entire document.
pub fn full_document_range(source: &str) -> Range {
    Range {
        start: Position {
            line: 0,
            character: 0,
        },
        end: offset_to_position(source, source.len()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ascii_roundtrip() {
        let src = "vars(\n  num: x\n)\n";
        let off = src.find("x").unwrap();
        let pos = offset_to_position(src, off);
        assert_eq!(pos, Position { line: 1, character: 7 });
        assert_eq!(position_to_offset(src, pos), off);
        assert_eq!(
            span_to_range(src, Span { start: off, end: off + 1 }),
            Range {
                start: Position { line: 1, character: 7 },
                end: Position { line: 1, character: 8 },
            }
        );
    }

    #[test]
    fn portuguese_accents_utf8_utf16() {
        let src = "<> atenção: áéí ção\nattribute:msg = 'olá'";
        let msg_off = src.find("attribute").unwrap();
        assert_eq!(
            offset_to_position(src, msg_off),
            Position { line: 1, character: 0 }
        );

        let aei_off = src.find("áéí").unwrap();
        // "<> atenção: " = 12 chars (ç and ã are 1 UTF-16 unit each)
        let pos = offset_to_position(src, aei_off);
        assert_eq!(pos, Position { line: 0, character: 12 });
        assert_eq!(position_to_offset(src, pos), aei_off);

        let cao_off = src.rfind("ção").unwrap();
        let cao_end = cao_off + "ção".len();
        let range = span_to_range(src, Span { start: cao_off, end: cao_end });
        assert_eq!(
            range,
            Range {
                start: Position { line: 0, character: 16 },
                end: Position { line: 0, character: 19 },
            }
        );
        assert_eq!(position_to_offset(src, range.start), cao_off);
        assert_eq!(position_to_offset(src, range.end), cao_end);

        // `line_col_to_position` agrees with UTF-16 conversion
        let (line, col) = trix::diagnostics::span_to_line_col(src, cao_off);
        assert_eq!(line_col_to_position(src, line, col), range.start);
    }

    #[test]
    fn emoji_surrogate_pairs() {
        let src = "text: s = '🚀áx'";
        let after_rocket = src.find('á').unwrap();
        let after_a = src.rfind('x').unwrap();
        // "text: s = '" (11) + "🚀" (2 UTF-16 units, 4 UTF-8 bytes) = 13
        let pos_a = offset_to_position(src, after_rocket);
        assert_eq!(pos_a, Position { line: 0, character: 13 });
        assert_eq!(position_to_offset(src, pos_a), after_rocket);

        let pos_x = offset_to_position(src, after_a);
        assert_eq!(pos_x, Position { line: 0, character: 14 });
        assert_eq!(position_to_offset(src, pos_x), after_a);

        // Targeting the middle of a surrogate pair snaps back to the emoji start
        let rocket_off = src.find('🚀').unwrap();
        assert_eq!(
            position_to_offset(src, Position { line: 0, character: 12 }),
            rocket_off
        );

        // `line_col_to_position` maps 1-based char column past emoji to UTF-16 column 13
        let (line, col) = trix::diagnostics::span_to_line_col(src, after_rocket);
        assert_eq!(line_col_to_position(src, line, col), pos_a);
    }

    #[test]
    fn crlf_and_full_document_range() {
        let src = "<> ção 🚀\r\nvars(\r\n  num: a\r\n)\r\n";
        let vars_off = src.find("vars").unwrap();
        let num_off = src.find("num").unwrap();
        let a_off = src.find("a\r\n").unwrap();

        assert_eq!(
            offset_to_position(src, vars_off),
            Position { line: 1, character: 0 }
        );
        assert_eq!(
            position_to_offset(src, Position { line: 1, character: 0 }),
            vars_off
        );
        assert_eq!(
            offset_to_position(src, num_off),
            Position { line: 2, character: 2 }
        );
        assert_eq!(
            position_to_offset(src, Position { line: 2, character: 2 }),
            num_off
        );
        assert_eq!(
            offset_to_position(src, a_off),
            Position { line: 2, character: 7 }
        );
        // Column past end of line clamps before `\r\n`
        assert_eq!(
            position_to_offset(src, Position { line: 2, character: 99 }),
            a_off + 1
        );

        assert_eq!(
            full_document_range(src),
            Range {
                start: Position { line: 0, character: 0 },
                end: Position { line: 4, character: 0 },
            }
        );

        let (line, col) = trix::diagnostics::span_to_line_col(src, a_off);
        assert_eq!(
            line_col_to_position(src, line, col),
            Position { line: 2, character: 7 }
        );
    }

    #[test]
    fn empty_and_out_of_bounds_clamping() {
        assert_eq!(
            full_document_range(""),
            Range {
                start: Position { line: 0, character: 0 },
                end: Position { line: 0, character: 0 },
            }
        );
        assert_eq!(
            offset_to_position("á", 100),
            Position { line: 0, character: 1 }
        );
        // Mid-UTF-8 byte snaps to char boundary
        assert_eq!(
            offset_to_position("á", 1),
            Position { line: 0, character: 0 }
        );
        assert_eq!(
            position_to_offset("abc", Position { line: 5, character: 3 }),
            3
        );
        assert_eq!(
            line_col_to_position("abc", 0, 0),
            Position { line: 0, character: 0 }
        );
        assert_eq!(
            line_col_to_position("abc", 10, 5),
            Position { line: 0, character: 3 }
        );
    }
}
