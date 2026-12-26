pub mod compiler;
pub mod encoder;

pub use compiler::WasmArtifact;

use trix::parser::ast::Program;
use trix::semantic::SemanticContext;

/// Compiles all eligible pure `fn` definitions (scalars, `list<num>`, and scalar `struct`s)
/// in `program` into a single WebAssembly v1 module. Returns `Ok(None)` if no function is eligible.
pub fn compile_to_wasm(
    program: &Program,
    ctx: &SemanticContext,
) -> Result<Option<WasmArtifact>, String> {
    compiler::compile_program(program, ctx)
}
