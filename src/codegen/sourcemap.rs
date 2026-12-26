use std::collections::HashMap;

const BASE64_CHARS: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Codifica um inteiro com sinal no formato Base64 VLQ (Source Map v3).
pub fn encode_vlq(value: i64) -> String {
    let mut out = String::new();
    encode_vlq_into(value, &mut out);
    out
}

fn encode_vlq_into(value: i64, out: &mut String) {
    let mut vlq: u64 = if value < 0 {
        (((-value) as u64) << 1) | 1
    } else {
        (value as u64) << 1
    };

    loop {
        let mut digit = (vlq & 0b01_1111) as u8;
        vlq >>= 5;
        if vlq > 0 {
            digit |= 0b10_0000;
        }
        out.push(BASE64_CHARS[digit as usize] as char);
        if vlq == 0 {
            break;
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Mapping {
    gen_line: usize,
    gen_col: usize,
    source_idx: usize,
    orig_line: usize,
    orig_col: usize,
}

/// Construtor de Source Map v3 em Rust puro (zero dependências externas).
#[derive(Debug, Clone)]
pub struct SourceMapBuilder {
    generated_file: String,
    sources: Vec<String>,
    sources_content: Vec<String>,
    source_indices: HashMap<String, usize>,
    mappings: Vec<Mapping>,
}

impl SourceMapBuilder {
    pub fn new(generated_file: impl Into<String>) -> Self {
        Self {
            generated_file: generated_file.into(),
            sources: Vec::new(),
            sources_content: Vec::new(),
            source_indices: HashMap::new(),
            mappings: Vec::new(),
        }
    }

    /// Adiciona um arquivo fonte (deduplicado por nome) e retorna seu índice.
    pub fn add_source(&mut self, name: String, content: String) -> usize {
        if let Some(&idx) = self.source_indices.get(&name) {
            return idx;
        }
        let idx = self.sources.len();
        self.source_indices.insert(name.clone(), idx);
        self.sources.push(name);
        self.sources_content.push(content);
        idx
    }

    /// Registra um mapeamento com linhas e colunas 0-based.
    pub fn add_mapping(
        &mut self,
        gen_line: usize,
        gen_col: usize,
        source_idx: usize,
        orig_line: usize,
        orig_col: usize,
    ) {
        if source_idx >= self.sources.len() {
            return;
        }
        self.mappings.push(Mapping {
            gen_line,
            gen_col,
            source_idx,
            orig_line,
            orig_col,
        });
    }

    /// Serializa o Source Map v3 como JSON válido.
    pub fn to_json(&self) -> String {
        let mappings_str = self.encode_mappings();

        let mut out = String::new();
        out.push_str("{\"version\":3,\"file\":");
        push_json_string(&mut out, &self.generated_file);

        out.push_str(",\"sources\":[");
        for (i, src) in self.sources.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_json_string(&mut out, src);
        }

        out.push_str("],\"sourcesContent\":[");
        for (i, content) in self.sources_content.iter().enumerate() {
            if i > 0 {
                out.push(',');
            }
            push_json_string(&mut out, content);
        }

        out.push_str("],\"names\":[],\"mappings\":");
        push_json_string(&mut out, &mappings_str);
        out.push('}');
        out
    }

    fn encode_mappings(&self) -> String {
        if self.mappings.is_empty() {
            return String::new();
        }

        let mut sorted = self.mappings.clone();
        sorted.sort_by_key(|m| (m.gen_line, m.gen_col));
        // Em caso de múltiplos mapeamentos na mesma posição (linha, coluna) gerada, mantém o último.
        let mut deduped: Vec<Mapping> = Vec::with_capacity(sorted.len());
        for m in sorted {
            if let Some(last) = deduped.last_mut() {
                if last.gen_line == m.gen_line && last.gen_col == m.gen_col {
                    *last = m;
                    continue;
                }
            }
            deduped.push(m);
        }

        let mut out = String::new();
        let mut current_line = 0usize;
        let mut first_in_line = true;

        let mut prev_gen_col = 0i64;
        let mut prev_source_idx = 0i64;
        let mut prev_orig_line = 0i64;
        let mut prev_orig_col = 0i64;

        for m in deduped {
            while current_line < m.gen_line {
                out.push(';');
                current_line += 1;
                prev_gen_col = 0;
                first_in_line = true;
            }

            if !first_in_line {
                out.push(',');
            }
            first_in_line = false;

            let gen_col = m.gen_col as i64;
            let source_idx = m.source_idx as i64;
            let orig_line = m.orig_line as i64;
            let orig_col = m.orig_col as i64;

            encode_vlq_into(gen_col - prev_gen_col, &mut out);
            encode_vlq_into(source_idx - prev_source_idx, &mut out);
            encode_vlq_into(orig_line - prev_orig_line, &mut out);
            encode_vlq_into(orig_col - prev_orig_col, &mut out);

            prev_gen_col = gen_col;
            prev_source_idx = source_idx;
            prev_orig_line = orig_line;
            prev_orig_col = orig_col;
        }

        out
    }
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
            '\u{08}' => out.push_str("\\b"),
            '\u{0C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode_vlq_segment(segment: &str) -> Vec<i64> {
        let mut values = Vec::new();
        let bytes = segment.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let mut result = 0u64;
            let mut shift = 0u32;
            loop {
                let b = bytes[i];
                i += 1;
                let digit = BASE64_CHARS.iter().position(|&c| c == b).unwrap() as u64;
                let continuation = (digit & 0b10_0000) != 0;
                result |= (digit & 0b01_1111) << shift;
                shift += 5;
                if !continuation {
                    break;
                }
            }
            let is_neg = (result & 1) == 1;
            let magnitude = (result >> 1) as i64;
            values.push(if is_neg { -magnitude } else { magnitude });
        }
        values
    }

    #[test]
    fn encodes_known_vlq_values() {
        assert_eq!(encode_vlq(0), "A");
        assert_eq!(encode_vlq(1), "C");
        assert_eq!(encode_vlq(-1), "D");
        assert_eq!(encode_vlq(16), "gB");
        assert_eq!(encode_vlq(-16), "hB");
        assert_eq!(encode_vlq(123456), "gkxH");

        for v in [0, 1, -1, 15, -15, 16, -16, 123456, -123456] {
            let encoded = encode_vlq(v);
            assert_eq!(decode_vlq_segment(&encoded), vec![v]);
        }
    }

    #[test]
    fn deduplicates_sources_by_name() {
        let mut builder = SourceMapBuilder::new("app.mjs");
        let a = builder.add_source("main.txr".to_string(), "main()".to_string());
        let b = builder.add_source("util.txr".to_string(), "fn f() -> num ( return 1 )".to_string());
        let a2 = builder.add_source("main.txr".to_string(), "ignored".to_string());
        assert_eq!(a, 0);
        assert_eq!(b, 1);
        assert_eq!(a2, 0);
        assert_eq!(builder.sources.len(), 2);
        assert_eq!(builder.sources_content[0], "main()");
    }

    #[test]
    fn encodes_multiline_multisource_mappings_in_order() {
        let mut builder = SourceMapBuilder::new("app.mjs");
        let s0 = builder.add_source("a.txr".to_string(), "line0\nline1\n".to_string());
        let s1 = builder.add_source("b.txr".to_string(), "x\ny\n".to_string());

        // Intencionalmente fora de ordem para testar ordenação.
        builder.add_mapping(3, 4, s1, 1, 2);
        builder.add_mapping(1, 2, s0, 0, 0);
        builder.add_mapping(1, 10, s0, 1, 4);

        let mappings = builder.encode_mappings();
        let lines: Vec<&str> = mappings.split(';').collect();
        assert_eq!(lines.len(), 4);
        assert_eq!(lines[0], "");
        assert_eq!(lines[2], "");

        // Linha 1: dois segmentos
        let segs_l1: Vec<&str> = lines[1].split(',').collect();
        assert_eq!(segs_l1.len(), 2);
        assert_eq!(decode_vlq_segment(segs_l1[0]), vec![2, 0, 0, 0]);
        assert_eq!(decode_vlq_segment(segs_l1[1]), vec![8, 0, 1, 4]);

        // Linha 3: col reseta para 0, mas source/orig_line/orig_col são deltas globais
        assert_eq!(decode_vlq_segment(lines[3]), vec![4, 1, 0, -2]);
    }

    #[test]
    fn serializes_valid_json_with_escapes() {
        let mut builder = SourceMapBuilder::new("dir\\app\"1.mjs");
        let s0 = builder.add_source(
            "src\\main.txr".to_string(),
            "console:printLine(\"a\")\r\n\tend".to_string(),
        );
        builder.add_mapping(0, 0, s0, 0, 0);

        let json = builder.to_json();
        assert_eq!(
            json,
            "{\"version\":3,\"file\":\"dir\\\\app\\\"1.mjs\",\"sources\":[\"src\\\\main.txr\"],\"sourcesContent\":[\"console:printLine(\\\"a\\\")\\r\\n\\tend\"],\"names\":[],\"mappings\":\"AAAA\"}"
        );
    }

    #[test]
    fn empty_mappings_produces_valid_json() {
        let builder = SourceMapBuilder::new("empty.mjs");
        assert_eq!(
            builder.to_json(),
            "{\"version\":3,\"file\":\"empty.mjs\",\"sources\":[],\"sourcesContent\":[],\"names\":[],\"mappings\":\"\"}"
        );
    }
}
