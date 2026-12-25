use crate::lexer::Span;

fn clamp_to_char_boundary(source: &str, byte_offset: usize) -> usize {
    let mut offset = byte_offset.min(source.len());
    while offset > 0 && !source.is_char_boundary(offset) {
        offset -= 1;
    }
    offset
}

/// Converte um offset em bytes UTF-8 para `(linha, coluna)` 1-based (coluna em chars).
pub fn span_to_line_col(source: &str, byte_offset: usize) -> (usize, usize) {
    let offset = clamp_to_char_boundary(source, byte_offset);
    let mut line = 1;
    let mut col = 1;
    for ch in source[..offset].chars() {
        if ch == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// Formata um diagnóstico legível com `linha:coluna`, trecho de código e marcador `^~~~`.
pub fn format_diagnostic(kind: &str, source: &str, span: Span, message: &str) -> String {
    format_diagnostic_with_location(kind, None, source, span, message)
}

/// Formata um diagnóstico legível com `{file_path}:{linha}:{coluna}`, trecho de código e marcador `^~~~`.
pub fn format_diagnostic_in_file(
    kind: &str,
    file_path: &str,
    source: &str,
    span: Span,
    message: &str,
) -> String {
    format_diagnostic_with_location(kind, Some(file_path), source, span, message)
}

fn format_diagnostic_with_location(
    kind: &str,
    file_path: Option<&str>,
    source: &str,
    span: Span,
    message: &str,
) -> String {
    let start = clamp_to_char_boundary(source, span.start);
    let end = clamp_to_char_boundary(source, span.end).max(start);
    let (line, col) = span_to_line_col(source, start);

    let line_start = source[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = source[start..]
        .find('\n')
        .map(|i| start + i)
        .unwrap_or(source.len());
    let raw_line = &source[line_start..line_end];
    let line_text = raw_line.strip_suffix('\r').unwrap_or(raw_line);

    let text_end = line_start + line_text.len();
    let highlight_end = end.min(text_end);
    let width = if highlight_end > start {
        source[start..highlight_end].chars().count().max(1)
    } else {
        1
    };

    let line_num = line.to_string();
    let pad = " ".repeat(line_num.len());
    let spaces = " ".repeat(col.saturating_sub(1));
    let marker = format!("^{}", "~".repeat(width - 1));

    let location = match file_path {
        Some(path) => format!("{path}:{line}:{col}"),
        None => format!("{line}:{col}"),
    };

    format!(
        "{kind} em {location}: {message}\n  {line_num} | {line_text}\n  {pad} | {spaces}{marker}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_ascii_single_line() {
        let src = "attribute:age = 'Arthur'";
        let out = format_diagnostic("Erro semântico", src, Span { start: 16, end: 24 }, "tipo");
        assert!(out.contains("Erro semântico em 1:17: tipo"));
        assert!(out.contains("  1 | attribute:age = 'Arthur'"));
        assert!(out.contains("    |                 ^~~~~~~~"));
    }

    #[test]
    fn handles_multiline_utf8_span() {
        let src = "vars(\n  num: usuário\n)";
        let start = src.find("usuário").unwrap();
        let end = start + "usuário".len();
        assert_eq!(span_to_line_col(src, start), (2, 8));
        let out = format_diagnostic("Erro semântico", src, Span { start, end }, "inválido");
        assert!(out.contains("Erro semântico em 2:8: inválido"));
        assert!(out.contains("  2 |   num: usuário"));
        // "usuário" tem 7 caracteres visuais (apesar de 8 bytes UTF-8)
        assert!(out.contains("    |        ^~~~~~~"));
    }

    #[test]
    fn handles_empty_and_eof_span() {
        let src = "";
        assert_eq!(span_to_line_col(src, 0), (1, 1));
        assert_eq!(span_to_line_col(src, 10), (1, 1));
        let out = format_diagnostic("Erro sintático", src, Span { start: 0, end: 0 }, "eof");
        assert!(out.contains("Erro sintático em 1:1: eof"));
        assert!(out.contains("  1 | "));
        assert!(out.contains("    | ^"));
    }
}
