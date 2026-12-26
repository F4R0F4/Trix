//! Pure-Rust WebAssembly v1 binary encoder and RFC 4648 Base64 encoder.

pub const WASM_MAGIC: [u8; 8] = [0x00, 0x61, 0x73, 0x6D, 0x01, 0x00, 0x00, 0x00];

pub const SECTION_TYPE: u8 = 1;
pub const SECTION_IMPORT: u8 = 2;
pub const SECTION_FUNCTION: u8 = 3;
pub const SECTION_MEMORY: u8 = 5;
pub const SECTION_GLOBAL: u8 = 6;
pub const SECTION_EXPORT: u8 = 7;
pub const SECTION_CODE: u8 = 10;

pub const IMPORT_KIND_FUNC: u8 = 0x00;

pub const EXPORT_KIND_FUNC: u8 = 0x00;
pub const EXPORT_KIND_MEMORY: u8 = 0x02;
pub const EXPORT_KIND_GLOBAL: u8 = 0x03;

pub const BLOCK_VOID: u8 = 0x40;
pub const FUNC_TYPE_TAG: u8 = 0x60;

// WebAssembly v1 opcodes
pub mod op {
    pub const UNREACHABLE: u8 = 0x00;
    pub const BLOCK: u8 = 0x02;
    pub const LOOP: u8 = 0x03;
    pub const IF: u8 = 0x04;
    pub const ELSE: u8 = 0x05;
    pub const END: u8 = 0x0B;
    pub const BR: u8 = 0x0C;
    pub const BR_IF: u8 = 0x0D;
    pub const RETURN: u8 = 0x0F;
    pub const CALL: u8 = 0x10;
    pub const DROP: u8 = 0x1A;

    pub const LOCAL_GET: u8 = 0x20;
    pub const LOCAL_SET: u8 = 0x21;
    pub const LOCAL_TEE: u8 = 0x22;
    pub const GLOBAL_GET: u8 = 0x23;
    pub const GLOBAL_SET: u8 = 0x24;

    pub const I32_LOAD: u8 = 0x28;
    pub const F64_LOAD: u8 = 0x2B;
    pub const I32_STORE: u8 = 0x36;
    pub const F64_STORE: u8 = 0x39;
    pub const MEMORY_SIZE: u8 = 0x3F;
    pub const MEMORY_GROW: u8 = 0x40;

    pub const I32_CONST: u8 = 0x41;
    pub const F64_CONST: u8 = 0x44;

    pub const I32_EQZ: u8 = 0x45;
    pub const I32_EQ: u8 = 0x46;
    pub const I32_NE: u8 = 0x47;
    pub const I32_LT_S: u8 = 0x48;
    pub const I32_LT_U: u8 = 0x49;
    pub const I32_GT_S: u8 = 0x4A;
    pub const I32_GT_U: u8 = 0x4B;
    pub const I32_LE_S: u8 = 0x4C;
    pub const I32_LE_U: u8 = 0x4D;
    pub const I32_GE_S: u8 = 0x4E;
    pub const I32_GE_U: u8 = 0x4F;

    pub const I32_ADD: u8 = 0x6A;
    pub const I32_SUB: u8 = 0x6B;
    pub const I32_MUL: u8 = 0x6C;
    pub const I32_REM_U: u8 = 0x70;
    pub const I32_AND: u8 = 0x71;
    pub const I32_OR: u8 = 0x72;
    pub const I32_SHL: u8 = 0x74;
    pub const I32_SHR_U: u8 = 0x76;

    pub const F64_EQ: u8 = 0x61;
    pub const F64_NE: u8 = 0x62;
    pub const F64_LT: u8 = 0x63;
    pub const F64_GT: u8 = 0x64;
    pub const F64_LE: u8 = 0x65;
    pub const F64_GE: u8 = 0x66;

    pub const F64_ABS: u8 = 0x99;
    pub const F64_NEG: u8 = 0x9A;
    pub const F64_CEIL: u8 = 0x9B;
    pub const F64_FLOOR: u8 = 0x9C;
    pub const F64_TRUNC: u8 = 0x9D;
    pub const F64_SQRT: u8 = 0x9F;
    pub const F64_ADD: u8 = 0xA0;
    pub const F64_SUB: u8 = 0xA1;
    pub const F64_MUL: u8 = 0xA2;
    pub const F64_DIV: u8 = 0xA3;
    pub const F64_MIN: u8 = 0xA4;
    pub const F64_MAX: u8 = 0xA5;
    pub const F64_COPYSIGN: u8 = 0xA6;

    pub const I32_TRUNC_F64_U: u8 = 0xAB;
    pub const F64_CONVERT_I32_U: u8 = 0xB8;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ValType {
    I32,
    F64,
}

impl ValType {
    pub fn to_byte(self) -> u8 {
        match self {
            ValType::I32 => 0x7F,
            ValType::F64 => 0x7C,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FuncType {
    pub params: Vec<ValType>,
    pub results: Vec<ValType>,
}

/// Encodes an unsigned 32-bit integer in LEB128 format.
pub fn encode_uleb128(mut value: u32, out: &mut Vec<u8>) {
    loop {
        let mut byte = (value & 0x7F) as u8;
        value >>= 7;
        if value != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if value == 0 {
            break;
        }
    }
}

/// Encodes a signed 32-bit integer in LEB128 format.
pub fn encode_sleb128(mut value: i32, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7F) as u8;
        value >>= 7;
        let sign_bit = (byte & 0x40) != 0;
        let done = (value == 0 && !sign_bit) || (value == -1 && sign_bit);
        if done {
            out.push(byte);
            break;
        } else {
            out.push(byte | 0x80);
        }
    }
}

/// Encodes an IEEE 754 `f64` in little-endian byte order.
pub fn encode_f64(value: f64, out: &mut Vec<u8>) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Encodes a UTF-8 string prefixed by its LEB128 byte length.
pub fn encode_name(name: &str, out: &mut Vec<u8>) {
    encode_uleb128(name.len() as u32, out);
    out.extend_from_slice(name.as_bytes());
}

fn encode_section(id: u8, payload: &[u8], out: &mut Vec<u8>) {
    out.push(id);
    encode_uleb128(payload.len() as u32, out);
    out.extend_from_slice(payload);
}

pub type LocalDecl = (u32, ValType);

#[derive(Debug, Default)]
pub struct ModuleBuilder {
    types: Vec<FuncType>,
    imports: Vec<(String, String, u32)>,
    functions: Vec<u32>,
    memories: Vec<(u32, Option<u32>)>,
    globals: Vec<(ValType, bool, i32)>,
    exports: Vec<(String, u8, u32)>,
    codes: Vec<(Vec<LocalDecl>, Vec<u8>)>,
}

impl ModuleBuilder {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_type(&mut self, func_type: FuncType) -> u32 {
        if let Some(idx) = self.types.iter().position(|t| t == &func_type) {
            return idx as u32;
        }
        let idx = self.types.len() as u32;
        self.types.push(func_type);
        idx
    }

    /// Adds a function import before any defined functions and returns its function index.
    pub fn add_import_func(
        &mut self,
        module: impl Into<String>,
        name: impl Into<String>,
        type_idx: u32,
    ) -> u32 {
        debug_assert!(
            self.functions.is_empty(),
            "function imports must be added before defined functions"
        );
        let idx = self.imports.len() as u32;
        self.imports.push((module.into(), name.into(), type_idx));
        idx
    }

    pub fn add_function(&mut self, type_idx: u32) -> u32 {
        let idx = (self.imports.len() + self.functions.len()) as u32;
        self.functions.push(type_idx);
        idx
    }

    pub fn add_memory(&mut self, min_pages: u32, max_pages: Option<u32>) -> u32 {
        let idx = self.memories.len() as u32;
        self.memories.push((min_pages, max_pages));
        idx
    }

    pub fn add_global_i32(&mut self, mutable: bool, init: i32) -> u32 {
        let idx = self.globals.len() as u32;
        self.globals.push((ValType::I32, mutable, init));
        idx
    }

    pub fn add_export_func(&mut self, name: impl Into<String>, func_idx: u32) {
        self.exports.push((name.into(), EXPORT_KIND_FUNC, func_idx));
    }

    pub fn add_export_memory(&mut self, name: impl Into<String>, mem_idx: u32) {
        self.exports
            .push((name.into(), EXPORT_KIND_MEMORY, mem_idx));
    }

    pub fn add_export_global(&mut self, name: impl Into<String>, global_idx: u32) {
        self.exports
            .push((name.into(), EXPORT_KIND_GLOBAL, global_idx));
    }

    pub fn add_code(&mut self, locals: Vec<(u32, ValType)>, body: Vec<u8>) {
        self.codes.push((locals, body));
    }

    pub fn finish(self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&WASM_MAGIC);

        if !self.types.is_empty() {
            let mut payload = Vec::new();
            encode_uleb128(self.types.len() as u32, &mut payload);
            for ty in &self.types {
                payload.push(FUNC_TYPE_TAG);
                encode_uleb128(ty.params.len() as u32, &mut payload);
                for p in &ty.params {
                    payload.push(p.to_byte());
                }
                encode_uleb128(ty.results.len() as u32, &mut payload);
                for r in &ty.results {
                    payload.push(r.to_byte());
                }
            }
            encode_section(SECTION_TYPE, &payload, &mut out);
        }

        if !self.imports.is_empty() {
            let mut payload = Vec::new();
            encode_uleb128(self.imports.len() as u32, &mut payload);
            for (module, name, type_idx) in &self.imports {
                encode_name(module, &mut payload);
                encode_name(name, &mut payload);
                payload.push(IMPORT_KIND_FUNC);
                encode_uleb128(*type_idx, &mut payload);
            }
            encode_section(SECTION_IMPORT, &payload, &mut out);
        }

        if !self.functions.is_empty() {
            let mut payload = Vec::new();
            encode_uleb128(self.functions.len() as u32, &mut payload);
            for &type_idx in &self.functions {
                encode_uleb128(type_idx, &mut payload);
            }
            encode_section(SECTION_FUNCTION, &payload, &mut out);
        }

        if !self.memories.is_empty() {
            let mut payload = Vec::new();
            encode_uleb128(self.memories.len() as u32, &mut payload);
            for &(min_pages, max_pages) in &self.memories {
                match max_pages {
                    Some(max) => {
                        payload.push(0x01);
                        encode_uleb128(min_pages, &mut payload);
                        encode_uleb128(max, &mut payload);
                    }
                    None => {
                        payload.push(0x00);
                        encode_uleb128(min_pages, &mut payload);
                    }
                }
            }
            encode_section(SECTION_MEMORY, &payload, &mut out);
        }

        if !self.globals.is_empty() {
            let mut payload = Vec::new();
            encode_uleb128(self.globals.len() as u32, &mut payload);
            for &(val_type, mutable, init) in &self.globals {
                payload.push(val_type.to_byte());
                payload.push(if mutable { 0x01 } else { 0x00 });
                payload.push(op::I32_CONST);
                encode_sleb128(init, &mut payload);
                payload.push(op::END);
            }
            encode_section(SECTION_GLOBAL, &payload, &mut out);
        }

        if !self.exports.is_empty() {
            let mut payload = Vec::new();
            encode_uleb128(self.exports.len() as u32, &mut payload);
            for (name, kind, idx) in &self.exports {
                encode_name(name, &mut payload);
                payload.push(*kind);
                encode_uleb128(*idx, &mut payload);
            }
            encode_section(SECTION_EXPORT, &payload, &mut out);
        }

        if !self.codes.is_empty() {
            let mut payload = Vec::new();
            encode_uleb128(self.codes.len() as u32, &mut payload);
            for (locals, body) in &self.codes {
                let mut fn_bytes = Vec::new();
                encode_uleb128(locals.len() as u32, &mut fn_bytes);
                for &(count, ty) in locals {
                    encode_uleb128(count, &mut fn_bytes);
                    fn_bytes.push(ty.to_byte());
                }
                fn_bytes.extend_from_slice(body);
                encode_uleb128(fn_bytes.len() as u32, &mut payload);
                payload.extend_from_slice(&fn_bytes);
            }
            encode_section(SECTION_CODE, &payload, &mut out);
        }

        out
    }
}

/// Encodes bytes as standard RFC 4648 Base64 with `=` padding.
pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uleb128_vectors() {
        let cases: &[(u32, &[u8])] = &[
            (0, &[0x00]),
            (1, &[0x01]),
            (127, &[0x7F]),
            (128, &[0x80, 0x01]),
            (624485, &[0xE5, 0x8E, 0x26]),
            (u32::MAX, &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
        ];
        for (val, expected) in cases {
            let mut buf = Vec::new();
            encode_uleb128(*val, &mut buf);
            assert_eq!(buf.as_slice(), *expected, "uleb128({val})");
        }
    }

    #[test]
    fn sleb128_vectors() {
        let cases: &[(i32, &[u8])] = &[
            (0, &[0x00]),
            (1, &[0x01]),
            (63, &[0x3F]),
            (64, &[0xC0, 0x00]),
            (-1, &[0x7F]),
            (-64, &[0x40]),
            (-65, &[0xBF, 0x7F]),
            (-123456, &[0xC0, 0xBB, 0x78]),
            (i32::MAX, &[0xFF, 0xFF, 0xFF, 0xFF, 0x07]),
            (i32::MIN, &[0x80, 0x80, 0x80, 0x80, 0x78]),
        ];
        for (val, expected) in cases {
            let mut buf = Vec::new();
            encode_sleb128(*val, &mut buf);
            assert_eq!(buf.as_slice(), *expected, "sleb128({val})");
        }
    }

    #[test]
    fn f64_encoding_preserves_ieee754_bits() {
        for val in [0.0_f64, -0.0, 1.5, -42.25, f64::INFINITY, f64::NEG_INFINITY, f64::NAN] {
            let mut buf = Vec::new();
            encode_f64(val, &mut buf);
            assert_eq!(buf.len(), 8);
            assert_eq!(u64::from_le_bytes(buf.try_into().unwrap()), val.to_bits());
        }
    }

    #[test]
    fn base64_rfc4648_vectors() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, expected) in cases {
            assert_eq!(encode_base64(input.as_bytes()), expected);
        }
        assert_eq!(encode_base64(&WASM_MAGIC), "AGFzbQEAAAA=");
    }

    #[test]
    fn module_builder_emits_valid_header_and_sections() {
        let mut mb = ModuleBuilder::new();
        let ty = mb.add_type(FuncType {
            params: vec![ValType::F64, ValType::F64],
            results: vec![ValType::F64],
        });
        // Type deduplication
        let ty2 = mb.add_type(FuncType {
            params: vec![ValType::F64, ValType::F64],
            results: vec![ValType::F64],
        });
        assert_eq!(ty, ty2);
        let idx = mb.add_function(ty);
        mb.add_export_func("add", idx);
        mb.add_code(
            vec![],
            vec![op::LOCAL_GET, 0, op::LOCAL_GET, 1, op::F64_ADD, op::END],
        );
        let bytes = mb.finish();
        assert_eq!(&bytes[..8], &WASM_MAGIC);
        let section_ids = parse_section_ids(&bytes);
        assert_eq!(
            section_ids,
            vec![
                SECTION_TYPE,
                SECTION_FUNCTION,
                SECTION_EXPORT,
                SECTION_CODE,
            ]
        );
    }

    fn parse_section_ids(bytes: &[u8]) -> Vec<u8> {
        let mut pos = 8;
        let mut ids = Vec::new();
        while pos < bytes.len() {
            ids.push(bytes[pos]);
            pos += 1;
            let mut len = 0u32;
            let mut shift = 0u32;
            loop {
                let b = bytes[pos];
                pos += 1;
                len |= ((b & 0x7F) as u32) << shift;
                if (b & 0x80) == 0 {
                    break;
                }
                shift += 7;
            }
            pos += len as usize;
        }
        ids
    }

    #[test]
    fn module_builder_emits_import_memory_and_global_sections_in_order() {
        let mut mb = ModuleBuilder::new();
        let oob_ty = mb.add_type(FuncType {
            params: vec![],
            results: vec![],
        });
        let oob_idx = mb.add_import_func("env", "oob", oob_ty);
        assert_eq!(oob_idx, 0);
        let fn_idx = mb.add_function(oob_ty);
        assert_eq!(fn_idx, 1);
        let mem_idx = mb.add_memory(1, None);
        let g_idx = mb.add_global_i32(true, 16);
        mb.add_export_memory("memory", mem_idx);
        mb.add_export_global("heap", g_idx);
        mb.add_export_func("f", fn_idx);
        mb.add_code(vec![], vec![op::END]);

        let bytes = mb.finish();
        assert_eq!(
            parse_section_ids(&bytes),
            vec![
                SECTION_TYPE,
                SECTION_IMPORT,
                SECTION_FUNCTION,
                SECTION_MEMORY,
                SECTION_GLOBAL,
                SECTION_EXPORT,
                SECTION_CODE,
            ]
        );
    }
}
