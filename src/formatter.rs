use crate::diagnostics;
use crate::lexer::Lexer;
use crate::parser::parser::Parser;

const INDENT_UNIT: &str = "  ";

/// Formata código-fonte Trix de forma determinística e idempotente.
///
/// Valida a sintaxe primeiro com `Lexer` e `Parser`; em caso de erro léxico ou
/// sintático, retorna o diagnóstico formatado sem modificar ou corromper o código.
pub fn format_source(source: &str) -> Result<String, String> {
    let tokens = Lexer::new(source).tokenize().map_err(|err| {
        diagnostics::format_structured_diagnostic(
            "Erro léxico",
            err.code,
            None,
            source,
            err.span,
            &err.message,
            err.hint.as_deref(),
        )
    })?;

    Parser::new(tokens).parse_program().map_err(|err| {
        diagnostics::format_structured_diagnostic(
            "Erro sintático",
            err.code,
            None,
            source,
            err.span,
            &err.message,
            err.hint.as_deref(),
        )
    })?;

    let normalized = source.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.trim().is_empty() {
        return Ok(String::new());
    }

    let mut out_lines: Vec<String> = Vec::new();
    let mut depth: usize = 0;
    let mut prev_blank = false;

    for raw_line in normalized.split('\n') {
        let (raw_code, raw_comment) = split_code_and_comment(raw_line);
        let code = normalize_code_whitespace(raw_code);
        let comment = raw_comment.map(str::trim_end).filter(|c| !c.is_empty());

        if code.is_empty() && comment.is_none() {
            if !out_lines.is_empty() && !prev_blank {
                out_lines.push(String::new());
                prev_blank = true;
            }
            continue;
        }

        prev_blank = false;

        if code.is_empty() {
            let indent = INDENT_UNIT.repeat(depth);
            out_lines.push(format!("{indent}{}", comment.unwrap()));
            continue;
        }

        let (leading_closes, after_leading_idx) = count_leading_closes(&code);
        let dedent_before = if leading_closes > 0 {
            leading_closes
        } else if starts_with_keyword(&code, "else") || starts_with_keyword(&code, "end") {
            1
        } else {
            0
        };

        let print_depth = depth.saturating_sub(dedent_before);
        let indent = INDENT_UNIT.repeat(print_depth);

        match comment {
            Some(c) => out_lines.push(format!("{indent}{code} {c}")),
            None => out_lines.push(format!("{indent}{code}")),
        }

        let remaining_delta = paren_balance_outside_strings(&code[after_leading_idx..]);
        let indent_after_kw = if ends_with_keyword_outside_strings(&code, "then")
            || ends_with_keyword_outside_strings(&code, "else")
        {
            1
        } else {
            0
        };

        let next_depth = print_depth as isize + remaining_delta + indent_after_kw;
        depth = next_depth.max(0) as usize;
    }

    while out_lines.last().is_some_and(|l| l.is_empty()) {
        out_lines.pop();
    }

    if out_lines.is_empty() {
        return Ok(String::new());
    }

    let mut result = out_lines.join("\n");
    result.push('\n');
    Ok(result)
}

/// Separa uma linha em `(codigo, comentario_opcional)` ignorando `<>` dentro de strings `'...'`.
fn split_code_and_comment(line: &str) -> (&str, Option<&str>) {
    let mut in_string = false;
    let mut escaped = false;
    let mut chars = line.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '\'' {
                in_string = false;
            }
            continue;
        }

        if ch == '\'' {
            in_string = true;
        } else if ch == '<' && chars.peek().is_some_and(|&(_, next)| next == '>') {
            return (&line[..idx], Some(&line[idx..]));
        }
    }

    (line, None)
}

/// Normaliza espaços fora de strings `'...'`: remove bordas, colapsa múltiplos
/// espaços em 1 e garante espaço após vírgula (exceto antes de `)` ou `]`).
fn normalize_code_whitespace(code: &str) -> String {
    let trimmed = code.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut out = String::with_capacity(trimmed.len());
    let mut in_string = false;
    let mut escaped = false;
    let mut pending_space = false;
    let mut after_comma = false;

    for ch in trimmed.chars() {
        if in_string {
            out.push(ch);
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '\'' {
                in_string = false;
            }
            continue;
        }

        if ch.is_whitespace() {
            pending_space = !out.is_empty();
            continue;
        }

        if (pending_space || (after_comma && ch != ')' && ch != ']')) && !out.is_empty() {
            out.push(' ');
        }
        pending_space = false;
        after_comma = ch == ',';

        if ch == '\'' {
            in_string = true;
        }
        out.push(ch);
    }

    out
}

/// Conta quantos `)` iniciais existem no início de `code` e retorna o offset logo após eles.
fn count_leading_closes(code: &str) -> (usize, usize) {
    let mut count = 0;
    let mut byte_idx = 0;
    for (i, ch) in code.char_indices() {
        if ch == ')' {
            count += 1;
            byte_idx = i + ch.len_utf8();
        } else if ch.is_whitespace() {
            continue;
        } else {
            break;
        }
    }
    (count, byte_idx)
}

/// Calcula o saldo `(` menos `)` fora de strings `'...'`.
fn paren_balance_outside_strings(code: &str) -> isize {
    let mut balance: isize = 0;
    let mut in_string = false;
    let mut escaped = false;

    for ch in code.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '\'' {
                in_string = false;
            }
            continue;
        }

        match ch {
            '\'' => in_string = true,
            '(' => balance += 1,
            ')' => balance -= 1,
            _ => {}
        }
    }

    balance
}

fn is_ident_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn starts_with_keyword(code: &str, keyword: &str) -> bool {
    if let Some(rest) = code.strip_prefix(keyword) {
        rest.chars().next().is_none_or(|ch| !is_ident_char(ch))
    } else {
        false
    }
}

/// Verifica se o último token (fora de strings `'...'`) é exatamente `keyword`.
fn ends_with_keyword_outside_strings(code: &str, keyword: &str) -> bool {
    let mut in_string = false;
    let mut escaped = false;
    let mut current_word: Option<String> = None;
    let mut last_token: Option<String> = None;

    for ch in code.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if ch == '\\' {
                escaped = true;
            } else if ch == '\'' {
                in_string = false;
                last_token = Some(String::new());
            }
            continue;
        }

        if ch == '\'' {
            if let Some(w) = current_word.take() {
                last_token = Some(w);
            }
            in_string = true;
        } else if is_ident_char(ch) {
            current_word.get_or_insert_with(String::new).push(ch);
        } else if ch.is_whitespace() {
            if let Some(w) = current_word.take() {
                last_token = Some(w);
            }
        } else {
            current_word.take();
            last_token = Some(ch.to_string());
        }
    }

    if let Some(w) = current_word.take() {
        last_token = Some(w);
    }

    last_token.as_deref() == Some(keyword)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_idempotent(input: &str) -> String {
        let once = format_source(input).expect("primeira formatação deve passar");
        let twice = format_source(&once).expect("segunda formatação deve passar");
        assert_eq!(once, twice, "format_source não é idempotente");
        once
    }

    #[test]
    fn formats_empty_and_whitespace_only() {
        assert_eq!(format_source("").unwrap(), "");
        assert_eq!(format_source("   \n\t\r\n  ").unwrap(), "");
    }

    #[test]
    fn normalizes_crlf_blank_lines_and_trailing_newline() {
        let src = "vars(\r\n  num:   a,b\r\n\r\n\r\n  num: c\r\n)";
        let expected = "vars(\n  num: a, b\n\n  num: c\n)\n";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn preserves_full_line_and_inline_comments() {
        let src = "<> topo\nvars(\n<> dentro\nnum:  x   <> inline\n)\n";
        let expected = "<> topo\nvars(\n  <> dentro\n  num: x <> inline\n)\n";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn preserves_special_chars_and_escapes_in_strings() {
        let src = "main(\nconsole:printLine('a  <>  b (not paren) \\' <> \\\\'   'c,d') <> real comment\n)";
        let expected = "main(\n  console:printLine('a  <>  b (not paren) \\' <> \\\\' 'c,d') <> real comment\n)\n";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn handles_try_catch_reopen_line() {
        let src = "\
main(
try (
console:printLine('ok')
) catch (err) (
console:printLine('err: ' err)
)
)";
        let expected = "\
main(
  try (
    console:printLine('ok')
  ) catch (err) (
    console:printLine('err: ' err)
  )
)
";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn handles_parameterized_block_and_fn_and_loops() {
        let src = "\
fn add(num: a,num: b) -> num (
return a + b
)

greet(text: name)(
for (i in 0..5) (
while (i < 3) (
console:printLine(name)
)
)
)";
        let expected = "\
fn add(num: a, num: b) -> num (
  return a + b
)

greet(text: name)(
  for (i in 0..5) (
    while (i < 3) (
      console:printLine(name)
    )
  )
)
";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn handles_inline_vs_multiline_if() {
        let src = "\
main(
for (i in 0..5) (
if i == 0 then continue
if i == 1 then
console:printLine('one') <> comentario após if
else
console:printLine('other')
end
if i == 4 then break
)
)";
        let expected = "\
main(
  for (i in 0..5) (
    if i == 0 then continue
    if i == 1 then
      console:printLine('one') <> comentario após if
    else
      console:printLine('other')
    end
    if i == 4 then break
  )
)
";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn string_ending_with_keyword_does_not_indent() {
        let src = "\
main(
throw 'then'
console:printLine('after')
)";
        let expected = "\
main(
  throw 'then'
  console:printLine('after')
)
";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn handles_else_if_chain_and_nested_multiline_else() {
        let src = "\
main(
if option == 1 then
console:printLine('1')
    else   if option == 2 then
console:printLine('2')
  else if option == 3 then <> comentario
console:printLine('3')
else
console:printLine('other')
end

if a == 1 then
console:printLine('a')
else
if b == 2 then
console:printLine('b')
end
end
)";
        let expected = "\
main(
  if option == 1 then
    console:printLine('1')
  else if option == 2 then
    console:printLine('2')
  else if option == 3 then <> comentario
    console:printLine('3')
  else
    console:printLine('other')
  end

  if a == 1 then
    console:printLine('a')
  else
    if b == 2 then
      console:printLine('b')
    end
  end
)
";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn formats_maps_and_nested_collections_idempotently() {
        let src = "\
vars(
map<text,num>: scores
list<list<num>>: matrix
list<map<text,list<num>>>: groups
)

main(
attribute:scores = map('ana' = 10,'beto' = 8)
attribute:scores = map(
'ana' = 10,
'beto' = 8,
)
attribute:matrix = [[1,2], [3,4]]
if map:has(scores,'ana') then
console:printLine('ok=' (scores['ana']))
end
map:clear(scores)
)";
        let expected = "\
vars(
  map<text, num>: scores
  list<list<num>>: matrix
  list<map<text, list<num>>>: groups
)

main(
  attribute:scores = map('ana' = 10, 'beto' = 8)
  attribute:scores = map(
    'ana' = 10,
    'beto' = 8,
  )
  attribute:matrix = [[1, 2], [3, 4]]
  if map:has(scores, 'ana') then
    console:printLine('ok=' (scores['ana']))
  end
  map:clear(scores)
)
";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }

    #[test]
    fn returns_error_on_invalid_syntax() {
        let err = format_source("vars(\n  num: x\n").unwrap_err();
        assert!(err.contains("Erro sintático"), "mensagem inesperada: {err}");

        let lex_err = format_source("main(\n  attribute:x = 'sem fechar\n)").unwrap_err();
        assert!(
            lex_err.contains("Erro léxico"),
            "mensagem inesperada: {lex_err}"
        );
    }

    #[test]
    fn formats_extern_blocks_idempotently() {
        let src = "\
extern './helper.mjs'   as   helper (
fn   clamp(num: val,num: min,num: max) -> num
async   fn fetchLabel(text: id) -> text
fn logTag(text: tag) <> sem retorno
)

extern 'node:crypto' as crypto (
fn randomUUID() -> text
)

main(
attribute:n = helper:clamp(150,0,100)
helper:logTag('ok')
)";
        let expected = "\
extern './helper.mjs' as helper (
  fn clamp(num: val, num: min, num: max) -> num
  async fn fetchLabel(text: id) -> text
  fn logTag(text: tag) <> sem retorno
)

extern 'node:crypto' as crypto (
  fn randomUUID() -> text
)

main(
  attribute:n = helper:clamp(150, 0, 100)
  helper:logTag('ok')
)
";
        let got = assert_idempotent(src);
        assert_eq!(got, expected);
    }
}
