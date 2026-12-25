use std::fmt::Write;

use crate::lexer::Span;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub code: String,
    pub file: String,
    pub line: usize,
    pub column: usize,
    pub message: String,
    pub hint: Option<String>,
}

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
    format_diagnostic_inner(kind, None, None, source, span, message, None)
}

/// Formata um diagnóstico legível com `{file_path}:{linha}:{coluna}`, trecho de código e marcador `^~~~`.
pub fn format_diagnostic_in_file(
    kind: &str,
    file_path: &str,
    source: &str,
    span: Span,
    message: &str,
) -> String {
    format_diagnostic_inner(kind, None, Some(file_path), source, span, message, None)
}

/// Formata um diagnóstico estruturado com código `E0xx` e `hint:` opcional.
pub fn format_structured_diagnostic(
    kind: &str,
    code: &str,
    file_path: Option<&str>,
    source: &str,
    span: Span,
    message: &str,
    hint: Option<&str>,
) -> String {
    format_diagnostic_inner(kind, Some(code), file_path, source, span, message, hint)
}

fn format_diagnostic_inner(
    kind: &str,
    code: Option<&str>,
    file_path: Option<&str>,
    source: &str,
    span: Span,
    message: &str,
    hint: Option<&str>,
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

    let mut out = match code {
        Some(c) => format!(
            "{kind} [{c}] em {location}: {message}\n  {line_num} | {line_text}\n  {pad} | {spaces}{marker}"
        ),
        None => format!(
            "{kind} em {location}: {message}\n  {line_num} | {line_text}\n  {pad} | {spaces}{marker}"
        ),
    };

    if let Some(h) = hint {
        let _ = write!(out, "\n  hint: {h}");
    }

    out
}

fn push_json_string(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x08' => out.push_str("\\b"),
            '\x0c' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", c as u32);
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Serializa o resultado de `trix check --json` manualmente (zero dependências externas).
pub fn serialize_check_json(ok: bool, file: &str, diagnostics: &[Diagnostic]) -> String {
    let mut out = String::from("{\"ok\":");
    out.push_str(if ok { "true" } else { "false" });
    out.push_str(",\"file\":");
    push_json_string(&mut out, file);
    out.push_str(",\"diagnostics\":[");

    for (idx, d) in diagnostics.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str("{\"code\":");
        push_json_string(&mut out, &d.code);
        out.push_str(",\"file\":");
        push_json_string(&mut out, &d.file);
        let _ = write!(out, ",\"line\":{},\"column\":{},\"message\":", d.line, d.column);
        push_json_string(&mut out, &d.message);
        out.push_str(",\"hint\":");
        match d.hint.as_deref() {
            Some(h) => push_json_string(&mut out, h),
            None => out.push_str("null"),
        }
        out.push('}');
    }

    out.push_str("]}");
    out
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

    #[test]
    fn formats_structured_diagnostic_with_and_without_hint() {
        let src = "x = 5";
        let with_hint = format_structured_diagnostic(
            "Erro sintático",
            "E010",
            Some("app.txr"),
            src,
            Span { start: 0, end: 3 },
            "atribuição sem attribute:",
            Some("Use 'attribute:x = ...' para atribuir valores em Trix."),
        );
        assert_eq!(
            with_hint,
            "Erro sintático [E010] em app.txr:1:1: atribuição sem attribute:\n  1 | x = 5\n    | ^~~\n  hint: Use 'attribute:x = ...' para atribuir valores em Trix."
        );

        let without_hint = format_structured_diagnostic(
            "Erro léxico",
            "E001",
            None,
            "@",
            Span { start: 0, end: 1 },
            "inválido",
            None,
        );
        assert_eq!(
            without_hint,
            "Erro léxico [E001] em 1:1: inválido\n  1 | @\n    | ^"
        );
    }

    #[test]
    fn serializes_check_json_with_escapes_and_null_hint() {
        let ok_json = serialize_check_json(true, "main.txr", &[]);
        assert_eq!(ok_json, "{\"ok\":true,\"file\":\"main.txr\",\"diagnostics\":[]}");

        let diags = vec![
            Diagnostic {
                code: "E002".to_string(),
                file: "a\\b\"c.txr".to_string(),
                line: 2,
                column: 5,
                message: "linha\n\r\t\x08\x0c\x01".to_string(),
                hint: Some("use '...'".to_string()),
            },
            Diagnostic {
                code: "E012".to_string(),
                file: "main.txr".to_string(),
                line: 10,
                column: 3,
                message: "erro".to_string(),
                hint: None,
            },
        ];
        let err_json = serialize_check_json(false, "main.txr", &diags);
        assert_eq!(
            err_json,
            "{\"ok\":false,\"file\":\"main.txr\",\"diagnostics\":[{\"code\":\"E002\",\"file\":\"a\\\\b\\\"c.txr\",\"line\":2,\"column\":5,\"message\":\"linha\\n\\r\\t\\b\\f\\u0001\",\"hint\":\"use '...'\"},{\"code\":\"E012\",\"file\":\"main.txr\",\"line\":10,\"column\":3,\"message\":\"erro\",\"hint\":null}]}"
        );
    }
}
