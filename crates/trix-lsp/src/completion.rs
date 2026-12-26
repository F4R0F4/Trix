use lsp_types::{
    CompletionItem, CompletionItemKind, Documentation, InsertTextFormat, MarkupContent, MarkupKind,
};

pub struct StdlibAction {
    pub name: &'static str,
    pub signature: &'static str,
    pub snippet: &'static str,
    pub doc: &'static str,
}

pub struct StdlibModule {
    pub name: &'static str,
    pub doc: &'static str,
    pub actions: &'static [StdlibAction],
}

pub const STDLIB_MODULES: &[StdlibModule] = &[
    StdlibModule {
        name: "console",
        doc: "Entrada e saída de terminal (assíncrono; `read*` exclusivo de `--target=node`).",
        actions: &[
            StdlibAction {
                name: "print",
                signature: "console:print(...args) -> void",
                snippet: "print(${1})",
                doc: "Escreve texto sem quebra de linha. Aceita strings interpoladas.",
            },
            StdlibAction {
                name: "printLine",
                signature: "console:printLine(...args) -> void",
                snippet: "printLine(${1})",
                doc: "Escreve texto com quebra de linha. Aceita strings interpoladas.",
            },
            StdlibAction {
                name: "read",
                signature: "console:read(prompt?: text) -> text",
                snippet: "read(${1})",
                doc: "Lê uma linha do usuário (`trim()`). Exclusivo de `--target=node`.",
            },
            StdlibAction {
                name: "readNum",
                signature: "console:readNum(prompt?: text) -> num",
                snippet: "readNum(${1})",
                doc: "Lê um número do usuário (aceita `,` e `.`). Exclusivo de `--target=node`.",
            },
            StdlibAction {
                name: "readChar",
                signature: "console:readChar(prompt?: text) -> char",
                snippet: "readChar(${1})",
                doc: "Lê o primeiro caractere após `trim()`. Exclusivo de `--target=node`.",
            },
            StdlibAction {
                name: "readBool",
                signature: "console:readBool(prompt?: text) -> bool",
                snippet: "readBool(${1})",
                doc: "Lê um booleano (`s`/`sim`/`true`/`1` ou `n`/`não`/`false`/`0`). Exclusivo de `--target=node`.",
            },
            StdlibAction {
                name: "readKey",
                signature: "console:readKey(prompt?: text) -> char",
                snippet: "readKey(${1})",
                doc: "Lê uma tecla em raw mode no TTY (fallback linha). Exclusivo de `--target=node`.",
            },
        ],
    },
    StdlibModule {
        name: "list",
        doc: "Operações síncronas sobre `list<T>`.",
        actions: &[
            StdlibAction {
                name: "len",
                signature: "list:len(xs: list<T>) -> num",
                snippet: "len(${1:xs})",
                doc: "Retorna o número de elementos da lista (puro).",
            },
            StdlibAction {
                name: "slice",
                signature: "list:slice(xs: list<T>, start: num, end: num) -> list<T>",
                snippet: "slice(${1:xs}, ${2:0}, ${3:1})",
                doc: "Retorna uma nova cópia do intervalo `[start, end)` (puro).",
            },
            StdlibAction {
                name: "concat",
                signature: "list:concat(a: list<T>, b: list<T>) -> list<T>",
                snippet: "concat(${1:a}, ${2:b})",
                doc: "Concatena duas listas do mesmo tipo `T` em uma nova lista (puro).",
            },
            StdlibAction {
                name: "push",
                signature: "list:push(mut xs: list<T>, val: T) -> void",
                snippet: "push(${1:xs}, ${2:val})",
                doc: "Adiciona um elemento ao final da lista mutável.",
            },
            StdlibAction {
                name: "pop",
                signature: "list:pop(mut xs: list<T>) -> T",
                snippet: "pop(${1:xs})",
                doc: "Remove e retorna o último elemento (`RangeError` se vazia).",
            },
            StdlibAction {
                name: "removeAt",
                signature: "list:removeAt(mut xs: list<T>, idx: num) -> T",
                snippet: "removeAt(${1:xs}, ${2:0})",
                doc: "Remove e retorna o elemento no índice `idx` (`RangeError` se inválido).",
            },
            StdlibAction {
                name: "clear",
                signature: "list:clear(mut xs: list<T>) -> void",
                snippet: "clear(${1:xs})",
                doc: "Esvazia a lista in-place.",
            },
        ],
    },
    StdlibModule {
        name: "map",
        doc: "Operações síncronas sobre `map<K, V>` (chaves `K` primitivas).",
        actions: &[
            StdlibAction {
                name: "len",
                signature: "map:len(m: map<K, V>) -> num",
                snippet: "len(${1:m})",
                doc: "Retorna a quantidade de pares chave-valor (puro).",
            },
            StdlibAction {
                name: "has",
                signature: "map:has(m: map<K, V>, k: K) -> bool",
                snippet: "has(${1:m}, ${2:k})",
                doc: "Verifica se a chave `k` existe no mapa (puro).",
            },
            StdlibAction {
                name: "getOr",
                signature: "map:getOr(m: map<K, V>, k: K, fallback: V) -> V",
                snippet: "getOr(${1:m}, ${2:k}, ${3:fallback})",
                doc: "Retorna o valor associado a `k`, ou `fallback` se ausente (puro).",
            },
            StdlibAction {
                name: "keys",
                signature: "map:keys(m: map<K, V>) -> list<K>",
                snippet: "keys(${1:m})",
                doc: "Retorna as chaves em ordem de inserção (puro).",
            },
            StdlibAction {
                name: "values",
                signature: "map:values(m: map<K, V>) -> list<V>",
                snippet: "values(${1:m})",
                doc: "Retorna os valores em ordem de inserção (puro).",
            },
            StdlibAction {
                name: "set",
                signature: "map:set(mut m: map<K, V>, k: K, val: V) -> void",
                snippet: "set(${1:m}, ${2:k}, ${3:val})",
                doc: "Insere ou atualiza a entrada `k -> val` no mapa mutável.",
            },
            StdlibAction {
                name: "remove",
                signature: "map:remove(mut m: map<K, V>, k: K) -> bool",
                snippet: "remove(${1:m}, ${2:k})",
                doc: "Remove `k` do mapa; retorna `true` se existia.",
            },
            StdlibAction {
                name: "clear",
                signature: "map:clear(mut m: map<K, V>) -> void",
                snippet: "clear(${1:m})",
                doc: "Remove todas as entradas do mapa in-place.",
            },
        ],
    },
    StdlibModule {
        name: "math",
        doc: "Funções matemáticas puras (síncrono; permitido em `fn` e `let`).",
        actions: &[
            StdlibAction {
                name: "abs",
                signature: "math:abs(x: num) -> num",
                snippet: "abs(${1:x})",
                doc: "Valor absoluto de `x`.",
            },
            StdlibAction {
                name: "floor",
                signature: "math:floor(x: num) -> num",
                snippet: "floor(${1:x})",
                doc: "Arredonda `x` para baixo.",
            },
            StdlibAction {
                name: "ceil",
                signature: "math:ceil(x: num) -> num",
                snippet: "ceil(${1:x})",
                doc: "Arredonda `x` para cima.",
            },
            StdlibAction {
                name: "round",
                signature: "math:round(x: num) -> num",
                snippet: "round(${1:x})",
                doc: "Arredonda `x` para o inteiro mais próximo.",
            },
            StdlibAction {
                name: "sqrt",
                signature: "math:sqrt(x: num) -> num",
                snippet: "sqrt(${1:x})",
                doc: "Raiz quadrada de `x`.",
            },
            StdlibAction {
                name: "min",
                signature: "math:min(a: num, b: num) -> num",
                snippet: "min(${1:a}, ${2:b})",
                doc: "Menor valor entre `a` e `b`.",
            },
            StdlibAction {
                name: "max",
                signature: "math:max(a: num, b: num) -> num",
                snippet: "max(${1:a}, ${2:b})",
                doc: "Maior valor entre `a` e `b`.",
            },
            StdlibAction {
                name: "pow",
                signature: "math:pow(a: num, b: num) -> num",
                snippet: "pow(${1:a}, ${2:b})",
                doc: "Eleva `a` à potência `b`.",
            },
        ],
    },
    StdlibModule {
        name: "text",
        doc: "Manipulação pura de strings `text` (síncrono; permitido em `fn` e `let`).",
        actions: &[
            StdlibAction {
                name: "len",
                signature: "text:len(s: text) -> num",
                snippet: "len(${1:s})",
                doc: "Comprimento da string.",
            },
            StdlibAction {
                name: "upper",
                signature: "text:upper(s: text) -> text",
                snippet: "upper(${1:s})",
                doc: "Converte para maiúsculas.",
            },
            StdlibAction {
                name: "lower",
                signature: "text:lower(s: text) -> text",
                snippet: "lower(${1:s})",
                doc: "Converte para minúsculas.",
            },
            StdlibAction {
                name: "trim",
                signature: "text:trim(s: text) -> text",
                snippet: "trim(${1:s})",
                doc: "Remove espaços nas extremidades.",
            },
            StdlibAction {
                name: "contains",
                signature: "text:contains(s: text, sub: text) -> bool",
                snippet: "contains(${1:s}, ${2:sub})",
                doc: "Verifica se `s` contém `sub`.",
            },
            StdlibAction {
                name: "replace",
                signature: "text:replace(s: text, from: text, to: text) -> text",
                snippet: "replace(${1:s}, ${2:from}, ${3:to})",
                doc: "Substitui todas as ocorrências de `from` por `to`.",
            },
            StdlibAction {
                name: "split",
                signature: "text:split(s: text, sep: text) -> list<text>",
                snippet: "split(${1:s}, ${2:sep})",
                doc: "Divide `s` pelo separador `sep`.",
            },
            StdlibAction {
                name: "join",
                signature: "text:join(parts: list<text>, sep: text) -> text",
                snippet: "join(${1:parts}, ${2:sep})",
                doc: "Junta uma lista de strings com o separador `sep`.",
            },
        ],
    },
    StdlibModule {
        name: "json",
        doc: "Serialização e parsing JSON tipado (puro; apenas `map<text, V>`).",
        actions: &[
            StdlibAction {
                name: "stringify",
                signature: "json:stringify(val: T) -> text",
                snippet: "stringify(${1:val})",
                doc: "Serializa escalar, `list<T>`, `map<text, V>` ou `struct` para JSON.",
            },
            StdlibAction {
                name: "parse",
                signature: "json:parse(raw: text) -> T",
                snippet: "parse(${1:raw})",
                doc: "Converte JSON para o tipo esperado `T` no contexto.",
            },
        ],
    },
    StdlibModule {
        name: "convert",
        doc: "Conversões explícitas de tipo (puro; permitido em `fn` e `let`).",
        actions: &[
            StdlibAction {
                name: "toText",
                signature: "convert:toText(val: num|bool|char|text) -> text",
                snippet: "toText(${1:val})",
                doc: "Converte `num`, `bool`, `char` ou `text` para `text`.",
            },
            StdlibAction {
                name: "toNum",
                signature: "convert:toNum(val: text|bool) -> num",
                snippet: "toNum(${1:val})",
                doc: "Converte `text` (aceita `,` e `.`) ou `bool` para `num`.",
            },
            StdlibAction {
                name: "toBool",
                signature: "convert:toBool(val: num|text) -> bool",
                snippet: "toBool(${1:val})",
                doc: "Converte `num` (`0` -> `false`) ou `text` para `bool`.",
            },
        ],
    },
    StdlibModule {
        name: "file",
        doc: "Sistema de arquivos assíncrono (`node:fs/promises`; exclusivo de `--target=node`).",
        actions: &[
            StdlibAction {
                name: "read",
                signature: "file:read(path: text) -> text",
                snippet: "read(${1:path})",
                doc: "Lê arquivo UTF-8. Exclusivo de `--target=node`.",
            },
            StdlibAction {
                name: "write",
                signature: "file:write(path: text, content: text) -> void",
                snippet: "write(${1:path}, ${2:content})",
                doc: "Sobrescreve arquivo UTF-8. Exclusivo de `--target=node`.",
            },
            StdlibAction {
                name: "append",
                signature: "file:append(path: text, content: text) -> void",
                snippet: "append(${1:path}, ${2:content})",
                doc: "Acrescenta conteúdo ao final do arquivo UTF-8. Exclusivo de `--target=node`.",
            },
            StdlibAction {
                name: "exists",
                signature: "file:exists(path: text) -> bool",
                snippet: "exists(${1:path})",
                doc: "Verifica se o arquivo existe. Exclusivo de `--target=node`.",
            },
        ],
    },
    StdlibModule {
        name: "time",
        doc: "Tempo e espera cooperativa (impuro; proibido em `fn` e `let`).",
        actions: &[
            StdlibAction {
                name: "now",
                signature: "time:now() -> num",
                snippet: "now()",
                doc: "Timestamp atual em milissegundos (`Date.now()`).",
            },
            StdlibAction {
                name: "sleep",
                signature: "time:sleep(ms: num) -> void",
                snippet: "sleep(${1:100})",
                doc: "Aguarda `ms` milissegundos (cancelável por `kill:`).",
            },
        ],
    },
    StdlibModule {
        name: "http",
        doc: "Requisições HTTP assíncronas via `fetch` (canceláveis por `kill:`).",
        actions: &[
            StdlibAction {
                name: "get",
                signature: "http:get(url: text) -> text",
                snippet: "get(${1:url})",
                doc: "Executa HTTP GET e retorna o corpo como `text`.",
            },
            StdlibAction {
                name: "post",
                signature: "http:post(url: text, body: text) -> text",
                snippet: "post(${1:url}, ${2:body})",
                doc: "Executa HTTP POST (`text/plain; charset=utf-8`).",
            },
            StdlibAction {
                name: "postJson",
                signature: "http:postJson(url: text, body: text) -> text",
                snippet: "postJson(${1:url}, ${2:body})",
                doc: "Executa HTTP POST (`application/json`).",
            },
        ],
    },
    StdlibModule {
        name: "dom",
        doc: "Manipulação de DOM, CSS e eventos no navegador/WebView (impuro; exclusivo de `--target=web` / `trix-desktop`).",
        actions: &[
            StdlibAction {
                name: "setHtml",
                signature: "dom:setHtml(selector: text, html: text) -> void",
                snippet: "setHtml(${1:selector}, ${2:html})",
                doc: "Define `innerHTML` do primeiro elemento que casa com `selector` (aceita interpolação; proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "setText",
                signature: "dom:setText(selector: text, value: text) -> void",
                snippet: "setText(${1:selector}, ${2:value})",
                doc: "Define `textContent` do elemento (seguro contra XSS; aceita interpolação; proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "appendHtml",
                signature: "dom:appendHtml(selector: text, html: text) -> void",
                snippet: "appendHtml(${1:selector}, ${2:html})",
                doc: "Insere HTML no fim do elemento via `insertAdjacentHTML('beforeend', ...)` (aceita interpolação; proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "appendCss",
                signature: "dom:appendCss(css: text) -> void",
                snippet: "appendCss(${1:css})",
                doc: "Injeta `<style>` em `document.head` com deduplicação automática por conteúdo (aceita interpolação; proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "setCss",
                signature: "dom:setCss(id: text, css: text) -> void",
                snippet: "setCss(${1:id}, ${2:css})",
                doc: "Cria ou atualiza `<style data-trix-css=\"<id>\">` em `document.head` (aceita interpolação; proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "remove",
                signature: "dom:remove(selector: text) -> void",
                snippet: "remove(${1:selector})",
                doc: "Remove o primeiro elemento que casa com `selector`, se existir (proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "value",
                signature: "dom:value(selector: text) -> text",
                snippet: "value(${1:selector})",
                doc: "Lê `.value` de `<input>`, `<select>` ou `<textarea>` (`\"\"` se ausente). Síncrono e impuro.",
            },
            StdlibAction {
                name: "setValue",
                signature: "dom:setValue(selector: text, value: text) -> void",
                snippet: "setValue(${1:selector}, ${2:value})",
                doc: "Escreve `.value` no elemento encontrado (proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "addClass",
                signature: "dom:addClass(selector: text, cls: text) -> void",
                snippet: "addClass(${1:selector}, ${2:cls})",
                doc: "Adiciona a classe CSS `cls` via `classList.add(cls)` (proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "removeClass",
                signature: "dom:removeClass(selector: text, cls: text) -> void",
                snippet: "removeClass(${1:selector}, ${2:cls})",
                doc: "Remove a classe CSS `cls` via `classList.remove(cls)` (proibido em expressão, `fn` e `let`).",
            },
            StdlibAction {
                name: "waitEvent",
                signature: "dom:waitEvent(selector: text, event: text) -> text",
                snippet: "waitEvent(${1:selector}, ${2:event})",
                doc: "Aguarda o próximo evento `event` em `selector` e retorna `selector` (ou `\"\"` se ausente/abortado). Assíncrono, cancelável via `kill:`.",
            },
            StdlibAction {
                name: "waitClick",
                signature: "dom:waitClick(selectors: list<text>) -> text",
                snippet: "waitClick(${1:selectors})",
                doc: "Aguarda o primeiro clique em qualquer seletor da lista e retorna o seletor clicado (ou `\"\"` se abortado). Assíncrono, cancelável via `kill:`.",
            },
        ],
    },
];

pub fn find_module(name: &str) -> Option<&'static StdlibModule> {
    STDLIB_MODULES.iter().find(|m| m.name == name)
}

pub fn find_action(module: &str, action: &str) -> Option<&'static StdlibAction> {
    find_module(module)?.actions.iter().find(|a| a.name == action)
}

pub fn module_action_completions(module_name: &str) -> Option<Vec<CompletionItem>> {
    let module = find_module(module_name)?;
    Some(
        module
            .actions
            .iter()
            .map(|act| CompletionItem {
                label: act.name.to_string(),
                kind: Some(CompletionItemKind::FUNCTION),
                detail: Some(act.signature.to_string()),
                documentation: Some(Documentation::MarkupContent(MarkupContent {
                    kind: MarkupKind::Markdown,
                    value: act.doc.to_string(),
                })),
                insert_text: Some(act.snippet.to_string()),
                insert_text_format: Some(InsertTextFormat::SNIPPET),
                ..Default::default()
            })
            .collect(),
    )
}

pub fn module_name_completions() -> Vec<CompletionItem> {
    STDLIB_MODULES
        .iter()
        .map(|m| CompletionItem {
            label: m.name.to_string(),
            kind: Some(CompletionItemKind::MODULE),
            detail: Some(format!("módulo stdlib ({}:...)", m.name)),
            documentation: Some(Documentation::MarkupContent(MarkupContent {
                kind: MarkupKind::Markdown,
                value: m.doc.to_string(),
            })),
            ..Default::default()
        })
        .collect()
}

pub fn directive_snippets() -> Vec<CompletionItem> {
    vec![
        CompletionItem {
            label: "attribute".to_string(),
            kind: Some(CompletionItemKind::SNIPPET),
            detail: Some("attribute:nome = valor".to_string()),
            documentation: Some(Documentation::String(
                "Atribui um valor a uma variável mutável, campo ou índice.".to_string(),
            )),
            insert_text: Some("attribute:${1:nome} = ${2:valor}".to_string()),
            insert_text_format: Some(InsertTextFormat::SNIPPET),
            ..Default::default()
        },
        CompletionItem {
            label: "load".to_string(),
            kind: Some(CompletionItemKind::SNIPPET),
            detail: Some("load:bloco(args)".to_string()),
            documentation: Some(Documentation::String(
                "Executa um bloco nomeado de forma idempotente.".to_string(),
            )),
            insert_text: Some("load:${1:bloco}(${2})".to_string()),
            insert_text_format: Some(InsertTextFormat::SNIPPET),
            ..Default::default()
        },
        CompletionItem {
            label: "kill".to_string(),
            kind: Some(CompletionItemKind::SNIPPET),
            detail: Some("kill:bloco()".to_string()),
            documentation: Some(Documentation::String(
                "Aborta cooperativamente um bloco em execução.".to_string(),
            )),
            insert_text: Some("kill:${1:bloco}()".to_string()),
            insert_text_format: Some(InsertTextFormat::SNIPPET),
            ..Default::default()
        },
    ]
}

pub fn builtin_type_completions() -> Vec<CompletionItem> {
    [
        ("num", "Número IEEE 754 (f64)"),
        ("text", "String UTF-8"),
        ("char", "Caractere único"),
        ("bool", "Booleano (true | false)"),
        ("list", "Lista genérica list<T>"),
        ("map", "Mapa genérico map<K, V> (K primitivo)"),
    ]
    .into_iter()
    .map(|(name, desc)| CompletionItem {
        label: name.to_string(),
        kind: Some(CompletionItemKind::TYPE_PARAMETER),
        detail: Some(desc.to_string()),
        ..Default::default()
    })
    .collect()
}

pub fn keyword_completions() -> Vec<CompletionItem> {
    [
        "vars", "struct", "fn", "return", "import", "extern", "async", "let", "if", "then", "else",
        "end", "while", "for", "in", "break", "continue", "try", "catch", "throw", "or", "and",
        "not", "true", "false",
    ]
    .into_iter()
    .map(|kw| CompletionItem {
        label: kw.to_string(),
        kind: Some(CompletionItemKind::KEYWORD),
        ..Default::default()
    })
    .collect()
}
