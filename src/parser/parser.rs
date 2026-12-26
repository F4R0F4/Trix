use crate::lexer::{Span, Token, TokenKind};
use crate::parser::ast::*;

#[derive(Debug, Clone, PartialEq)]
pub struct ParseError {
    pub code: &'static str,
    pub message: String,
    pub hint: Option<String>,
    pub span: Span,
    pub line: usize,
    pub col: usize,
}

pub struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    pub fn new(tokens: Vec<Token>) -> Self {
        Self { tokens, pos: 0 }
    }

    pub fn parse_program(&mut self) -> Result<Program, ParseError> {
        let mut items = Vec::new();
        self.skip_newlines();

        while !self.is_eof() {
            match self.peek_kind() {
                TokenKind::Import => items.push(self.parse_import()?),
                TokenKind::Extern => {
                    items.push(TopLevelItem::ExternBlock(self.parse_extern_block()?))
                }
                TokenKind::Vars => items.push(TopLevelItem::VarsBlock(self.parse_vars_block()?)),
                TokenKind::Struct => {
                    items.push(TopLevelItem::StructDef(self.parse_struct_def()?))
                }
                TokenKind::Fn => items.push(TopLevelItem::FnDef(self.parse_fn_def()?)),
                TokenKind::Ident(_) if self.peek_next_is(&TokenKind::LParen) => {
                    items.push(TopLevelItem::Block(self.parse_block_def()?));
                }
                _ => {
                    items.push(TopLevelItem::Stmt(self.parse_stmt()?));
                }
            }
            self.skip_newlines();
        }

        Ok(Program { items })
    }

    // import './caminho.txr'
    fn parse_import(&mut self) -> Result<TopLevelItem, ParseError> {
        let start = self.expect(&TokenKind::Import, "Esperado 'import'")?.span.start;
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::StringLit(path) => {
                self.advance();
                Ok(TopLevelItem::Import {
                    path,
                    span: Span {
                        start,
                        end: tok.span.end,
                    },
                })
            }
            other => Err(ParseError {
                code: "E012",
                message: format!(
                    "Esperado caminho em string após 'import' (encontrado {:?})",
                    other
                ),
                hint: None,
                span: tok.span,
                line: tok.line,
                col: tok.col,
            }),
        }
    }

    // extern './helper.mjs' as helper ( fn foo(num: x) -> num ... )
    fn parse_extern_block(&mut self) -> Result<ExternDef, ParseError> {
        let start = self
            .expect(&TokenKind::Extern, "Esperado 'extern'")?
            .span
            .start;
        let spec_tok = self.peek().clone();
        let specifier = match spec_tok.kind {
            TokenKind::StringLit(s) => {
                self.advance();
                if s.trim().is_empty() {
                    return Err(ParseError {
                        code: "E012",
                        message: "O caminho/pacote em 'extern' não pode ser vazio".to_string(),
                        hint: Some(
                            "Informe um caminho relativo (ex.: './helper.mjs') ou pacote/módulo Node (ex.: 'node:crypto')."
                                .to_string(),
                        ),
                        span: spec_tok.span,
                        line: spec_tok.line,
                        col: spec_tok.col,
                    });
                }
                s
            }
            other => {
                return Err(ParseError {
                    code: "E012",
                    message: format!(
                        "Esperado caminho/pacote em string após 'extern' (encontrado {:?})",
                        other
                    ),
                    hint: Some(
                        "Use aspas simples: extern './helper.mjs' as helper ( ... ).".to_string(),
                    ),
                    span: spec_tok.span,
                    line: spec_tok.line,
                    col: spec_tok.col,
                });
            }
        };

        let as_tok = self.peek().clone();
        match &as_tok.kind {
            TokenKind::Ident(word) if word == "as" => {
                self.advance();
            }
            TokenKind::Newline => {
                self.skip_newlines();
                let next_tok = self.peek().clone();
                match &next_tok.kind {
                    TokenKind::Ident(word) if word == "as" => {
                        self.advance();
                    }
                    other => {
                        return Err(ParseError {
                            code: "E012",
                            message: format!(
                                "Esperado 'as' após o especificador em 'extern' (encontrado {:?})",
                                other
                            ),
                            hint: Some(
                                "Sintaxe esperada: extern './helper.mjs' as helper ( ... )."
                                    .to_string(),
                            ),
                            span: next_tok.span,
                            line: next_tok.line,
                            col: next_tok.col,
                        });
                    }
                }
            }
            TokenKind::StringLit(_) | TokenKind::LParen | TokenKind::Ident(_) | TokenKind::Plus => {
                return Err(ParseError {
                    code: "E012",
                    message: format!(
                        "Esperado 'as' após o especificador em 'extern' (encontrado {:?}); interpolação não é permitida no especificador",
                        as_tok.kind
                    ),
                    hint: Some(
                        "Use uma string simples literal sem interpolação, ex.: extern './helper.mjs' as helper ( ... )."
                            .to_string(),
                    ),
                    span: as_tok.span,
                    line: as_tok.line,
                    col: as_tok.col,
                });
            }
            other => {
                return Err(ParseError {
                    code: "E012",
                    message: format!(
                        "Esperado 'as' após o especificador em 'extern' (encontrado {:?})",
                        other
                    ),
                    hint: Some(
                        "Sintaxe esperada: extern './helper.mjs' as helper ( ... ).".to_string(),
                    ),
                    span: as_tok.span,
                    line: as_tok.line,
                    col: as_tok.col,
                });
            }
        }

        self.skip_newlines();
        let alias = match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.advance();
                name
            }
            TokenKind::List => {
                self.advance();
                "list".to_string()
            }
            TokenKind::Map => {
                self.advance();
                "map".to_string()
            }
            TokenKind::Text => {
                self.advance();
                "text".to_string()
            }
            _ => self.expect_ident("Esperado alias após 'as' em 'extern'")?,
        };
        self.skip_newlines();
        self.expect(&TokenKind::LParen, "Esperado '(' abrindo bloco 'extern'")?;
        self.skip_newlines();

        let mut items = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.is_eof() {
            let fn_start = self.peek().span.start;
            let is_async = self.match_kind(&TokenKind::Async);
            if is_async {
                self.skip_newlines();
                self.expect(
                    &TokenKind::Fn,
                    "Esperado 'fn' após 'async' em bloco 'extern'",
                )?;
            } else {
                self.expect(
                    &TokenKind::Fn,
                    "Esperado 'fn' ou 'async fn' em bloco 'extern'",
                )?;
            }
            let name = self.expect_ident("Esperado nome da função em bloco 'extern'")?;
            self.skip_newlines();
            self.expect(
                &TokenKind::LParen,
                "Esperado '(' após nome da função em 'extern'",
            )?;
            self.skip_newlines();

            let params = if !self.check(&TokenKind::RParen) {
                self.parse_typed_params()?
            } else {
                Vec::new()
            };
            self.expect(
                &TokenKind::RParen,
                "Esperado ')' fechando parâmetros da função em 'extern'",
            )?;

            self.skip_newlines();
            let return_type = if self.match_kind(&TokenKind::Arrow) {
                self.skip_newlines();
                Some(self.parse_var_type("Tipo de retorno inválido em 'extern'")?)
            } else {
                None
            };
            let fn_end = self.previous().span.end;
            items.push(ExternFnDef {
                is_async,
                name,
                params,
                return_type,
                span: Span {
                    start: fn_start,
                    end: fn_end,
                },
            });
            self.skip_newlines();
        }

        let end = self
            .expect(&TokenKind::RParen, "Esperado ')' fechando bloco 'extern'")?
            .span
            .end;
        Ok(ExternDef {
            specifier,
            alias,
            items,
            span: Span { start, end },
        })
    }

    // vars( num: \n v1, \n v2 ... )
    fn parse_vars_block(&mut self) -> Result<Vec<VarDecl>, ParseError> {
        self.expect(&TokenKind::Vars, "Esperado 'vars'")?;
        self.expect(&TokenKind::LParen, "Esperado '(' após 'vars'")?;
        let (decls, _) = self.parse_var_decls_body("vars", "Tipo inválido em vars")?;
        Ok(decls)
    }

    // struct Nome( tipo: campo1, campo2 ... )
    fn parse_struct_def(&mut self) -> Result<StructDef, ParseError> {
        let start = self.expect(&TokenKind::Struct, "Esperado 'struct'")?.span.start;
        let name = self.expect_ident("Esperado nome da struct")?;
        self.skip_newlines();
        self.expect(&TokenKind::LParen, "Esperado '(' após nome da struct")?;
        let (fields, end) = self.parse_var_decls_body("struct", "Tipo inválido em struct")?;
        Ok(StructDef {
            name,
            fields,
            span: Span { start, end },
        })
    }

    fn parse_var_decls_body(
        &mut self,
        label: &str,
        type_err: &str,
    ) -> Result<(Vec<VarDecl>, usize), ParseError> {
        self.skip_newlines();

        let mut decls = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.is_eof() {
            let start = self.peek().span.start;
            let var_type = self.parse_var_type(type_err)?;

            self.expect(&TokenKind::Colon, "Esperado ':' após o tipo")?;
            self.skip_newlines();

            let mut names = vec![self.expect_ident("Esperado nome de variável")?];
            while self.match_kind(&TokenKind::Comma) {
                self.skip_newlines();
                names.push(self.expect_ident("Esperado nome de variável após ','")?);
            }

            let end = self.previous().span.end;
            decls.push(VarDecl {
                var_type,
                names,
                span: Span { start, end },
            });
            self.skip_newlines();
        }

        let end = self
            .expect(
                &TokenKind::RParen,
                &format!("Esperado ')' fechando bloco '{label}'"),
            )?
            .span
            .end;
        Ok((decls, end))
    }

    // nome( stmt* )  OU  nome(tipo: p1, tipo: p2)( stmt* )
    fn parse_block_def(&mut self) -> Result<BlockDef, ParseError> {
        let start = self.peek().span.start;
        let name = self.expect_ident("Esperado nome do bloco")?;
        self.expect(&TokenKind::LParen, "Esperado '(' após nome do bloco")?;
        self.skip_newlines();

        let is_module_call = matches!(self.peek_at(1).map(|t| &t.kind), Some(TokenKind::Colon))
            && matches!(self.peek_at(2).map(|t| &t.kind), Some(TokenKind::Ident(_)))
            && matches!(self.peek_at(3).map(|t| &t.kind), Some(TokenKind::LParen));

        let is_param_start = match self.peek_kind() {
            TokenKind::Num | TokenKind::Char | TokenKind::Bool => true,
            TokenKind::Text | TokenKind::List | TokenKind::Map => !is_module_call,
            TokenKind::Ident(_) => {
                matches!(self.peek_at(1).map(|t| &t.kind), Some(TokenKind::Colon))
                    && matches!(self.peek_at(2).map(|t| &t.kind), Some(TokenKind::Ident(_)))
                    && !matches!(self.peek_at(3).map(|t| &t.kind), Some(TokenKind::LParen))
            }
            _ => false,
        };

        let params = if is_param_start {
            let params = self.parse_typed_params()?;
            self.expect(&TokenKind::RParen, "Esperado ')' fechando lista de parâmetros")?;
            self.skip_newlines();
            self.expect(
                &TokenKind::LParen,
                "Esperado '(' abrindo corpo do bloco após parâmetros",
            )?;
            self.skip_newlines();
            params
        } else {
            Vec::new()
        };

        let mut body = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.is_eof() {
            body.push(self.parse_stmt()?);
            self.skip_newlines();
        }

        let end = self
            .expect(&TokenKind::RParen, "Esperado ')' fechando o bloco")?
            .span
            .end;
        Ok(BlockDef {
            name,
            params,
            body,
            span: Span { start, end },
        })
    }

    // fn nome( [tipo: p1, tipo: p2] ) -> tipoRetorno ( stmt* )
    fn parse_fn_def(&mut self) -> Result<FnDef, ParseError> {
        let start = self.expect(&TokenKind::Fn, "Esperado 'fn'")?.span.start;
        let name = self.expect_ident("Esperado nome da função")?;
        self.skip_newlines();
        self.expect(&TokenKind::LParen, "Esperado '(' após nome da função")?;
        self.skip_newlines();

        let params = if !self.check(&TokenKind::RParen) {
            self.parse_typed_params()?
        } else {
            Vec::new()
        };

        self.expect(
            &TokenKind::RParen,
            "Esperado ')' fechando lista de parâmetros de 'fn'",
        )?;
        self.skip_newlines();
        self.expect(&TokenKind::Arrow, "Esperado '->' após parâmetros de 'fn'")?;
        self.skip_newlines();
        let return_type = self.parse_var_type("Tipo de retorno inválido em 'fn'")?;
        self.skip_newlines();
        let (body, end) = self.parse_paren_body("fn")?;

        Ok(FnDef {
            name,
            params,
            return_type,
            body,
            span: Span { start, end },
        })
    }

    fn parse_var_type(&mut self, err_msg: &str) -> Result<VarType, ParseError> {
        let tok = self.advance().clone();
        match tok.kind {
            TokenKind::Num => Ok(VarType::Num),
            TokenKind::Text => Ok(VarType::Text),
            TokenKind::Char => Ok(VarType::Char),
            TokenKind::Bool => Ok(VarType::Bool),
            TokenKind::List => {
                self.expect(&TokenKind::Lt, "Esperado '<' após 'list'")?;
                self.skip_newlines();
                let inner = self.parse_var_type("Tipo de elemento inválido em 'list<...>'")?;
                self.skip_newlines();
                self.expect(&TokenKind::Gt, "Esperado '>' fechando tipo 'list<...>'")?;
                Ok(VarType::List(Box::new(inner)))
            }
            TokenKind::Map => {
                self.expect(&TokenKind::Lt, "Esperado '<' após 'map'")?;
                self.skip_newlines();
                let key_type = self.parse_var_type("Tipo de chave inválido em 'map<...>'")?;
                self.skip_newlines();
                self.expect(
                    &TokenKind::Comma,
                    "Esperado ',' separando chave e valor em 'map<K, V>'",
                )?;
                self.skip_newlines();
                let val_type = self.parse_var_type("Tipo de valor inválido em 'map<...>'")?;
                self.skip_newlines();
                self.expect(&TokenKind::Gt, "Esperado '>' fechando tipo 'map<...>'")?;
                Ok(VarType::Map(Box::new(key_type), Box::new(val_type)))
            }
            TokenKind::Ident(name) => Ok(VarType::Struct(name)),
            other => Err(ParseError {
                code: "E012",
                message: format!("{err_msg}: {:?}", other),
                hint: None,
                span: tok.span,
                line: tok.line,
                col: tok.col,
            }),
        }
    }

    fn parse_typed_params(&mut self) -> Result<Vec<Param>, ParseError> {
        let mut params = Vec::new();
        loop {
            let param_start = self.peek().span.start;
            let var_type = self.parse_var_type("Tipo de parâmetro inválido")?;
            self.expect(&TokenKind::Colon, "Esperado ':' após o tipo do parâmetro")?;
            self.skip_newlines();
            let param_name = self.expect_ident("Esperado nome do parâmetro")?;
            let param_end = self.previous().span.end;
            params.push(Param {
                name: param_name,
                var_type,
                span: Span {
                    start: param_start,
                    end: param_end,
                },
            });
            self.skip_newlines();
            if !self.match_kind(&TokenKind::Comma) {
                break;
            }
            self.skip_newlines();
        }
        Ok(params)
    }

    // Declaração simples ou encadeada com '|'
    fn parse_stmt(&mut self) -> Result<Stmt, ParseError> {
        let first = self.parse_single_stmt()?;
        let start = stmt_span(&first).start;

        if self.check(&TokenKind::Pipe) {
            let mut steps = vec![first];
            while self.match_kind(&TokenKind::Pipe) {
                steps.push(self.parse_single_stmt()?);
            }
            let end = self.previous().span.end;
            return Ok(Stmt::Pipe {
                steps,
                span: Span { start, end },
            });
        }

        Ok(first)
    }

    fn parse_single_stmt(&mut self) -> Result<Stmt, ParseError> {
        let start = self.peek().span.start;
        match self.peek_kind().clone() {
            // vars( ... ) local dentro de bloco
            TokenKind::Vars => {
                let decls = self.parse_vars_block()?;
                let end = self.previous().span.end;
                Ok(Stmt::LocalVars {
                    decls,
                    span: Span { start, end },
                })
            }

            // attribute:alvo = expr  |  attribute:alvo[idx] = expr  |  attribute:alvo.campo... = expr
            TokenKind::Attribute => {
                self.advance();
                self.expect(&TokenKind::Colon, "Esperado ':' após 'attribute'")?;
                let target = self.expect_ident("Esperado nome da variável")?;
                let mut steps = Vec::new();
                loop {
                    if self.match_kind(&TokenKind::LBracket) {
                        let index = self.parse_expr()?;
                        self.expect(
                            &TokenKind::RBracket,
                            "Esperado ']' após índice em 'attribute:'",
                        )?;
                        steps.push(AccessStep::Index(index));
                    } else if self.match_kind(&TokenKind::Dot) {
                        let field =
                            self.expect_ident("Esperado nome de campo após '.' em 'attribute:'")?;
                        steps.push(AccessStep::Field(field));
                    } else {
                        break;
                    }
                }
                self.expect(&TokenKind::Assign, "Esperado '=' em 'attribute:'")?;
                let value = self.parse_expr()?;
                let end = self.previous().span.end;
                let span = Span { start, end };
                if steps.is_empty() {
                    Ok(Stmt::Attribute {
                        target,
                        value,
                        span,
                    })
                } else if steps.len() == 1 && matches!(&steps[0], AccessStep::Index(_)) {
                    let index = match steps.pop().unwrap() {
                        AccessStep::Index(idx) => idx,
                        AccessStep::Field(_) => unreachable!(),
                    };
                    Ok(Stmt::AttributeIndex {
                        target,
                        index,
                        value,
                        span,
                    })
                } else {
                    Ok(Stmt::AttributePath {
                        target,
                        steps,
                        value,
                        span,
                    })
                }
            }

            // let (expr = target)
            TokenKind::Let => {
                self.advance();
                self.expect(&TokenKind::LParen, "Esperado '(' após 'let'")?;
                let expr = self.parse_expr()?;
                self.expect(&TokenKind::Assign, "Esperado '=' na fórmula 'let'")?;
                let target = self.expect_ident("Esperado variável de destino em 'let'")?;
                let end = self
                    .expect(&TokenKind::RParen, "Esperado ')' fechando 'let'")?
                    .span
                    .end;
                Ok(Stmt::LetFormula {
                    expr,
                    target,
                    span: Span { start, end },
                })
            }

            // load:nome(arg1, arg2, ...)
            TokenKind::Load => {
                self.advance();
                self.expect(&TokenKind::Colon, "Esperado ':' após 'load'")?;
                let target = self.expect_ident("Esperado nome do bloco em 'load:'")?;
                self.expect(&TokenKind::LParen, "Esperado '(' após nome do bloco")?;
                self.skip_newlines();
                let mut args = Vec::new();
                if !self.check(&TokenKind::RParen) {
                    loop {
                        args.push(self.parse_expr()?);
                        self.skip_newlines();
                        if !self.match_kind(&TokenKind::Comma) {
                            break;
                        }
                        self.skip_newlines();
                    }
                }
                let end = self
                    .expect(&TokenKind::RParen, "Esperado ')' em 'load:'")?
                    .span
                    .end;
                Ok(Stmt::Load {
                    target,
                    args,
                    span: Span { start, end },
                })
            }

            // kill:nome()
            TokenKind::Kill => {
                self.advance();
                self.expect(&TokenKind::Colon, "Esperado ':' após 'kill'")?;
                let target = self.expect_ident("Esperado nome do bloco em 'kill:'")?;
                self.expect(&TokenKind::LParen, "Esperado '(' após nome do bloco")?;
                let end = self
                    .expect(&TokenKind::RParen, "Esperado ')' em 'kill:'")?
                    .span
                    .end;
                Ok(Stmt::Kill {
                    target,
                    span: Span { start, end },
                })
            }

            // if cond then ... (else ...)? end  OU  if cond then <stmt>
            TokenKind::If => self.parse_if(),

            // while (cond) ( ... )
            TokenKind::While => self.parse_while(),

            // for (var in inicio..fim) ( ... )
            TokenKind::For => self.parse_for(),

            // try ( ... ) catch (err) ( ... )
            TokenKind::Try => self.parse_try_catch(),

            // throw <expr>
            TokenKind::Throw => self.parse_throw(),

            TokenKind::Break => {
                let span = self.advance().span;
                Ok(Stmt::Break { span })
            }

            TokenKind::Continue => {
                let span = self.advance().span;
                Ok(Stmt::Continue { span })
            }

            TokenKind::Return => {
                self.advance();
                let value = self.parse_expr()?;
                let end = self.previous().span.end;
                Ok(Stmt::Return {
                    value,
                    span: Span { start, end },
                })
            }

            // list:acao(...) | text:acao(...) | map:acao(...)
            TokenKind::List | TokenKind::Text | TokenKind::Map
                if self.peek_next_is(&TokenKind::Colon) =>
            {
                let module = match self.advance().kind {
                    TokenKind::List => "list",
                    TokenKind::Text => "text",
                    TokenKind::Map => "map",
                    _ => unreachable!(),
                };
                self.expect(&TokenKind::Colon, &format!("Esperado ':' após '{module}'"))?;
                let action = self.expect_ident(&format!("Esperado ação após '{module}:'"))?;
                let args = self.parse_call_args()?;
                let end = self.previous().span.end;
                Ok(Stmt::Call {
                    module: module.to_string(),
                    action,
                    args,
                    span: Span { start, end },
                })
            }

            // modulo:acao(...) ou detecção de atribuição sem 'attribute:' (E010)
            TokenKind::Ident(_) => {
                let name_tok = self.peek().clone();
                let module = self.expect_ident("Esperado módulo")?;
                if self.check(&TokenKind::Assign) {
                    let eq = self.peek();
                    return Err(ParseError {
                        code: "E010",
                        message: format!(
                            "Atribuição direta a '{module}' não é permitida sem 'attribute:'"
                        ),
                        hint: Some(format!(
                            "Use 'attribute:{module} = ...' para atribuir valores em Trix."
                        )),
                        span: Span {
                            start: name_tok.span.start,
                            end: eq.span.end,
                        },
                        line: name_tok.line,
                        col: name_tok.col,
                    });
                }
                if let Some(eq_span) = self.find_target_assign_ahead() {
                    return Err(ParseError {
                        code: "E010",
                        message: format!(
                            "Atribuição direta a '{module}' não é permitida sem 'attribute:'"
                        ),
                        hint: Some(format!(
                            "Use 'attribute:{module} = ...' para atribuir valores em Trix."
                        )),
                        span: Span {
                            start: name_tok.span.start,
                            end: eq_span.end,
                        },
                        line: name_tok.line,
                        col: name_tok.col,
                    });
                }
                self.expect(&TokenKind::Colon, "Esperado ':' após o módulo")?;
                let action = self.expect_ident("Esperado ação")?;
                let args = self.parse_call_args()?;
                let end = self.previous().span.end;
                Ok(Stmt::Call {
                    module,
                    action,
                    args,
                    span: Span { start, end },
                })
            }

            TokenKind::Extern => {
                let t = self.peek();
                Err(ParseError {
                    code: "E012",
                    message: "'extern' só pode ser declarado no nível superior".to_string(),
                    hint: Some(
                        "Mova o bloco 'extern' para fora de blocos, funções e estruturas de controle."
                            .to_string(),
                    ),
                    span: t.span,
                    line: t.line,
                    col: t.col,
                })
            }

            TokenKind::Async => {
                let t = self.peek();
                Err(ParseError {
                    code: "E012",
                    message: "'async' só pode ser usado em 'async fn' dentro de blocos 'extern'"
                        .to_string(),
                    hint: Some(
                        "Declare funções assíncronas JS dentro de um bloco 'extern ... as ... ( async fn ... )'."
                            .to_string(),
                    ),
                    span: t.span,
                    line: t.line,
                    col: t.col,
                })
            }

            other => {
                let t = self.peek();
                Err(ParseError {
                    code: "E012",
                    message: format!("Instrução inesperada: {:?}", other),
                    hint: None,
                    span: t.span,
                    line: t.line,
                    col: t.col,
                })
            }
        }
    }

    // Suporta bloco multilinha (`if cond\n? then\n ... (else ...)? end`)
    // e forma inline de uma linha (`if cond then <stmt>`).
    fn parse_if(&mut self) -> Result<Stmt, ParseError> {
        let start = self.expect(&TokenKind::If, "Esperado 'if'")?.span.start;
        let condition = self.parse_condition()?;
        self.skip_newlines();
        self.expect(&TokenKind::Then, "Esperado 'then' após a condição")?;

        if self.check(&TokenKind::Newline) {
            self.skip_newlines();

            let mut then_body = Vec::new();
            while !self.check(&TokenKind::Else) && !self.check(&TokenKind::End) && !self.is_eof() {
                then_body.push(self.parse_stmt()?);
                self.skip_newlines();
            }

            let else_body = if self.match_kind(&TokenKind::Else) {
                if self.check(&TokenKind::If) {
                    let nested_if = self.parse_if()?;
                    let end = stmt_span(&nested_if).end;
                    return Ok(Stmt::If {
                        condition,
                        then_body,
                        else_body: Some(vec![nested_if]),
                        span: Span { start, end },
                    });
                }
                self.skip_newlines();
                let mut body = Vec::new();
                while !self.check(&TokenKind::End) && !self.is_eof() {
                    body.push(self.parse_stmt()?);
                    self.skip_newlines();
                }
                Some(body)
            } else {
                None
            };

            let end = self
                .expect(&TokenKind::End, "Esperado 'end' fechando bloco 'if'")?
                .span
                .end;
            Ok(Stmt::If {
                condition,
                then_body,
                else_body,
                span: Span { start, end },
            })
        } else {
            let single = self.parse_stmt()?;
            let mut end = stmt_span(&single).end;
            let then_body = vec![single];

            let else_body = if self.match_kind(&TokenKind::Else) {
                if self.check(&TokenKind::If) {
                    let nested_if = self.parse_if()?;
                    let end = stmt_span(&nested_if).end;
                    return Ok(Stmt::If {
                        condition,
                        then_body,
                        else_body: Some(vec![nested_if]),
                        span: Span { start, end },
                    });
                }
                self.skip_newlines();
                let mut body = Vec::new();
                while !self.check(&TokenKind::End) && !self.is_eof() {
                    body.push(self.parse_stmt()?);
                    self.skip_newlines();
                }
                end = self
                    .expect(&TokenKind::End, "Esperado 'end' fechando bloco 'if'")?
                    .span
                    .end;
                Some(body)
            } else if self.match_kind(&TokenKind::End) {
                end = self.previous().span.end;
                None
            } else {
                None
            };

            Ok(Stmt::If {
                condition,
                then_body,
                else_body,
                span: Span { start, end },
            })
        }
    }

    // while (cond) ( stmt* )
    fn parse_while(&mut self) -> Result<Stmt, ParseError> {
        let start = self.expect(&TokenKind::While, "Esperado 'while'")?.span.start;
        self.expect(&TokenKind::LParen, "Esperado '(' após 'while'")?;
        self.skip_newlines();
        let condition = self.parse_condition()?;
        self.skip_newlines();
        self.expect(&TokenKind::RParen, "Esperado ')' após condição de 'while'")?;
        self.skip_newlines();
        let (body, end) = self.parse_paren_body("while")?;
        Ok(Stmt::While {
            condition,
            body,
            span: Span { start, end },
        })
    }

    // for (var in start..end) ( stmt* )  OU  for (var in iterable) ( stmt* )
    fn parse_for(&mut self) -> Result<Stmt, ParseError> {
        let start_pos = self.expect(&TokenKind::For, "Esperado 'for'")?.span.start;
        self.expect(&TokenKind::LParen, "Esperado '(' após 'for'")?;
        self.skip_newlines();
        let var = self.expect_ident("Esperado variável de iteração em 'for'")?;
        self.skip_newlines();
        self.expect(&TokenKind::In, "Esperado 'in' após variável de 'for'")?;
        self.skip_newlines();
        let first_expr = self.parse_expr()?;
        self.skip_newlines();
        let source = if self.match_kind(&TokenKind::DotDot) {
            self.skip_newlines();
            let range_end = self.parse_expr()?;
            self.skip_newlines();
            ForSource::Range {
                start: first_expr,
                end: range_end,
            }
        } else {
            ForSource::Iterable(first_expr)
        };
        self.expect(&TokenKind::RParen, "Esperado ')' após fonte de iteração de 'for'")?;
        self.skip_newlines();
        let (body, end_pos) = self.parse_paren_body("for")?;
        Ok(Stmt::For {
            var,
            source,
            body,
            span: Span {
                start: start_pos,
                end: end_pos,
            },
        })
    }

    // try ( stmt* ) catch (err) ( stmt* )
    fn parse_try_catch(&mut self) -> Result<Stmt, ParseError> {
        let start = self.expect(&TokenKind::Try, "Esperado 'try'")?.span.start;
        self.skip_newlines();
        let (try_body, _) = self.parse_paren_body("try")?;
        self.skip_newlines();
        self.expect(&TokenKind::Catch, "Esperado 'catch' após bloco 'try'")?;
        self.skip_newlines();
        self.expect(&TokenKind::LParen, "Esperado '(' após 'catch'")?;
        self.skip_newlines();
        let err_var = self.expect_ident("Esperado nome da variável de erro em 'catch'")?;
        self.skip_newlines();
        self.expect(&TokenKind::RParen, "Esperado ')' após variável de 'catch'")?;
        self.skip_newlines();
        let (catch_body, end) = self.parse_paren_body("catch")?;
        Ok(Stmt::TryCatch {
            try_body,
            err_var,
            catch_body,
            span: Span { start, end },
        })
    }

    // throw <expr>
    fn parse_throw(&mut self) -> Result<Stmt, ParseError> {
        let start = self.expect(&TokenKind::Throw, "Esperado 'throw'")?.span.start;
        let value = self.parse_expr()?;
        let end = self.previous().span.end;
        Ok(Stmt::Throw {
            value,
            span: Span { start, end },
        })
    }

    fn parse_paren_body(&mut self, label: &str) -> Result<(Vec<Stmt>, usize), ParseError> {
        self.expect(
            &TokenKind::LParen,
            &format!("Esperado '(' abrindo corpo de '{label}'"),
        )?;
        self.skip_newlines();
        let mut body = Vec::new();
        while !self.check(&TokenKind::RParen) && !self.is_eof() {
            body.push(self.parse_stmt()?);
            self.skip_newlines();
        }
        let end = self
            .expect(
                &TokenKind::RParen,
                &format!("Esperado ')' fechando corpo de '{label}'"),
            )?
            .span
            .end;
        Ok((body, end))
    }

    // Detecta o formato estrito A (or|and) B <op> X; caso contrário, parseia expressão normal.
    fn parse_condition(&mut self) -> Result<Condition, ParseError> {
        let start = self.peek().span.start;
        if let TokenKind::Ident(left) = self.peek_kind().clone() {
            let logic = match self.peek_at(1).map(|t| &t.kind) {
                Some(TokenKind::Or) => Some(LogicOp::Or),
                Some(TokenKind::And) => Some(LogicOp::And),
                _ => None,
            };

            if let Some(logic_op) = logic {
                if let Some(TokenKind::Ident(right)) = self.peek_at(2).map(|t| &t.kind).cloned() {
                    let cmp = match self.peek_at(3).map(|t| &t.kind) {
                        Some(TokenKind::EqEq) => Some(CompareOp::EqEq),
                        Some(TokenKind::NotEq) => Some(CompareOp::NotEq),
                        Some(TokenKind::Lt) => Some(CompareOp::Lt),
                        Some(TokenKind::LtEq) => Some(CompareOp::LtEq),
                        Some(TokenKind::Gt) => Some(CompareOp::Gt),
                        Some(TokenKind::GtEq) => Some(CompareOp::GtEq),
                        _ => None,
                    };

                    if let Some(op) = cmp {
                        self.advance(); // left
                        self.advance(); // or/and
                        self.advance(); // right
                        self.advance(); // op
                        let value = self.parse_term()?;
                        if self.peek_compare_op().is_some() {
                            let t = self.peek();
                            return Err(ParseError {
                                code: "E012",
                                message: "Comparações encadeadas não são permitidas na Trix"
                                    .to_string(),
                                hint: None,
                                span: t.span,
                                line: t.line,
                                col: t.col,
                            });
                        }
                        let end = value.span.end;
                        return Ok(Condition::Distributed {
                            left,
                            logic: logic_op,
                            right,
                            op,
                            value,
                            span: Span { start, end },
                        });
                    }
                }
            }
        }

        Ok(Condition::Expr(self.parse_expr()?))
    }

    // Argumentos de chamada com interpolação explícita:
    // - Só vira CallArg::Interpolated se houver 2+ partes adjacentes antes de ',' ou ')'
    // - Expressão única como (v1 * 2) vira CallArg::Expr
    fn parse_call_args(&mut self) -> Result<Vec<CallArg>, ParseError> {
        self.expect(&TokenKind::LParen, "Esperado '('")?;
        self.skip_newlines();
        let mut args = Vec::new();

        if !self.check(&TokenKind::RParen) {
            loop {
                let first = self.parse_expr()?;
                if self.is_interp_part() {
                    let mut parts = vec![first];
                    while self.is_interp_part() {
                        parts.push(self.parse_primary()?);
                    }
                    args.push(CallArg::Interpolated(parts));
                } else {
                    args.push(CallArg::Expr(first));
                }

                self.skip_newlines();
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
                self.skip_newlines();
            }
        }

        self.expect(&TokenKind::RParen, "Esperado ')'")?;
        Ok(args)
    }

    fn is_interp_part(&self) -> bool {
        matches!(
            self.peek_kind(),
            TokenKind::StringLit(_)
                | TokenKind::Ident(_)
                | TokenKind::LParen
                | TokenKind::List
                | TokenKind::Text
                | TokenKind::Map
        )
    }

    fn parse_expr_list_args(&mut self) -> Result<Vec<Expr>, ParseError> {
        self.expect(&TokenKind::LParen, "Esperado '('")?;
        self.skip_newlines();
        let mut args = Vec::new();
        if !self.check(&TokenKind::RParen) {
            loop {
                args.push(self.parse_expr()?);
                self.skip_newlines();
                if !self.match_kind(&TokenKind::Comma) {
                    break;
                }
                self.skip_newlines();
            }
        }
        self.expect(&TokenKind::RParen, "Esperado ')'")?;
        Ok(args)
    }

    fn make_binary(&self, left: Expr, op: BinOp, right: Expr) -> Expr {
        let span = Span {
            start: left.span.start,
            end: right.span.end,
        };
        Expr {
            kind: ExprKind::Binary {
                left: Box::new(left),
                op,
                right: Box::new(right),
            },
            span,
        }
    }

    // Precedência: or < and < not < comparação < +/- < */% < unário -
    fn parse_expr(&mut self) -> Result<Expr, ParseError> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_and()?;
        while self.match_kind(&TokenKind::Or) {
            let right = self.parse_and()?;
            expr = self.make_binary(expr, BinOp::Or, right);
        }
        Ok(expr)
    }

    fn parse_and(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_not()?;
        while self.match_kind(&TokenKind::And) {
            let right = self.parse_not()?;
            expr = self.make_binary(expr, BinOp::And, right);
        }
        Ok(expr)
    }

    // Negação lógica unária: not x, not not x, not a == 0
    fn parse_not(&mut self) -> Result<Expr, ParseError> {
        if self.check(&TokenKind::Not) {
            let start = self.advance().span.start;
            let operand = self.parse_not()?;
            let end = operand.span.end;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(operand),
                },
                span: Span { start, end },
            });
        }
        self.parse_comparison()
    }

    // No máximo UMA comparação por expressão (rejeita `a > b > c`)
    fn parse_comparison(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_term()?;
        if let Some(op) = self.peek_compare_op() {
            self.advance();
            let right = self.parse_term()?;
            expr = self.make_binary(expr, op, right);

            if self.peek_compare_op().is_some() {
                let t = self.peek();
                return Err(ParseError {
                    code: "E012",
                    message: "Comparações encadeadas não são permitidas na Trix".to_string(),
                    hint: None,
                    span: t.span,
                    line: t.line,
                    col: t.col,
                });
            }
        }
        Ok(expr)
    }

    fn peek_compare_op(&self) -> Option<BinOp> {
        match self.peek_kind() {
            TokenKind::EqEq => Some(BinOp::EqEq),
            TokenKind::NotEq => Some(BinOp::NotEq),
            TokenKind::Lt => Some(BinOp::Lt),
            TokenKind::LtEq => Some(BinOp::LtEq),
            TokenKind::Gt => Some(BinOp::Gt),
            TokenKind::GtEq => Some(BinOp::GtEq),
            _ => None,
        }
    }

    fn parse_term(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_factor()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => break,
            };
            self.advance();
            let right = self.parse_factor()?;
            expr = self.make_binary(expr, op, right);
        }
        Ok(expr)
    }

    // Integrado com parse_unary() nos dois lados
    fn parse_factor(&mut self) -> Result<Expr, ParseError> {
        let mut expr = self.parse_unary()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                TokenKind::Percent => BinOp::Mod,
                _ => break,
            };
            self.advance();
            let right = self.parse_unary()?;
            expr = self.make_binary(expr, op, right);
        }
        Ok(expr)
    }

    // Unário: -10, -v1
    fn parse_unary(&mut self) -> Result<Expr, ParseError> {
        if self.check(&TokenKind::Minus) {
            let start = self.advance().span.start;
            let operand = self.parse_unary()?;
            let end = operand.span.end;
            return Ok(Expr {
                kind: ExprKind::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(operand),
                },
                span: Span { start, end },
            });
        }
        self.parse_primary()
    }

    fn parse_primary(&mut self) -> Result<Expr, ParseError> {
        let tok = self.peek().clone();
        let mut expr = match tok.kind {
            TokenKind::Number(n) => {
                self.advance();
                Expr {
                    kind: ExprKind::Number(n),
                    span: tok.span,
                }
            }
            TokenKind::StringLit(s) => {
                self.advance();
                Expr {
                    kind: ExprKind::StringLit(s),
                    span: tok.span,
                }
            }
            TokenKind::True => {
                self.advance();
                Expr {
                    kind: ExprKind::Bool(true),
                    span: tok.span,
                }
            }
            TokenKind::False => {
                self.advance();
                Expr {
                    kind: ExprKind::Bool(false),
                    span: tok.span,
                }
            }
            TokenKind::LBracket => {
                let start = self.advance().span.start;
                self.skip_newlines();
                let mut elems = Vec::new();
                if !self.check(&TokenKind::RBracket) {
                    loop {
                        elems.push(self.parse_expr()?);
                        self.skip_newlines();
                        if !self.match_kind(&TokenKind::Comma) {
                            break;
                        }
                        self.skip_newlines();
                    }
                }
                let end = self
                    .expect(&TokenKind::RBracket, "Esperado ']' fechando literal de lista")?
                    .span
                    .end;
                Expr {
                    kind: ExprKind::ListLit(elems),
                    span: Span { start, end },
                }
            }
            TokenKind::List | TokenKind::Text | TokenKind::Map
                if self.peek_next_is(&TokenKind::Colon) =>
            {
                let module = match self.advance().kind {
                    TokenKind::List => "list",
                    TokenKind::Text => "text",
                    TokenKind::Map => "map",
                    _ => unreachable!(),
                };
                self.expect(&TokenKind::Colon, &format!("Esperado ':' após '{module}'"))?;
                let action = self.expect_ident(&format!("Esperado ação após '{module}:'"))?;
                let args = self.parse_call_args()?;
                let end = self.previous().span.end;
                Expr {
                    kind: ExprKind::Call {
                        module: module.to_string(),
                        action,
                        args,
                    },
                    span: Span {
                        start: tok.span.start,
                        end,
                    },
                }
            }
            TokenKind::Map if self.peek_next_is(&TokenKind::LParen) => {
                self.advance(); // consome 'map'
                self.expect(&TokenKind::LParen, "Esperado '(' após 'map'")?;
                self.skip_newlines();
                let mut entries = Vec::new();
                while !self.check(&TokenKind::RParen) && !self.is_eof() {
                    let is_ident_colon_mistake = matches!(self.peek_kind(), TokenKind::Ident(_))
                        && matches!(self.peek_at(1).map(|t| &t.kind), Some(TokenKind::Colon))
                        && !(matches!(
                            self.peek_at(2).map(|t| &t.kind),
                            Some(TokenKind::Ident(_))
                        ) && matches!(
                            self.peek_at(3).map(|t| &t.kind),
                            Some(TokenKind::LParen)
                        ));
                    if is_ident_colon_mistake {
                        let colon_tok = self.peek_at(1).unwrap().clone();
                        return Err(ParseError {
                            code: "E011",
                            message: "Literal de map usa ':' em vez de '=' na entrada".to_string(),
                            hint: Some(
                                "Literais de map usam '=' em vez de ':': map(chave = valor)."
                                    .to_string(),
                            ),
                            span: colon_tok.span,
                            line: colon_tok.line,
                            col: colon_tok.col,
                        });
                    }
                    let key = self.parse_expr()?;
                    self.skip_newlines();
                    if self.check(&TokenKind::Colon) {
                        let colon_tok = self.peek().clone();
                        return Err(ParseError {
                            code: "E011",
                            message: "Literal de map usa ':' em vez de '=' na entrada".to_string(),
                            hint: Some(
                                "Literais de map usam '=' em vez de ':': map(chave = valor)."
                                    .to_string(),
                            ),
                            span: colon_tok.span,
                            line: colon_tok.line,
                            col: colon_tok.col,
                        });
                    }
                    self.expect(
                        &TokenKind::Assign,
                        "Esperado '=' após chave no literal de map",
                    )?;
                    self.skip_newlines();
                    let val = self.parse_expr()?;
                    entries.push((key, val));
                    self.skip_newlines();
                    if !self.match_kind(&TokenKind::Comma) {
                        break;
                    }
                    self.skip_newlines();
                }
                let end = self
                    .expect(&TokenKind::RParen, "Esperado ')' fechando literal de map")?
                    .span
                    .end;
                Expr {
                    kind: ExprKind::MapLit(entries),
                    span: Span {
                        start: tok.span.start,
                        end,
                    },
                }
            }
            TokenKind::Ident(name) => {
                self.advance();
                if self.match_kind(&TokenKind::Colon) {
                    let action = self.expect_ident("Esperado ação após ':'")?;
                    let args = self.parse_call_args()?;
                    let end = self.previous().span.end;
                    Expr {
                        kind: ExprKind::Call {
                            module: name,
                            action,
                            args,
                        },
                        span: Span {
                            start: tok.span.start,
                            end,
                        },
                    }
                } else if self.check(&TokenKind::LParen) {
                    let mut look = 1;
                    while matches!(self.peek_at(look).map(|t| &t.kind), Some(TokenKind::Newline)) {
                        look += 1;
                    }
                    let is_struct_lit =
                        matches!(self.peek_at(look).map(|t| &t.kind), Some(TokenKind::Ident(_)))
                            && matches!(
                                self.peek_at(look + 1).map(|t| &t.kind),
                                Some(TokenKind::Assign)
                            );
                    let is_struct_colon_lit =
                        matches!(self.peek_at(look).map(|t| &t.kind), Some(TokenKind::Ident(_)))
                            && matches!(
                                self.peek_at(look + 1).map(|t| &t.kind),
                                Some(TokenKind::Colon)
                            )
                            && !(matches!(
                                self.peek_at(look + 2).map(|t| &t.kind),
                                Some(TokenKind::Ident(_))
                            ) && matches!(
                                self.peek_at(look + 3).map(|t| &t.kind),
                                Some(TokenKind::LParen)
                            ));
                    if is_struct_colon_lit {
                        let field_name = match self.peek_at(look).map(|t| &t.kind) {
                            Some(TokenKind::Ident(f)) => f.clone(),
                            _ => unreachable!(),
                        };
                        let colon_tok = self.peek_at(look + 1).unwrap().clone();
                        return Err(ParseError {
                            code: "E011",
                            message: format!(
                                "Literal de struct '{name}' usa ':' em vez de '=' no campo '{field_name}'"
                            ),
                            hint: Some(format!(
                                "Literais de struct usam '=' em vez de ':': {name}({field_name} = ...)."
                            )),
                            span: colon_tok.span,
                            line: colon_tok.line,
                            col: colon_tok.col,
                        });
                    }
                    if is_struct_lit {
                        self.expect(&TokenKind::LParen, "Esperado '('")?;
                        self.skip_newlines();
                        let mut fields = Vec::new();
                        if !self.check(&TokenKind::RParen) {
                            loop {
                                let field_name = self
                                    .expect_ident("Esperado nome do campo no literal de struct")?;
                                if self.check(&TokenKind::Colon) {
                                    let colon_tok = self.peek().clone();
                                    return Err(ParseError {
                                        code: "E011",
                                        message: format!(
                                            "Literal de struct '{name}' usa ':' em vez de '=' no campo '{field_name}'"
                                        ),
                                        hint: Some(format!(
                                            "Literais de struct usam '=' em vez de ':': {name}({field_name} = ...)."
                                        )),
                                        span: colon_tok.span,
                                        line: colon_tok.line,
                                        col: colon_tok.col,
                                    });
                                }
                                self.expect(
                                    &TokenKind::Assign,
                                    "Esperado '=' após nome do campo no literal de struct",
                                )?;
                                let field_val = self.parse_expr()?;
                                fields.push((field_name, field_val));
                                self.skip_newlines();
                                if !self.match_kind(&TokenKind::Comma) {
                                    break;
                                }
                                self.skip_newlines();
                            }
                        }
                        let end = self
                            .expect(&TokenKind::RParen, "Esperado ')' fechando literal de struct")?
                            .span
                            .end;
                        Expr {
                            kind: ExprKind::StructLit { name, fields },
                            span: Span {
                                start: tok.span.start,
                                end,
                            },
                        }
                    } else {
                        let args = self.parse_expr_list_args()?;
                        let end = self.previous().span.end;
                        Expr {
                            kind: ExprKind::FnCall { name, args },
                            span: Span {
                                start: tok.span.start,
                                end,
                            },
                        }
                    }
                } else {
                    Expr {
                        kind: ExprKind::Ident(name),
                        span: tok.span,
                    }
                }
            }
            TokenKind::LParen => {
                let start = self.advance().span.start;
                let inner = self.parse_expr()?;
                let end = self.expect(&TokenKind::RParen, "Esperado ')'")?.span.end;
                Expr {
                    kind: inner.kind,
                    span: Span { start, end },
                }
            }
            other => {
                return Err(ParseError {
                    code: "E012",
                    message: format!("Expressão inesperada: {:?}", other),
                    hint: None,
                    span: tok.span,
                    line: tok.line,
                    col: tok.col,
                });
            }
        };

        loop {
            if self.match_kind(&TokenKind::LBracket) {
                let index = self.parse_expr()?;
                let end = self
                    .expect(&TokenKind::RBracket, "Esperado ']' após índice")?
                    .span
                    .end;
                let start = expr.span.start;
                expr = Expr {
                    kind: ExprKind::Index {
                        target: Box::new(expr),
                        index: Box::new(index),
                    },
                    span: Span { start, end },
                };
            } else if self.match_kind(&TokenKind::Dot) {
                let field = self.expect_ident("Esperado nome de campo após '.'")?;
                let end = self.previous().span.end;
                let start = expr.span.start;
                expr = Expr {
                    kind: ExprKind::FieldAccess {
                        target: Box::new(expr),
                        field,
                    },
                    span: Span { start, end },
                };
            } else {
                break;
            }
        }

        Ok(expr)
    }

    // --- Helpers ---
    fn skip_newlines(&mut self) {
        while self.match_kind(&TokenKind::Newline) {}
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Eof)
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_at(&self, offset: usize) -> Option<&Token> {
        self.tokens.get(self.pos + offset)
    }

    fn peek_next_is(&self, kind: &TokenKind) -> bool {
        self.peek_at(1).map(|t| &t.kind == kind).unwrap_or(false)
    }

    fn previous(&self) -> &Token {
        &self.tokens[self.pos.saturating_sub(1)]
    }

    fn advance(&mut self) -> &Token {
        if !self.is_eof() {
            self.pos += 1;
        }
        self.previous()
    }

    fn check(&self, kind: &TokenKind) -> bool {
        self.peek_kind() == kind
    }

    fn match_kind(&mut self, kind: &TokenKind) -> bool {
        if self.check(kind) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn find_target_assign_ahead(&self) -> Option<Span> {
        let mut idx = self.pos;
        let mut saw_step = false;
        while let Some(tok) = self.tokens.get(idx) {
            match &tok.kind {
                TokenKind::Dot => {
                    if !matches!(
                        self.tokens.get(idx + 1).map(|t| &t.kind),
                        Some(TokenKind::Ident(_))
                    ) {
                        return None;
                    }
                    saw_step = true;
                    idx += 2;
                }
                TokenKind::LBracket => {
                    let mut depth = 1usize;
                    idx += 1;
                    while let Some(inner) = self.tokens.get(idx) {
                        match &inner.kind {
                            TokenKind::LBracket => depth += 1,
                            TokenKind::RBracket => {
                                depth -= 1;
                                if depth == 0 {
                                    idx += 1;
                                    break;
                                }
                            }
                            TokenKind::Eof | TokenKind::Newline => return None,
                            _ => {}
                        }
                        idx += 1;
                    }
                    if depth != 0 {
                        return None;
                    }
                    saw_step = true;
                }
                TokenKind::Assign if saw_step => return Some(tok.span),
                _ => return None,
            }
        }
        None
    }

    fn expect(&mut self, kind: &TokenKind, msg: &str) -> Result<&Token, ParseError> {
        if self.check(kind) {
            Ok(self.advance())
        } else {
            let t = self.peek();
            Err(ParseError {
                code: "E012",
                message: format!("{msg} (encontrado {:?})", t.kind),
                hint: None,
                span: t.span,
                line: t.line,
                col: t.col,
            })
        }
    }

    fn expect_ident(&mut self, msg: &str) -> Result<String, ParseError> {
        match self.peek_kind().clone() {
            TokenKind::Ident(name) => {
                self.advance();
                Ok(name)
            }
            _ => {
                let t = self.peek();
                Err(ParseError {
                    code: "E012",
                    message: format!("{msg} (encontrado {:?})", t.kind),
                    hint: None,
                    span: t.span,
                    line: t.line,
                    col: t.col,
                })
            }
        }
    }
}

fn stmt_span(stmt: &Stmt) -> Span {
    match stmt {
        Stmt::LocalVars { span, .. }
        | Stmt::Attribute { span, .. }
        | Stmt::AttributeIndex { span, .. }
        | Stmt::AttributePath { span, .. }
        | Stmt::LetFormula { span, .. }
        | Stmt::Load { span, .. }
        | Stmt::Kill { span, .. }
        | Stmt::Call { span, .. }
        | Stmt::Pipe { span, .. }
        | Stmt::If { span, .. }
        | Stmt::While { span, .. }
        | Stmt::For { span, .. }
        | Stmt::Break { span }
        | Stmt::Continue { span }
        | Stmt::Return { span, .. }
        | Stmt::TryCatch { span, .. }
        | Stmt::Throw { span, .. } => *span,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::Lexer;

    fn parse(src: &str) -> Result<Program, ParseError> {
        let tokens = Lexer::new(src).tokenize().expect("lexer ok");
        Parser::new(tokens).parse_program()
    }

    #[test]
    fn parses_extern_block_with_sync_async_and_void_fns() {
        let prog = parse(
            "extern './helper.mjs' as helper (\n  fn clamp(num: val, num: min, num: max) -> num\n  async fn fetchLabel(text: id) -> text\n  fn logTag(text: tag)\n)\nextern 'node:crypto' as crypto (\n  fn randomUUID() -> text\n)\n",
        )
        .unwrap();
        assert_eq!(prog.items.len(), 2);
        match &prog.items[0] {
            TopLevelItem::ExternBlock(ext) => {
                assert_eq!(ext.specifier, "./helper.mjs");
                assert_eq!(ext.alias, "helper");
                assert_eq!(ext.items.len(), 3);
                assert!(!ext.items[0].is_async);
                assert_eq!(ext.items[0].name, "clamp");
                assert_eq!(ext.items[0].params.len(), 3);
                assert_eq!(ext.items[0].return_type, Some(VarType::Num));
                assert!(ext.items[1].is_async);
                assert_eq!(ext.items[1].name, "fetchLabel");
                assert_eq!(ext.items[1].return_type, Some(VarType::Text));
                assert!(!ext.items[2].is_async);
                assert_eq!(ext.items[2].name, "logTag");
                assert_eq!(ext.items[2].return_type, None);
            }
            other => panic!("esperado ExternBlock, obtido {:?}", other),
        }
        match &prog.items[1] {
            TopLevelItem::ExternBlock(ext) => {
                assert_eq!(ext.specifier, "node:crypto");
                assert_eq!(ext.alias, "crypto");
                assert_eq!(ext.items.len(), 1);
                assert!(ext.items[0].params.is_empty());
            }
            other => panic!("esperado ExternBlock, obtido {:?}", other),
        }
    }

    #[test]
    fn rejects_invalid_extern_forms() {
        // vazio
        assert_eq!(parse("extern '' as h ()").unwrap_err().code, "E012");
        assert_eq!(parse("extern '   ' as h ()").unwrap_err().code, "E012");
        // interpolação no especificador
        assert_eq!(parse("extern './' mod '.mjs' as h ()").unwrap_err().code, "E012");
        assert_eq!(parse("extern './' 'h.mjs' as h ()").unwrap_err().code, "E012");
        // dentro de bloco / fn / if / loop / try
        assert_eq!(parse("main(\n  extern './h.mjs' as h ()\n)").unwrap_err().code, "E012");
        assert_eq!(
            parse("fn f() -> num (\n  extern './h.mjs' as h ()\n  return 1\n)")
                .unwrap_err()
                .code,
            "E012"
        );
        assert_eq!(
            parse("main(\n  if true then\n    extern './h.mjs' as h ()\n  end\n)")
                .unwrap_err()
                .code,
            "E012"
        );
        assert_eq!(
            parse("main(\n  while (true) (\n    extern './h.mjs' as h ()\n  )\n)")
                .unwrap_err()
                .code,
            "E012"
        );
        assert_eq!(
            parse("main(\n  try (\n    extern './h.mjs' as h ()\n  ) catch (e) ()\n)")
                .unwrap_err()
                .code,
            "E012"
        );
    }
}
