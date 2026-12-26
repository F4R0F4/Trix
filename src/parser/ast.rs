use crate::lexer::Span;

#[derive(Debug, Clone, PartialEq)]
pub struct Program {
    pub items: Vec<TopLevelItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TopLevelItem {
    Import { path: String, span: Span },
    ExternBlock(ExternDef),
    VarsBlock(Vec<VarDecl>),
    StructDef(StructDef),
    Block(BlockDef),
    FnDef(FnDef),
    Stmt(Stmt),
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExternDef {
    pub specifier: String,
    pub alias: String,
    pub items: Vec<ExternFnDef>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ExternFnDef {
    pub is_async: bool,
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: Option<VarType>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum VarType {
    Num,
    Text,
    Char,
    Bool,
    List(Box<VarType>),
    Map(Box<VarType>, Box<VarType>),
    Struct(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct VarDecl {
    pub var_type: VarType,
    pub names: Vec<String>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct StructDef {
    pub name: String,
    pub fields: Vec<VarDecl>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum AccessStep {
    Field(String),
    Index(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub var_type: VarType,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BlockDef {
    pub name: String,
    pub params: Vec<Param>,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FnDef {
    pub name: String,
    pub params: Vec<Param>,
    pub return_type: VarType,
    pub body: Vec<Stmt>,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ForSource {
    Range { start: Expr, end: Expr },
    Iterable(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stmt {
    LocalVars {
        decls: Vec<VarDecl>,
        span: Span,
    },
    Attribute {
        target: String,
        value: Expr,
        span: Span,
    },
    AttributeIndex {
        target: String,
        index: Expr,
        value: Expr,
        span: Span,
    },
    AttributePath {
        target: String,
        steps: Vec<AccessStep>,
        value: Expr,
        span: Span,
    },
    LetFormula {
        expr: Expr,
        target: String,
        span: Span,
    },
    Load {
        target: String,
        args: Vec<Expr>,
        span: Span,
    },
    Kill {
        target: String,
        span: Span,
    },
    Call {
        module: String,
        action: String,
        args: Vec<CallArg>,
        span: Span,
    },
    Pipe {
        steps: Vec<Stmt>,
        span: Span,
    },
    If {
        condition: Condition,
        then_body: Vec<Stmt>,
        else_body: Option<Vec<Stmt>>,
        span: Span,
    },
    While {
        condition: Condition,
        body: Vec<Stmt>,
        span: Span,
    },
    For {
        var: String,
        source: ForSource,
        body: Vec<Stmt>,
        span: Span,
    },
    Break {
        span: Span,
    },
    Continue {
        span: Span,
    },
    Return {
        value: Expr,
        span: Span,
    },
    TryCatch {
        try_body: Vec<Stmt>,
        err_var: String,
        catch_body: Vec<Stmt>,
        span: Span,
    },
    Throw {
        value: Expr,
        span: Span,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum CallArg {
    /// Ex.: 'Resultado: ' (v1 * 2) '!'
    Interpolated(Vec<Expr>),
    /// Expressão única: v1, (v1 * 2), 'Olá'
    Expr(Expr),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Condition {
    Expr(Expr),
    /// Formato estrito: A (or|and) B <op> X
    Distributed {
        left: String,
        logic: LogicOp,
        right: String,
        op: CompareOp,
        value: Expr,
        span: Span,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogicOp {
    Or,
    And,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompareOp {
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Or,
    And,
}

/// Expressão sempre carregando seu Span (bytes UTF-8)
#[derive(Debug, Clone, PartialEq)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ExprKind {
    Number(f64),
    StringLit(String),
    Bool(bool),
    Ident(String),
    Unary {
        op: UnaryOp,
        expr: Box<Expr>,
    },
    Call {
        module: String,
        action: String,
        args: Vec<CallArg>,
    },
    FnCall {
        name: String,
        args: Vec<Expr>,
    },
    Binary {
        left: Box<Expr>,
        op: BinOp,
        right: Box<Expr>,
    },
    ListLit(Vec<Expr>),
    MapLit(Vec<(Expr, Expr)>),
    Index {
        target: Box<Expr>,
        index: Box<Expr>,
    },
    StructLit {
        name: String,
        fields: Vec<(String, Expr)>,
    },
    FieldAccess {
        target: Box<Expr>,
        field: String,
    },
}
