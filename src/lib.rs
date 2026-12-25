pub mod codegen;
pub mod dev_server;
pub mod diagnostics;
pub mod formatter;
pub mod lexer;
pub mod loader;
pub mod parser;
pub mod semantic;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Target {
    #[default]
    Node,
    Web,
}
