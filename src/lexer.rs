#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TokenKind {
    // Palavras reservadas (SPEC §8)
    Vars,
    Num,
    Text,
    Char,
    Bool,
    List,
    Map,
    Struct,
    Let,
    Attribute,
    If,
    Then,
    Else,
    End,
    Or,
    And,
    Not,
    While,
    For,
    In,
    Break,
    Continue,
    Try,
    Catch,
    Throw,
    Fn,
    Return,
    Import,
    Extern,
    Async,
    Load,
    Kill,
    True,
    False,

    // Identificadores e literais
    Ident(String),
    Number(f64),
    StringLit(String), // 'texto'

    // Delimitadores e pontuação
    LParen,   // (
    RParen,   // )
    LBracket, // [
    RBracket, // ]
    Colon,    // :
    Comma,    // ,
    Pipe,     // |

    // Operadores
    Assign, // =
    EqEq,   // ==
    NotEq,  // !=
    Lt,     // <
    LtEq,   // <=
    Gt,     // >
    GtEq,   // >=
    Plus,   // +
    Minus,  // -
    Star,    // *
    Slash,   // /
    Percent, // %
    DotDot,  // ..
    Dot,     // .
    Arrow,   // ->

    // Controle
    Newline,
    Eof,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
    pub line: usize,
    pub col: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LexError {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
    pub line: usize,
    pub col: usize,
}

pub struct Lexer<'a> {
    source: &'a str,
    base_offset: usize,
    pos: usize, // offset em bytes UTF-8 relativo a `source`
    line: usize,
    col: usize, // coluna visual (em caracteres)
}

impl<'a> Lexer<'a> {
    pub fn new(source: &'a str) -> Self {
        Self::new_with_offset(source, 0)
    }

    pub fn new_with_offset(source: &'a str, base_offset: usize) -> Self {
        Self {
            source,
            base_offset,
            pos: 0,
            line: 1,
            col: 1,
        }
    }

    pub fn tokenize(&mut self) -> Result<Vec<Token>, LexError> {
        let mut tokens = Vec::new();

        while let Some(ch) = self.peek() {
            let start = self.pos;
            let line = self.line;
            let col = self.col;

            match ch {
                // Espaços e tabs (ignora)
                ' ' | '\t' | '\r' => {
                    self.advance();
                }

                // Quebra de linha
                '\n' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::Newline, start, line, col));
                }

                // Comentário <> até o fim da linha (ou operador < / <=)
                '<' => {
                    if self.peek_next() == Some('>') {
                        self.advance(); // '<'
                        self.advance(); // '>'
                        while let Some(c) = self.peek() {
                            if c == '\n' {
                                // Não consome o '\n' aqui: o próximo ciclo do loop
                                // registra Newline com line/col exatos.
                                break;
                            }
                            self.advance();
                        }
                    } else if self.peek_next() == Some('=') {
                        self.advance();
                        self.advance();
                        tokens.push(self.make_token(TokenKind::LtEq, start, line, col));
                    } else {
                        self.advance();
                        tokens.push(self.make_token(TokenKind::Lt, start, line, col));
                    }
                }

                // Operadores > e >=
                '>' => {
                    self.advance();
                    if self.peek() == Some('=') {
                        self.advance();
                        tokens.push(self.make_token(TokenKind::GtEq, start, line, col));
                    } else {
                        tokens.push(self.make_token(TokenKind::Gt, start, line, col));
                    }
                }

                // = e ==
                '=' => {
                    self.advance();
                    if self.peek() == Some('=') {
                        self.advance();
                        tokens.push(self.make_token(TokenKind::EqEq, start, line, col));
                    } else {
                        tokens.push(self.make_token(TokenKind::Assign, start, line, col));
                    }
                }

                // !=
                '!' => {
                    self.advance();
                    if self.peek() == Some('=') {
                        self.advance();
                        tokens.push(self.make_token(TokenKind::NotEq, start, line, col));
                    } else {
                        return Err(LexError {
                            code: "E001",
                            message: "Caractere inesperado '!' (esperado '!=')".to_string(),
                            hint: Some(
                                "Use '!=' para comparação de diferença ou 'not' para negação lógica."
                                    .to_string(),
                            ),
                            span: self.make_span(start, self.pos),
                            line,
                            col,
                        });
                    }
                }

                // Delimitadores e aritmética
                '(' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::LParen, start, line, col));
                }
                ')' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::RParen, start, line, col));
                }
                '[' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::LBracket, start, line, col));
                }
                ']' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::RBracket, start, line, col));
                }
                ':' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::Colon, start, line, col));
                }
                ',' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::Comma, start, line, col));
                }
                '|' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::Pipe, start, line, col));
                }
                '+' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::Plus, start, line, col));
                }
                '-' => {
                    self.advance();
                    if self.peek() == Some('>') {
                        self.advance();
                        tokens.push(self.make_token(TokenKind::Arrow, start, line, col));
                    } else {
                        tokens.push(self.make_token(TokenKind::Minus, start, line, col));
                    }
                }
                '*' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::Star, start, line, col));
                }
                '/' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::Slash, start, line, col));
                }
                '%' => {
                    self.advance();
                    tokens.push(self.make_token(TokenKind::Percent, start, line, col));
                }
                '.' => {
                    self.advance();
                    if self.peek() == Some('.') {
                        self.advance();
                        tokens.push(self.make_token(TokenKind::DotDot, start, line, col));
                    } else {
                        tokens.push(self.make_token(TokenKind::Dot, start, line, col));
                    }
                }

                // Aspas duplas não suportadas em Trix
                '"' => {
                    self.advance();
                    return Err(LexError {
                        code: "E002",
                        message: "Aspas duplas '\"' não são suportadas em Trix".to_string(),
                        hint: Some("Use aspas simples '...' para strings em Trix.".to_string()),
                        span: self.make_span(start, self.pos),
                        line,
                        col,
                    });
                }

                // Strings com aspas simples '...'
                '\'' => {
                    let s = self.read_string(start, line, col)?;
                    tokens.push(self.make_token(TokenKind::StringLit(s), start, line, col));
                }

                // Números (IEEE 754 f64, compatível com JS)
                c if c.is_ascii_digit() => {
                    let num = self.read_number(start, line, col)?;
                    tokens.push(self.make_token(TokenKind::Number(num), start, line, col));
                }

                // Identificadores Unicode + palavras reservadas em ASCII
                c if c.is_alphabetic() || c == '_' => {
                    let ident = self.read_ident();
                    let kind = match ident.as_str() {
                        "vars" => TokenKind::Vars,
                        "num" => TokenKind::Num,
                        "text" => TokenKind::Text,
                        "char" => TokenKind::Char,
                        "bool" => TokenKind::Bool,
                        "list" => TokenKind::List,
                        "map" => TokenKind::Map,
                        "struct" => TokenKind::Struct,
                        "let" => TokenKind::Let,
                        "attribute" => TokenKind::Attribute,
                        "if" => TokenKind::If,
                        "then" => TokenKind::Then,
                        "else" => TokenKind::Else,
                        "end" => TokenKind::End,
                        "or" => TokenKind::Or,
                        "and" => TokenKind::And,
                        "not" => TokenKind::Not,
                        "while" => TokenKind::While,
                        "for" => TokenKind::For,
                        "in" => TokenKind::In,
                        "break" => TokenKind::Break,
                        "continue" => TokenKind::Continue,
                        "try" => TokenKind::Try,
                        "catch" => TokenKind::Catch,
                        "throw" => TokenKind::Throw,
                        "fn" => TokenKind::Fn,
                        "return" => TokenKind::Return,
                        "import" => TokenKind::Import,
                        "extern" => TokenKind::Extern,
                        "async" => TokenKind::Async,
                        "load" => TokenKind::Load,
                        "kill" => TokenKind::Kill,
                        "true" => TokenKind::True,
                        "false" => TokenKind::False,
                        _ => TokenKind::Ident(ident),
                    };
                    tokens.push(self.make_token(kind, start, line, col));
                }

                other => {
                    self.advance();
                    let hint = match other {
                        '{' | '}' => Some(
                            "Trix não usa chaves '{ ... }'; use parênteses '(...)' para blocos ou 'map(chave = valor)' para mapas."
                                .to_string(),
                        ),
                        ';' => Some(
                            "Trix não usa ';'; separe instruções com quebra de linha ou '|'."
                                .to_string(),
                        ),
                        _ => None,
                    };
                    return Err(LexError {
                        code: "E001",
                        message: format!("Caractere inválido: '{other}'"),
                        hint,
                        span: self.make_span(start, self.pos),
                        line,
                        col,
                    });
                }
            }
        }

        tokens.push(Token {
            kind: TokenKind::Eof,
            span: self.make_span(self.pos, self.pos),
            line: self.line,
            col: self.col,
        });

        Ok(tokens)
    }

    fn make_span(&self, start: usize, end: usize) -> Span {
        Span {
            start: self.base_offset + start,
            end: self.base_offset + end,
        }
    }

    fn make_token(&self, kind: TokenKind, start: usize, line: usize, col: usize) -> Token {
        Token {
            kind,
            span: self.make_span(start, self.pos),
            line,
            col,
        }
    }

    fn peek(&self) -> Option<char> {
        self.source[self.pos..].chars().next()
    }

    fn peek_next(&self) -> Option<char> {
        let mut iter = self.source[self.pos..].chars();
        iter.next()?;
        iter.next()
    }

    fn advance(&mut self) -> Option<char> {
        let ch = self.peek()?;
        self.pos += ch.len_utf8();
        if ch == '\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        Some(ch)
    }

    fn read_string(
        &mut self,
        start: usize,
        start_line: usize,
        start_col: usize,
    ) -> Result<String, LexError> {
        self.advance(); // consome '\'' de abertura
        let mut out = String::new();

        while let Some(ch) = self.peek() {
            if ch == '\n' {
                return Err(LexError {
                    code: "E003",
                    message: "Quebra de linha literal não permitida em string (use '\\n')"
                        .to_string(),
                    hint: Some("Feche a string com ' antes da quebra de linha ou use '\\n'.".to_string()),
                    span: self.make_span(start, self.pos),
                    line: self.line,
                    col: self.col,
                });
            }

            let esc_start = self.pos;
            let esc_line = self.line;
            let esc_col = self.col;
            self.advance();

            match ch {
                '\'' => return Ok(out),
                '\\' => match self.advance() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some('\'') => out.push('\''),
                    Some('\\') => out.push('\\'),
                    Some(other) => {
                        return Err(LexError {
                            code: "E001",
                            message: format!("Escape desconhecido: '\\{other}'"),
                            hint: None,
                            span: self.make_span(esc_start, self.pos),
                            line: esc_line,
                            col: esc_col,
                        });
                    }
                    None => {
                        return Err(LexError {
                            code: "E003",
                            message: "Escape incompleto no fim da string".to_string(),
                            hint: Some("Feche a string com ' (aspas simples).".to_string()),
                            span: self.make_span(esc_start, self.pos),
                            line: esc_line,
                            col: esc_col,
                        });
                    }
                },
                other => out.push(other),
            }
        }

        Err(LexError {
            code: "E003",
            message: format!(
                "String não fechada (aberta em {}:{}, EOF em {}:{})",
                start_line, start_col, self.line, self.col
            ),
            hint: Some("Feche a string com ' (aspas simples).".to_string()),
            span: self.make_span(start, self.pos),
            line: start_line,
            col: start_col,
        })
    }

    fn read_number(
        &mut self,
        start: usize,
        start_line: usize,
        start_col: usize,
    ) -> Result<f64, LexError> {
        let mut seen_dot = false;

        while let Some(ch) = self.peek() {
            if ch.is_ascii_digit() {
                self.advance();
            } else if ch == '.' && !seen_dot {
                // Para antes de '..' para tokenizar intervalos como `0..10`
                if self.peek_next() == Some('.') {
                    break;
                }
                // Rejeita formato incompleto tipo "12."
                if !matches!(self.peek_next(), Some(d) if d.is_ascii_digit()) {
                    self.advance();
                    return Err(LexError {
                        code: "E001",
                        message: "Número decimal incompleto (esperado dígito após '.')"
                            .to_string(),
                        hint: None,
                        span: self.make_span(start, self.pos),
                        line: start_line,
                        col: start_col,
                    });
                }
                seen_dot = true;
                self.advance();
            } else if ch == '.' && seen_dot {
                // Para antes de '..' para tokenizar intervalos como `0.5..10.5`
                if self.peek_next() == Some('.') {
                    break;
                }
                // Rejeita múltiplos pontos decimais tipo "12.34.56"
                self.advance();
                return Err(LexError {
                    code: "E001",
                    message: "Número inválido: múltiplos pontos decimais".to_string(),
                    hint: None,
                    span: self.make_span(start, self.pos),
                    line: start_line,
                    col: start_col,
                });
            } else {
                break;
            }
        }

        let raw = &self.source[start..self.pos];
        raw.parse::<f64>().map_err(|_| LexError {
            code: "E001",
            message: format!("Número inválido: '{raw}'"),
            hint: None,
            span: self.make_span(start, self.pos),
            line: start_line,
            col: start_col,
        })
    }

    fn read_ident(&mut self) -> String {
        let mut out = String::new();
        while let Some(ch) = self.peek() {
            if ch.is_alphanumeric() || ch == '_' {
                out.push(ch);
                self.advance();
            } else {
                break;
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(src: &str) -> Vec<TokenKind> {
        Lexer::new(src)
            .tokenize()
            .unwrap()
            .into_iter()
            .map(|t| t.kind)
            .collect()
    }

    #[test]
    fn keywords_and_operators() {
        assert_eq!(
            kinds("vars attribute == != <= >= 10.5 'Hello'"),
            vec![
                TokenKind::Vars,
                TokenKind::Attribute,
                TokenKind::EqEq,
                TokenKind::NotEq,
                TokenKind::LtEq,
                TokenKind::GtEq,
                TokenKind::Number(10.5),
                TokenKind::StringLit("Hello".into()),
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn comment_preserves_newline_col() {
        let tokens = Lexer::new("<> hi\nx").tokenize().unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Newline);
        assert_eq!(tokens[0].line, 1);
        assert_eq!(tokens[0].col, 6);
    }

    #[test]
    fn unicode_ident_works() {
        assert_eq!(
            kinds("usuário"),
            vec![TokenKind::Ident("usuário".into()), TokenKind::Eof]
        );
    }

    #[test]
    fn errors_on_bad_input() {
        let e_at = Lexer::new("@").tokenize().unwrap_err();
        assert_eq!(e_at.code, "E001");
        assert!(e_at.hint.is_none());

        let e_brace = Lexer::new("{").tokenize().unwrap_err();
        assert_eq!(e_brace.code, "E001");
        assert!(e_brace.hint.as_deref().unwrap().contains("(...)"));
        assert!(e_brace.hint.as_deref().unwrap().contains("map(chave = valor)"));

        let e_rbrace = Lexer::new("}").tokenize().unwrap_err();
        assert_eq!(e_rbrace.code, "E001");
        assert!(e_rbrace.hint.as_deref().unwrap().contains("(...)"));
        assert!(e_rbrace.hint.as_deref().unwrap().contains("map(chave = valor)"));

        let e_semi = Lexer::new(";").tokenize().unwrap_err();
        assert_eq!(e_semi.code, "E001");
        assert!(e_semi.hint.as_deref().unwrap().contains("|"));

        let e_dquote = Lexer::new("\"hi\"").tokenize().unwrap_err();
        assert_eq!(e_dquote.code, "E002");
        assert!(e_dquote.hint.as_deref().unwrap().contains("'...'"));

        let e_unclosed = Lexer::new("'Hello").tokenize().unwrap_err();
        assert_eq!(e_unclosed.code, "E003");
        assert!(e_unclosed.hint.as_deref().unwrap().contains("'"));

        assert_eq!(Lexer::new("'Hello\\q'").tokenize().unwrap_err().code, "E001");
        assert_eq!(
            Lexer::new("'Hello\nWorld'").tokenize().unwrap_err().code,
            "E003"
        );
    }

    #[test]
    fn test_span_in_bytes_with_unicode() {
        let src = "usuário x";
        let tokens = Lexer::new(src).tokenize().unwrap();
        // "usuário" tem 7 chars mas 8 bytes em UTF-8
        assert_eq!(&src[tokens[0].span.start..tokens[0].span.end], "usuário");
        assert_eq!(tokens[0].span.end, 8);
        assert_eq!(&src[tokens[1].span.start..tokens[1].span.end], "x");
    }

    #[test]
    fn test_invalid_numbers() {
        assert!(Lexer::new("12.34.56").tokenize().is_err());
        assert!(Lexer::new("12.").tokenize().is_err());
    }

    #[test]
    fn test_line_and_column_multiline() {
        let src = "<> ok\nvars(\n  num: x\n)";
        let tokens = Lexer::new(src).tokenize().unwrap();
        let num_tok = tokens.iter().find(|t| t.kind == TokenKind::Num).unwrap();
        assert_eq!(num_tok.line, 3);
        assert_eq!(num_tok.col, 3);
    }

    #[test]
    fn not_and_percent_tokens() {
        assert_eq!(
            kinds("not flag 10 % 3"),
            vec![
                TokenKind::Not,
                TokenKind::Ident("flag".into()),
                TokenKind::Number(10.0),
                TokenKind::Percent,
                TokenKind::Number(3.0),
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn loop_keywords_and_range_tokens() {
        assert_eq!(
            kinds("while for i in 0..10 break continue"),
            vec![
                TokenKind::While,
                TokenKind::For,
                TokenKind::Ident("i".into()),
                TokenKind::In,
                TokenKind::Number(0.0),
                TokenKind::DotDot,
                TokenKind::Number(10.0),
                TokenKind::Break,
                TokenKind::Continue,
                TokenKind::Eof,
            ]
        );
        assert_eq!(
            kinds("0.5..10.5"),
            vec![
                TokenKind::Number(0.5),
                TokenKind::DotDot,
                TokenKind::Number(10.5),
                TokenKind::Eof,
            ]
        );
        assert_eq!(kinds("."), vec![TokenKind::Dot, TokenKind::Eof]);
    }

    #[test]
    fn struct_and_dot_tokens() {
        assert_eq!(
            kinds("struct User( text: name ) user.name users[0].age 0..10"),
            vec![
                TokenKind::Struct,
                TokenKind::Ident("User".into()),
                TokenKind::LParen,
                TokenKind::Text,
                TokenKind::Colon,
                TokenKind::Ident("name".into()),
                TokenKind::RParen,
                TokenKind::Ident("user".into()),
                TokenKind::Dot,
                TokenKind::Ident("name".into()),
                TokenKind::Ident("users".into()),
                TokenKind::LBracket,
                TokenKind::Number(0.0),
                TokenKind::RBracket,
                TokenKind::Dot,
                TokenKind::Ident("age".into()),
                TokenKind::Number(0.0),
                TokenKind::DotDot,
                TokenKind::Number(10.0),
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn fn_return_and_arrow_tokens() {
        assert_eq!(
            kinds("fn add(num: a) -> num ( return a - 1 )"),
            vec![
                TokenKind::Fn,
                TokenKind::Ident("add".into()),
                TokenKind::LParen,
                TokenKind::Num,
                TokenKind::Colon,
                TokenKind::Ident("a".into()),
                TokenKind::RParen,
                TokenKind::Arrow,
                TokenKind::Num,
                TokenKind::LParen,
                TokenKind::Return,
                TokenKind::Ident("a".into()),
                TokenKind::Minus,
                TokenKind::Number(1.0),
                TokenKind::RParen,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn list_and_bracket_tokens() {
        assert_eq!(
            kinds("list<num>: scores = [1, 2, 3] scores[0] list:push(scores, 4)"),
            vec![
                TokenKind::List,
                TokenKind::Lt,
                TokenKind::Num,
                TokenKind::Gt,
                TokenKind::Colon,
                TokenKind::Ident("scores".into()),
                TokenKind::Assign,
                TokenKind::LBracket,
                TokenKind::Number(1.0),
                TokenKind::Comma,
                TokenKind::Number(2.0),
                TokenKind::Comma,
                TokenKind::Number(3.0),
                TokenKind::RBracket,
                TokenKind::Ident("scores".into()),
                TokenKind::LBracket,
                TokenKind::Number(0.0),
                TokenKind::RBracket,
                TokenKind::List,
                TokenKind::Colon,
                TokenKind::Ident("push".into()),
                TokenKind::LParen,
                TokenKind::Ident("scores".into()),
                TokenKind::Comma,
                TokenKind::Number(4.0),
                TokenKind::RParen,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn import_token_and_base_offset() {
        let src = "import './utils.txr'";
        let base = 100;
        let tokens = Lexer::new_with_offset(src, base).tokenize().unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Import);
        assert_eq!(tokens[0].span, Span { start: 100, end: 106 });
        assert_eq!(tokens[1].kind, TokenKind::StringLit("./utils.txr".into()));
        assert_eq!(tokens[1].span, Span { start: 107, end: 120 });
        assert_eq!(tokens[2].kind, TokenKind::Eof);
        assert_eq!(tokens[2].span, Span { start: 120, end: 120 });

        let err = Lexer::new_with_offset("  @", base).tokenize().unwrap_err();
        assert_eq!(err.span, Span { start: 102, end: 103 });
    }

    #[test]
    fn map_and_nested_angle_bracket_tokens() {
        assert_eq!(
            kinds("map<text, list<num>>: m = map('a' = [1]) map:len(m)"),
            vec![
                TokenKind::Map,
                TokenKind::Lt,
                TokenKind::Text,
                TokenKind::Comma,
                TokenKind::List,
                TokenKind::Lt,
                TokenKind::Num,
                TokenKind::Gt,
                TokenKind::Gt,
                TokenKind::Colon,
                TokenKind::Ident("m".into()),
                TokenKind::Assign,
                TokenKind::Map,
                TokenKind::LParen,
                TokenKind::StringLit("a".into()),
                TokenKind::Assign,
                TokenKind::LBracket,
                TokenKind::Number(1.0),
                TokenKind::RBracket,
                TokenKind::RParen,
                TokenKind::Map,
                TokenKind::Colon,
                TokenKind::Ident("len".into()),
                TokenKind::LParen,
                TokenKind::Ident("m".into()),
                TokenKind::RParen,
                TokenKind::Eof,
            ]
        );
        assert_eq!(
            kinds("list<list<num>>"),
            vec![
                TokenKind::List,
                TokenKind::Lt,
                TokenKind::List,
                TokenKind::Lt,
                TokenKind::Num,
                TokenKind::Gt,
                TokenKind::Gt,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn try_catch_throw_tokens() {
        assert_eq!(
            kinds("try ( throw 'boom' ) catch (err) ( )"),
            vec![
                TokenKind::Try,
                TokenKind::LParen,
                TokenKind::Throw,
                TokenKind::StringLit("boom".into()),
                TokenKind::RParen,
                TokenKind::Catch,
                TokenKind::LParen,
                TokenKind::Ident("err".into()),
                TokenKind::RParen,
                TokenKind::LParen,
                TokenKind::RParen,
                TokenKind::Eof,
            ]
        );
    }

    #[test]
    fn extern_and_async_tokens_with_contextual_as() {
        assert_eq!(
            kinds("extern './helper.mjs' as helper ( async fn fetchLabel(text: id) -> text )"),
            vec![
                TokenKind::Extern,
                TokenKind::StringLit("./helper.mjs".into()),
                TokenKind::Ident("as".into()),
                TokenKind::Ident("helper".into()),
                TokenKind::LParen,
                TokenKind::Async,
                TokenKind::Fn,
                TokenKind::Ident("fetchLabel".into()),
                TokenKind::LParen,
                TokenKind::Text,
                TokenKind::Colon,
                TokenKind::Ident("id".into()),
                TokenKind::RParen,
                TokenKind::Arrow,
                TokenKind::Text,
                TokenKind::RParen,
                TokenKind::Eof,
            ]
        );
    }
}
