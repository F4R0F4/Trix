"use strict";

const vscode = require("vscode");
const { execFile, spawn } = require("node:child_process");
const path = require("node:path");

const MAX_BUFFER = 10 * 1024 * 1024;
const INIT_TIMEOUT_MS = 5000;
const REQUEST_TIMEOUT_MS = 10000;
const SHUTDOWN_TIMEOUT_MS = 800;

const STDLIB_COMPLETIONS = {
  console: [
    {
      label: "print",
      insert: "print($0)",
      detail: "(...) -> void",
      doc: "Escreve no terminal sem quebra de linha. (Assíncrono/impuro — proibido em `fn` e `let`.)",
    },
    {
      label: "printLine",
      insert: "printLine($0)",
      detail: "(...) -> void",
      doc: "Escreve no terminal com quebra de linha. (Assíncrono/impuro — proibido em `fn` e `let`.)",
    },
    {
      label: "read",
      insert: "read($0)",
      detail: "(prompt?) -> text",
      doc: "Lê uma linha do terminal como `text` (com `trim()`). Cancelável via `kill:`.",
    },
    {
      label: "readNum",
      insert: "readNum($0)",
      detail: "(prompt?) -> num",
      doc: "Lê e converte uma linha para `num` (aceita `,` ou `.`). Cancelável via `kill:`.",
    },
    {
      label: "readChar",
      insert: "readChar($0)",
      detail: "(prompt?) -> char",
      doc: "Lê uma linha e retorna o primeiro caractere. Cancelável via `kill:`.",
    },
    {
      label: "readBool",
      insert: "readBool($0)",
      detail: "(prompt?) -> bool",
      doc: "Lê `y/yes/s/sim/true/1` ou `n/no/nao/não/false/0`. Cancelável via `kill:`.",
    },
    {
      label: "readKey",
      insert: "readKey($0)",
      detail: "(prompt?) -> char",
      doc: "Captura uma única tecla imediatamente, sem Enter. Cancelável via `kill:`.",
    },
  ],
  list: [
    {
      label: "len",
      insert: "len(${1:xs})",
      detail: "(list<T>) -> num",
      doc: "Retorna a quantidade de elementos de `xs`. (Síncrono e puro.)",
    },
    {
      label: "push",
      insert: "push(${1:xs}, ${2:valor})",
      detail: "(list<T>, T) -> void",
      doc: "Adiciona `valor` ao final de `xs`. (Mutador.)",
    },
    {
      label: "pop",
      insert: "pop(${1:xs})",
      detail: "(list<T>) -> T",
      doc: "Remove e retorna o último elemento de `xs` (`RangeError` se vazia). (Mutador.)",
    },
    {
      label: "removeAt",
      insert: "removeAt(${1:xs}, ${2:idx})",
      detail: "(xs: list<T>, idx: num) -> T",
      doc: "Remove e retorna o elemento no índice `idx` de `xs` (`RangeError` se fora dos limites ou não inteiro; aceito como instrução ou expressão). (Mutador.)",
    },
    {
      label: "clear",
      insert: "clear(${1:xs})",
      detail: "(list<T>) -> void",
      doc: "Esvazia `xs` in-place. (Mutador.)",
    },
    {
      label: "slice",
      insert: "slice(${1:xs}, ${2:inicio}, ${3:fim})",
      detail: "(list<T>, num, num) -> list<T>",
      doc: "Retorna uma nova lista com cópia de `[inicio, fim)`. (Síncrono e puro.)",
    },
    {
      label: "concat",
      insert: "concat(${1:a}, ${2:b})",
      detail: "(list<T>, list<T>) -> list<T>",
      doc: "Retorna uma nova lista unindo `a` e `b`. (Síncrono e puro.)",
    },
  ],
  map: [
    {
      label: "len",
      insert: "len(${1:m})",
      detail: "(map<K, V>) -> num",
      doc: "Retorna a quantidade de pares chave-valor de `m`. (Síncrono e puro.)",
    },
    {
      label: "has",
      insert: "has(${1:m}, ${2:chave})",
      detail: "(map<K, V>, K) -> bool",
      doc: "Indica se `chave` existe em `m`. (Síncrono e puro.)",
    },
    {
      label: "getOr",
      insert: "getOr(${1:m}, ${2:chave}, ${3:fallback})",
      detail: "(map<K, V>, K, V) -> V",
      doc: "Retorna o valor associado a `chave` ou `fallback` se ausente. (Síncrono e puro.)",
    },
    {
      label: "keys",
      insert: "keys(${1:m})",
      detail: "(map<K, V>) -> list<K>",
      doc: "Retorna uma lista com todas as chaves de `m` em ordem de inserção. (Síncrono e puro.)",
    },
    {
      label: "values",
      insert: "values(${1:m})",
      detail: "(map<K, V>) -> list<V>",
      doc: "Retorna uma lista com todos os valores de `m` em ordem de inserção. (Síncrono e puro.)",
    },
    {
      label: "set",
      insert: "set(${1:m}, ${2:chave}, ${3:valor})",
      detail: "(map<K, V>, K, V) -> void",
      doc: "Define ou atualiza `chave` com `valor` em `m`. (Mutador.)",
    },
    {
      label: "remove",
      insert: "remove(${1:m}, ${2:chave})",
      detail: "(map<K, V>, K) -> bool",
      doc: "Remove `chave` de `m` e retorna `true` se existia (`false` caso contrário; aceito como instrução ou expressão). (Mutador.)",
    },
    {
      label: "clear",
      insert: "clear(${1:m})",
      detail: "(map<K, V>) -> void",
      doc: "Remove todas as entradas de `m` in-place. (Mutador.)",
    },
  ],
  math: [
    {
      label: "abs",
      insert: "abs(${1:x})",
      detail: "(num) -> num",
      doc: "Valor absoluto de `x`. (Síncrono e puro.)",
    },
    {
      label: "floor",
      insert: "floor(${1:x})",
      detail: "(num) -> num",
      doc: "Arredonda `x` para baixo. (Síncrono e puro.)",
    },
    {
      label: "ceil",
      insert: "ceil(${1:x})",
      detail: "(num) -> num",
      doc: "Arredonda `x` para cima. (Síncrono e puro.)",
    },
    {
      label: "round",
      insert: "round(${1:x})",
      detail: "(num) -> num",
      doc: "Arredonda `x` para o inteiro mais próximo. (Síncrono e puro.)",
    },
    {
      label: "sqrt",
      insert: "sqrt(${1:x})",
      detail: "(num) -> num",
      doc: "Raiz quadrada de `x`. (Síncrono e puro.)",
    },
    {
      label: "min",
      insert: "min(${1:a}, ${2:b})",
      detail: "(num, num) -> num",
      doc: "Retorna o menor valor entre `a` e `b`. (Síncrono e puro.)",
    },
    {
      label: "max",
      insert: "max(${1:a}, ${2:b})",
      detail: "(num, num) -> num",
      doc: "Retorna o maior valor entre `a` e `b`. (Síncrono e puro.)",
    },
    {
      label: "pow",
      insert: "pow(${1:base}, ${2:exp})",
      detail: "(num, num) -> num",
      doc: "Calcula `base ** exp`. (Síncrono e puro.)",
    },
  ],
  text: [
    {
      label: "len",
      insert: "len(${1:s})",
      detail: "(text) -> num",
      doc: "Número de caracteres de `s`. (Síncrono e puro.)",
    },
    {
      label: "upper",
      insert: "upper(${1:s})",
      detail: "(text) -> text",
      doc: "Converte `s` para maiúsculas. (Síncrono e puro.)",
    },
    {
      label: "lower",
      insert: "lower(${1:s})",
      detail: "(text) -> text",
      doc: "Converte `s` para minúsculas. (Síncrono e puro.)",
    },
    {
      label: "trim",
      insert: "trim(${1:s})",
      detail: "(text) -> text",
      doc: "Remove espaços nas extremidades de `s`. (Síncrono e puro.)",
    },
    {
      label: "contains",
      insert: "contains(${1:s}, ${2:sub})",
      detail: "(text, text) -> bool",
      doc: "Indica se `sub` ocorre em `s`. (Síncrono e puro.)",
    },
    {
      label: "replace",
      insert: "replace(${1:s}, ${2:from}, ${3:to})",
      detail: "(text, text, text) -> text",
      doc: "Substitui todas as ocorrências de `from` por `to` em `s`. (Síncrono e puro.)",
    },
    {
      label: "split",
      insert: "split(${1:s}, ${2:sep})",
      detail: "(text, text) -> list<text>",
      doc: "Divide `s` usando o separador `sep`. (Síncrono e puro.)",
    },
    {
      label: "join",
      insert: "join(${1:parts}, ${2:sep})",
      detail: "(list<text>, text) -> text",
      doc: "Une os elementos de `parts` com `sep`. (Síncrono e puro.)",
    },
  ],
  json: [
    {
      label: "stringify",
      insert: "stringify(${1:val})",
      detail: "(T) -> text",
      doc: "Serializa escalar, `list<T>`, `map<text, V>` ou `struct` para JSON. (Síncrono e puro.)",
    },
    {
      label: "parse",
      insert: "parse(${1:raw})",
      detail: "(text) -> T",
      doc: "Desserializa JSON validando o schema do tipo esperado `T` no contexto. (Síncrono e puro.)",
    },
  ],
  convert: [
    {
      label: "toText",
      insert: "toText(${1:val})",
      detail: "(num | bool | char | text) -> text",
      doc: "Converte `num`, `bool`, `char` ou `text` explicitamente para `text`. (Síncrono e puro.)",
    },
    {
      label: "toNum",
      insert: "toNum(${1:val})",
      detail: "(text | bool) -> num",
      doc: "Converte `text` (aceita `,` ou `.`; lança `Error` se vazio ou inválido) ou `bool` (`true -> 1`, `false -> 0`) para `num`. (Síncrono e puro.)",
    },
    {
      label: "toBool",
      insert: "toBool(${1:val})",
      detail: "(num | text) -> bool",
      doc: "Converte `num` (`0 -> false`, demais finitos -> `true`) ou `text` (`true/1/s/sim/y/yes` ou `false/0/n/nao/não/no`; lança `Error` se inválido) para `bool`. (Síncrono e puro.)",
    },
  ],
  file: [
    {
      label: "read",
      insert: "read(${1:path})",
      detail: "(text) -> text",
      doc: "Lê arquivo UTF-8. (Assíncrono/impuro — proibido em `fn` e `let`.)",
    },
    {
      label: "write",
      insert: "write(${1:path}, ${2:content})",
      detail: "(text, text) -> void",
      doc: "Escreve/sobrescreve arquivo UTF-8. (Assíncrono/impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "append",
      insert: "append(${1:path}, ${2:content})",
      detail: "(text, text) -> void",
      doc: "Acrescenta conteúdo ao final do arquivo UTF-8. (Assíncrono/impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "exists",
      insert: "exists(${1:path})",
      detail: "(text) -> bool",
      doc: "Verifica se o caminho existe. (Assíncrono/impuro — proibido em `fn` e `let`.)",
    },
  ],
  time: [
    {
      label: "now",
      insert: "now()",
      detail: "() -> num",
      doc: "Timestamp atual em milissegundos (`Date.now()`). (Síncrono/impuro — proibido em `fn` e `let`.)",
    },
    {
      label: "sleep",
      insert: "sleep(${1:ms})",
      detail: "(num) -> void",
      doc: "Aguarda `ms` milissegundos. Cancelável via `kill:`. (Assíncrono/impuro — proibido em expressão, `fn` e `let`.)",
    },
  ],
  http: [
    {
      label: "get",
      insert: "get(${1:url})",
      detail: "(text) -> text",
      doc: "Requisição HTTP `GET` retornando o corpo como `text`. Cancelável via `kill:`.",
    },
    {
      label: "post",
      insert: "post(${1:url}, ${2:body})",
      detail: "(text, text) -> text",
      doc: "Requisição HTTP `POST` (`text/plain; charset=utf-8`). Cancelável via `kill:`.",
    },
    {
      label: "postJson",
      insert: "postJson(${1:url}, ${2:body})",
      detail: "(text, text) -> text",
      doc: "Requisição HTTP `POST` (`application/json`). Cancelável via `kill:`.",
    },
  ],
  dom: [
    {
      label: "setHtml",
      insert: "setHtml(${1:selector}, ${2:html})",
      detail: "(text, text) -> void",
      doc: "Define `innerHTML` do primeiro elemento que casa com `selector`. Aceita interpolação no HTML. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "setText",
      insert: "setText(${1:selector}, ${2:value})",
      detail: "(text, text) -> void",
      doc: "Define `textContent` do elemento (seguro contra XSS). Aceita interpolação no valor. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "appendHtml",
      insert: "appendHtml(${1:selector}, ${2:html})",
      detail: "(text, text) -> void",
      doc: "Insere HTML no fim do elemento via `insertAdjacentHTML('beforeend', ...)`. Aceita interpolação no HTML. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "appendCss",
      insert: "appendCss(${1:css})",
      detail: "(text) -> void",
      doc: "Injeta `<style>` em `document.head` com deduplicação automática por conteúdo. Aceita interpolação. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "setCss",
      insert: "setCss(${1:id}, ${2:css})",
      detail: "(text, text) -> void",
      doc: "Cria ou atualiza `<style data-trix-css=\"<id>\">` em `document.head`. Aceita interpolação no CSS. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "remove",
      insert: "remove(${1:selector})",
      detail: "(text) -> void",
      doc: "Remove o elemento que casa com `selector`, se existir. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "value",
      insert: "value(${1:selector})",
      detail: "(text) -> text",
      doc: "Lê `.value` de `<input>`, `<select>` ou `<textarea>` (`\"\"` se ausente). (Exclusivo `--target=web`; síncrono e impuro.)",
    },
    {
      label: "setValue",
      insert: "setValue(${1:selector}, ${2:value})",
      detail: "(text, text) -> void",
      doc: "Escreve `.value` no elemento encontrado. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "addClass",
      insert: "addClass(${1:selector}, ${2:cls})",
      detail: "(text, text) -> void",
      doc: "Adiciona a classe CSS `cls` via `classList.add(cls)`. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "removeClass",
      insert: "removeClass(${1:selector}, ${2:cls})",
      detail: "(text, text) -> void",
      doc: "Remove a classe CSS `cls` via `classList.remove(cls)`. (Exclusivo `--target=web`; impuro — proibido em expressão, `fn` e `let`.)",
    },
    {
      label: "waitEvent",
      insert: "waitEvent(${1:selector}, ${2:event})",
      detail: "(text, text) -> text",
      doc: "Aguarda o próximo evento `event` em `selector` e retorna `selector` (ou `\"\"` se ausente/abortado). Assíncrono, cancelável via `kill:`.",
    },
    {
      label: "waitClick",
      insert: "waitClick(${1:selectors})",
      detail: "(list<text>) -> text",
      doc: "Aguarda o primeiro clique em qualquer seletor da lista e retorna o seletor clicado (ou `\"\"` se abortado). Assíncrono, cancelável via `kill:`.",
    },
  ],
  attribute: [
    {
      label: "variavel = valor",
      insert: "${1:target} = ${2:value}",
      detail: "attribute:alvo = valor",
      doc: "Atribuição reativa forçada e imediata; atualiza fórmulas `let` dependentes.",
      kind: "Keyword",
    },
  ],
  load: [
    {
      label: "bloco()",
      insert: "${1:main}(${2})",
      detail: "load:nome(args)",
      doc: "Ativa um bloco nomeado de forma idempotente (ignora se já estiver ativo).",
      kind: "Keyword",
    },
  ],
  kill: [
    {
      label: "bloco()",
      insert: "${1:main}()",
      detail: "kill:nome()",
      doc: "Encerra imediatamente um bloco ativo e aborta operações assíncronas via `AbortController`.",
      kind: "Keyword",
    },
  ],
};

const STDLIB_MODULES = [
  "console",
  "list",
  "map",
  "math",
  "text",
  "json",
  "convert",
  "file",
  "time",
  "http",
  "dom",
];

let activeLspClient = null;

function getExecutablePath() {
  const cfg = vscode.workspace.getConfiguration("trix");
  const value = cfg.get("executablePath");
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : "trix";
}

function getLspPath() {
  const cfg = vscode.workspace.getConfiguration("trix");
  const value = cfg.get("lspPath");
  return typeof value === "string" ? value.trim() : "";
}

function toVscodeRange(range) {
  if (!range || !range.start || !range.end) {
    return new vscode.Range(new vscode.Position(0, 0), new vscode.Position(0, 0));
  }
  return new vscode.Range(
    new vscode.Position(Math.max(0, Number(range.start.line) || 0), Math.max(0, Number(range.start.character) || 0)),
    new vscode.Position(Math.max(0, Number(range.end.line) || 0), Math.max(0, Number(range.end.character) || 0))
  );
}

function toLspPosition(position) {
  return {
    line: position.line,
    character: position.character,
  };
}

function toVscodeSeverity(severity) {
  switch (severity) {
    case 1:
      return vscode.DiagnosticSeverity.Error;
    case 2:
      return vscode.DiagnosticSeverity.Warning;
    case 3:
      return vscode.DiagnosticSeverity.Information;
    case 4:
      return vscode.DiagnosticSeverity.Hint;
    default:
      return vscode.DiagnosticSeverity.Error;
  }
}

function toVscodeCompletionKind(kind) {
  const map = {
    1: vscode.CompletionItemKind.Text,
    2: vscode.CompletionItemKind.Method,
    3: vscode.CompletionItemKind.Function,
    4: vscode.CompletionItemKind.Constructor,
    5: vscode.CompletionItemKind.Field,
    6: vscode.CompletionItemKind.Variable,
    7: vscode.CompletionItemKind.Class,
    8: vscode.CompletionItemKind.Interface,
    9: vscode.CompletionItemKind.Module,
    10: vscode.CompletionItemKind.Property,
    11: vscode.CompletionItemKind.Unit,
    12: vscode.CompletionItemKind.Value,
    13: vscode.CompletionItemKind.Enum,
    14: vscode.CompletionItemKind.Keyword,
    15: vscode.CompletionItemKind.Snippet,
    16: vscode.CompletionItemKind.Color,
    17: vscode.CompletionItemKind.File,
    18: vscode.CompletionItemKind.Reference,
    19: vscode.CompletionItemKind.Folder,
    20: vscode.CompletionItemKind.EnumMember,
    21: vscode.CompletionItemKind.Constant,
    22: vscode.CompletionItemKind.Struct,
    23: vscode.CompletionItemKind.Event,
    24: vscode.CompletionItemKind.Operator,
    25: vscode.CompletionItemKind.TypeParameter,
  };
  return map[kind] || vscode.CompletionItemKind.Text;
}

function toVscodeHover(result) {
  if (!result || result.contents === undefined || result.contents === null) {
    return undefined;
  }

  const convertPart = (part) => {
    if (typeof part === "string") {
      return new vscode.MarkdownString(part);
    }
    if (part && typeof part === "object") {
      if (typeof part.kind === "string" && typeof part.value === "string") {
        if (part.kind === "markdown") {
          return new vscode.MarkdownString(part.value);
        }
        return part.value;
      }
      if (typeof part.language === "string" && typeof part.value === "string") {
        const md = new vscode.MarkdownString();
        md.appendCodeblock(part.value, part.language);
        return md;
      }
    }
    return undefined;
  };

  let contents;
  if (Array.isArray(result.contents)) {
    contents = result.contents.map(convertPart).filter(Boolean);
    if (contents.length === 0) return undefined;
  } else {
    contents = convertPart(result.contents);
    if (!contents) return undefined;
  }

  const range = result.range ? toVscodeRange(result.range) : undefined;
  return new vscode.Hover(contents, range);
}

function toVscodeLocations(result) {
  if (!result) return undefined;
  const items = Array.isArray(result) ? result : [result];
  const locations = [];

  for (const item of items) {
    if (!item || typeof item !== "object") continue;
    if (typeof item.uri === "string" && item.range) {
      locations.push(new vscode.Location(vscode.Uri.parse(item.uri), toVscodeRange(item.range)));
    } else if (typeof item.targetUri === "string" && (item.targetSelectionRange || item.targetRange)) {
      locations.push(
        new vscode.Location(
          vscode.Uri.parse(item.targetUri),
          toVscodeRange(item.targetSelectionRange || item.targetRange)
        )
      );
    }
  }

  return locations.length > 0 ? locations : undefined;
}

function toVscodeCompletionItems(result) {
  if (!result) return undefined;
  const rawItems = Array.isArray(result) ? result : Array.isArray(result.items) ? result.items : [];
  if (rawItems.length === 0) return [];

  return rawItems.map((entry) => {
    const item = new vscode.CompletionItem(entry.label, toVscodeCompletionKind(entry.kind));
    if (typeof entry.detail === "string") {
      item.detail = entry.detail;
    }
    if (typeof entry.sortText === "string") {
      item.sortText = entry.sortText;
    }
    if (typeof entry.filterText === "string") {
      item.filterText = entry.filterText;
    }
    if (typeof entry.documentation === "string") {
      item.documentation = new vscode.MarkdownString(entry.documentation);
    } else if (entry.documentation && typeof entry.documentation.value === "string") {
      item.documentation =
        entry.documentation.kind === "markdown"
          ? new vscode.MarkdownString(entry.documentation.value)
          : entry.documentation.value;
    }
    if (typeof entry.insertText === "string") {
      if (entry.insertTextFormat === 2) {
        item.insertText = new vscode.SnippetString(entry.insertText);
      } else {
        item.insertText = entry.insertText;
      }
    }
    return item;
  });
}

function toVscodeTextEdits(result) {
  if (!Array.isArray(result) || result.length === 0) {
    return [];
  }
  return result
    .filter((e) => e && e.range && typeof e.newText === "string")
    .map((e) => vscode.TextEdit.replace(toVscodeRange(e.range), e.newText));
}

class TrixLspClient {
  constructor(diagnosticCollection, onFallback) {
    this.diagnosticCollection = diagnosticCollection;
    this.onFallback = onFallback;
    this.proc = null;
    this.ready = false;
    this.disposed = false;
    this.nextId = 1;
    this.pending = new Map();
    this.readBuffer = Buffer.alloc(0);
  }

  isReady() {
    return this.ready && this.proc !== null && !this.disposed;
  }

  resolveCandidates() {
    const explicitLsp = getLspPath();
    if (explicitLsp.length > 0) {
      return [{ cmd: explicitLsp, args: [] }];
    }
    const exe = getExecutablePath();
    return [
      { cmd: exe, args: ["lsp"] },
      { cmd: "trix-lsp", args: [] },
    ];
  }

  async start() {
    const candidates = this.resolveCandidates();
    for (const candidate of candidates) {
      if (this.disposed) return false;
      const ok = await this.trySpawnCandidate(candidate);
      if (ok) {
        return true;
      }
    }
    return false;
  }

  trySpawnCandidate(candidate) {
    return new Promise((resolve) => {
      const workspaceFolder =
        vscode.workspace.workspaceFolders && vscode.workspace.workspaceFolders.length > 0
          ? vscode.workspace.workspaceFolders[0]
          : undefined;
      const cwd = workspaceFolder ? workspaceFolder.uri.fsPath : undefined;

      let settled = false;
      const finish = (ok) => {
        if (settled) return;
        settled = true;
        resolve(ok);
      };

      let child;
      try {
        child = spawn(candidate.cmd, candidate.args, {
          cwd,
          stdio: ["pipe", "pipe", "pipe"],
        });
      } catch {
        finish(false);
        return;
      }

      this.proc = child;
      this.readBuffer = Buffer.alloc(0);
      this.ready = false;

      const cleanupFailedAttempt = () => {
        if (this.proc === child) {
          this.proc = null;
          this.ready = false;
          this.readBuffer = Buffer.alloc(0);
          this.rejectAllPending(new Error("LSP process terminated"));
        }
        try {
          if (!child.killed) child.kill();
        } catch {
          // ignore
        }
      };

      child.on("error", () => {
        if (!settled) {
          cleanupFailedAttempt();
          finish(false);
          return;
        }
        this.handleUnexpectedExit(child);
      });

      child.on("exit", () => {
        if (!settled) {
          cleanupFailedAttempt();
          finish(false);
          return;
        }
        this.handleUnexpectedExit(child);
      });

      if (child.stdin) {
        child.stdin.on("error", () => {
          // Avoid unhandled EPIPE when server closes early
        });
      }

      if (child.stdout) {
        child.stdout.on("data", (chunk) => {
          if (this.proc !== child) return;
          this.handleStdoutChunk(chunk);
        });
      }

      if (child.stderr) {
        child.stderr.on("data", () => {
          // Drain stderr so the child never blocks on pipe backpressure
        });
      }

      const initParams = {
        processId: process.pid,
        rootUri: workspaceFolder ? workspaceFolder.uri.toString() : null,
        capabilities: {
          textDocument: {
            synchronization: {
              didSave: true,
            },
            hover: {
              contentFormat: ["markdown", "plaintext"],
            },
            definition: {
              linkSupport: false,
            },
            completion: {
              completionItem: {
                snippetSupport: true,
                documentationFormat: ["markdown", "plaintext"],
              },
            },
            formatting: {},
            publishDiagnostics: {},
          },
        },
      };

      this.sendRequestInternal("initialize", initParams, INIT_TIMEOUT_MS, true)
        .then(() => {
          if (this.disposed || this.proc !== child) {
            cleanupFailedAttempt();
            finish(false);
            return;
          }
          this.ready = true;
          this.sendNotification("initialized", {});
          finish(true);
        })
        .catch(() => {
          cleanupFailedAttempt();
          finish(false);
        });
    });
  }

  handleUnexpectedExit(child) {
    if (this.proc !== child) return;
    const wasReady = this.ready;
    this.proc = null;
    this.ready = false;
    this.readBuffer = Buffer.alloc(0);
    this.rejectAllPending(new Error("LSP server exited unexpectedly"));
    if (wasReady && !this.disposed && typeof this.onFallback === "function") {
      this.onFallback();
    }
  }

  rejectAllPending(err) {
    for (const [, entry] of this.pending.entries()) {
      clearTimeout(entry.timer);
      entry.reject(err);
    }
    this.pending.clear();
  }

  sendRaw(payload) {
    if (!this.proc || !this.proc.stdin || this.proc.stdin.destroyed || !this.proc.stdin.writable) {
      return false;
    }
    const body = Buffer.from(JSON.stringify(payload), "utf8");
    const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, "ascii");
    try {
      this.proc.stdin.write(Buffer.concat([header, body]));
      return true;
    } catch {
      return false;
    }
  }

  sendNotification(method, params) {
    if (!this.proc) return;
    this.sendRaw({
      jsonrpc: "2.0",
      method,
      params,
    });
  }

  sendRequest(method, params, timeoutMs = REQUEST_TIMEOUT_MS) {
    return this.sendRequestInternal(method, params, timeoutMs, false);
  }

  sendRequestInternal(method, params, timeoutMs, allowBeforeReady) {
    if (!allowBeforeReady && !this.isReady()) {
      return Promise.reject(new Error("LSP client not ready"));
    }
    if (!this.proc) {
      return Promise.reject(new Error("LSP process not running"));
    }

    const id = this.nextId++;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        if (this.pending.has(id)) {
          this.pending.delete(id);
          reject(new Error(`LSP request '${method}' timed out`));
        }
      }, timeoutMs);

      this.pending.set(id, { resolve, reject, timer });

      const sent = this.sendRaw({
        jsonrpc: "2.0",
        id,
        method,
        params,
      });

      if (!sent) {
        clearTimeout(timer);
        this.pending.delete(id);
        reject(new Error(`Failed to write LSP request '${method}'`));
      }
    });
  }

  handleStdoutChunk(chunk) {
    const buf = Buffer.isBuffer(chunk) ? chunk : Buffer.from(chunk);
    this.readBuffer = this.readBuffer.length === 0 ? buf : Buffer.concat([this.readBuffer, buf]);

    while (true) {
      const headerEnd = this.readBuffer.indexOf("\r\n\r\n");
      if (headerEnd === -1) {
        return;
      }

      const headerStr = this.readBuffer.subarray(0, headerEnd).toString("ascii");
      const lengthMatch = /^Content-Length:\s*(\d+)/im.exec(headerStr);
      if (!lengthMatch) {
        this.readBuffer = this.readBuffer.subarray(headerEnd + 4);
        continue;
      }

      const contentLength = Number.parseInt(lengthMatch[1], 10);
      const bodyStart = headerEnd + 4;
      if (this.readBuffer.length < bodyStart + contentLength) {
        return;
      }

      const bodyBuf = this.readBuffer.subarray(bodyStart, bodyStart + contentLength);
      this.readBuffer = this.readBuffer.subarray(bodyStart + contentLength);

      let msg;
      try {
        msg = JSON.parse(bodyBuf.toString("utf8"));
      } catch {
        continue;
      }

      this.handleMessage(msg);
    }
  }

  handleMessage(msg) {
    if (!msg || typeof msg !== "object") return;

    if (msg.id !== undefined && (msg.result !== undefined || msg.error !== undefined)) {
      const pending = this.pending.get(msg.id);
      if (pending) {
        this.pending.delete(msg.id);
        clearTimeout(pending.timer);
        if (msg.error) {
          pending.reject(new Error(msg.error.message || "LSP error"));
        } else {
          pending.resolve(msg.result);
        }
      }
      return;
    }

    if (typeof msg.method === "string" && msg.id === undefined) {
      this.handleNotification(msg.method, msg.params);
      return;
    }

    if (typeof msg.method === "string" && msg.id !== undefined) {
      // Server-to-client request: reply null so the server never hangs
      this.sendRaw({ jsonrpc: "2.0", id: msg.id, result: null });
    }
  }

  handleNotification(method, params) {
    if (method === "textDocument/publishDiagnostics" && params && typeof params.uri === "string") {
      let uri;
      try {
        uri = vscode.Uri.parse(params.uri);
      } catch {
        return;
      }

      const rawList = Array.isArray(params.diagnostics) ? params.diagnostics : [];
      if (rawList.length === 0) {
        this.diagnosticCollection.delete(uri);
        return;
      }

      const mapped = rawList.map((d) => {
        const diag = new vscode.Diagnostic(
          toVscodeRange(d.range),
          String(d.message || "Erro de compilação"),
          toVscodeSeverity(d.severity)
        );
        if (typeof d.code === "string" || typeof d.code === "number") {
          diag.code = d.code;
        }
        diag.source = typeof d.source === "string" && d.source.length > 0 ? d.source : "trix-lsp";
        return diag;
      });
      this.diagnosticCollection.set(uri, mapped);
    }
  }

  didOpen(doc) {
    if (!this.isReady()) return;
    this.sendNotification("textDocument/didOpen", {
      textDocument: {
        uri: doc.uri.toString(),
        languageId: doc.languageId,
        version: doc.version,
        text: doc.getText(),
      },
    });
  }

  didChange(doc) {
    if (!this.isReady()) return;
    this.sendNotification("textDocument/didChange", {
      textDocument: {
        uri: doc.uri.toString(),
        version: doc.version,
      },
      contentChanges: [{ text: doc.getText() }],
    });
  }

  didSave(doc) {
    if (!this.isReady()) return;
    this.sendNotification("textDocument/didSave", {
      textDocument: {
        uri: doc.uri.toString(),
      },
      text: doc.getText(),
    });
  }

  didClose(doc) {
    if (!this.isReady()) return;
    this.sendNotification("textDocument/didClose", {
      textDocument: {
        uri: doc.uri.toString(),
      },
    });
  }

  async stop() {
    this.disposed = true;
    const child = this.proc;
    const wasReady = this.ready;
    this.ready = false;

    if (!child) {
      this.rejectAllPending(new Error("LSP client stopped"));
      return;
    }

    if (wasReady) {
      try {
        await this.sendRequestInternal("shutdown", null, SHUTDOWN_TIMEOUT_MS, true);
      } catch {
        // Proceed to exit/kill even if shutdown fails or times out
      }
      try {
        this.sendNotification("exit", null);
      } catch {
        // ignore
      }
    }

    this.proc = null;
    this.readBuffer = Buffer.alloc(0);
    this.rejectAllPending(new Error("LSP client stopped"));

    try {
      if (child.stdin && !child.stdin.destroyed) {
        child.stdin.end();
      }
    } catch {
      // ignore
    }

    await new Promise((resolve) => {
      if (child.exitCode !== null || child.killed) {
        resolve();
        return;
      }
      const killTimer = setTimeout(() => {
        try {
          child.kill();
        } catch {
          // ignore
        }
        resolve();
      }, 400);
      child.once("exit", () => {
        clearTimeout(killTimer);
        resolve();
      });
    });
  }
}

function parseDiagnosticsOutput(output, entryFsPath) {
  const byFile = new Map();
  const entryDir = path.dirname(entryFsPath);
  const lines = output.split(/\r?\n/);

  const locatedRegex = /^(Erro[^\r\n]*?) em (.+):(\d+):(\d+): (.+)$/;
  const markerRegex = /^\s*\|\s*(?:\s*)(\^~*)\s*$/;
  const genericRegex = /^(Erro[^\r\n:]*):\s*(.+)$/;

  const pushDiagnostic = (filePath, diag) => {
    const resolved = path.isAbsolute(filePath)
      ? path.normalize(filePath)
      : path.resolve(entryDir, filePath);
    if (!byFile.has(resolved)) {
      byFile.set(resolved, []);
    }
    byFile.get(resolved).push(diag);
  };

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    const located = locatedRegex.exec(line);
    if (located) {
      const [, kind, filePath, lineStr, colStr, message] = located;
      const lineNum = Math.max(0, Number.parseInt(lineStr, 10) - 1);
      const colNum = Math.max(0, Number.parseInt(colStr, 10) - 1);

      let width = 1;
      if (i + 2 < lines.length) {
        const markerMatch = markerRegex.exec(lines[i + 2]);
        if (markerMatch) {
          width = Math.max(1, markerMatch[1].length);
        }
      }

      const range = new vscode.Range(
        new vscode.Position(lineNum, colNum),
        new vscode.Position(lineNum, colNum + width)
      );
      const diag = new vscode.Diagnostic(
        range,
        `${kind}: ${message}`,
        vscode.DiagnosticSeverity.Error
      );
      diag.source = "trix";
      pushDiagnostic(filePath, diag);
      continue;
    }

    // Fallback para erros sem localização (ex.: arquivo não encontrado)
    if (line.startsWith("Não foi possível localizar") || genericRegex.test(line)) {
      if (!/^\s*\d+\s*\|/.test(line) && !/^\s*\|/.test(line)) {
        const range = new vscode.Range(
          new vscode.Position(0, 0),
          new vscode.Position(0, 1)
        );
        const diag = new vscode.Diagnostic(
          range,
          line,
          vscode.DiagnosticSeverity.Error
        );
        diag.source = "trix";
        pushDiagnostic(entryFsPath, diag);
      }
    }
  }

  return byFile;
}

function formatDocumentFallback(document) {
  const exe = getExecutablePath();
  const originalText = document.getText();

  return new Promise((resolve) => {
    const child = execFile(
      exe,
      ["fmt", "--stdin"],
      {
        cwd: document.uri.scheme === "file" ? path.dirname(document.uri.fsPath) : undefined,
        maxBuffer: MAX_BUFFER,
      },
      (err, stdout) => {
        // CRÍTICO: se falhar (código != 0 ou erro), nunca retornar edição vazia que apague o buffer.
        if (err) {
          resolve([]);
          return;
        }
        if (typeof stdout !== "string" || (stdout.length === 0 && originalText.length > 0)) {
          resolve([]);
          return;
        }
        if (stdout === originalText) {
          resolve([]);
          return;
        }
        const fullRange = new vscode.Range(
          document.positionAt(0),
          document.positionAt(originalText.length)
        );
        resolve([vscode.TextEdit.replace(fullRange, stdout)]);
      }
    );

    if (child.stdin) {
      child.stdin.on("error", () => {
        // Evita erro não tratado (ex.: EPIPE se o compilador encerrar antes de ler stdin).
      });
      child.stdin.end(originalText, "utf8");
    }
  });
}

function provideFallbackCompletions(document, position) {
  const linePrefix = document.lineAt(position).text.slice(0, position.character);
  const colonMatch = /\b([A-Za-z_][A-Za-z0-9_]*):([A-Za-z0-9_]*)$/.exec(linePrefix);
  if (colonMatch) {
    const modName = colonMatch[1];
    const entries = STDLIB_COMPLETIONS[modName];
    if (!entries) {
      return undefined;
    }

    return entries.map((entry) => {
      const itemKind =
        entry.kind === "Keyword"
          ? vscode.CompletionItemKind.Keyword
          : vscode.CompletionItemKind.Method;
      const item = new vscode.CompletionItem(entry.label, itemKind);
      item.detail = `${modName}:${entry.detail}`;
      item.documentation = new vscode.MarkdownString(entry.doc);
      item.insertText = new vscode.SnippetString(entry.insert);
      return item;
    });
  }

  const items = [];
  for (const modName of STDLIB_MODULES) {
    const item = new vscode.CompletionItem(`${modName}:`, vscode.CompletionItemKind.Module);
    item.filterText = modName;
    item.insertText = `${modName}:`;
    item.detail = `Módulo stdlib ${modName}:`;
    item.command = {
      command: "editor.action.triggerSuggest",
      title: "Sugerir ações do módulo",
    };
    items.push(item);
  }

  const structRegex = /^\s*struct\s+([A-Z][A-Za-z0-9_]*)\s*\(/gm;
  const seenStructs = new Set();
  const docText = document.getText();
  let match;
  while ((match = structRegex.exec(docText)) !== null) {
    const name = match[1];
    if (seenStructs.has(name)) continue;
    seenStructs.add(name);
    const item = new vscode.CompletionItem(`${name}: `, vscode.CompletionItemKind.Struct);
    item.filterText = name;
    item.insertText = new vscode.SnippetString(`${name}: $0`);
    item.detail = `struct ${name} (declaração de tipo)`;
    items.push(item);
  }

  return items;
}

function activate(context) {
  const diagnosticCollection = vscode.languages.createDiagnosticCollection("trix");
  // Rastreia quais arquivos receberam diagnósticos ao checar cada arquivo de entrada (modo fallback)
  const trackedByEntry = new Map();

  const clearEntryDiagnostics = (entryFsPath) => {
    const prevFiles = trackedByEntry.get(entryFsPath);
    if (prevFiles) {
      for (const filePath of prevFiles) {
        diagnosticCollection.delete(vscode.Uri.file(filePath));
      }
      trackedByEntry.delete(entryFsPath);
    }
    diagnosticCollection.delete(vscode.Uri.file(entryFsPath));
  };

  const runCheckFallback = (document) => {
    if (!document || document.languageId !== "trix" || document.uri.scheme !== "file") {
      return;
    }

    const exe = getExecutablePath();
    const entryFsPath = path.normalize(document.uri.fsPath);
    const cwd = path.dirname(entryFsPath);

    execFile(exe, ["check", "--json", entryFsPath], { cwd, maxBuffer: MAX_BUFFER }, (err, stdout, stderr) => {
      if (activeLspClient && activeLspClient.isReady()) {
        return;
      }
      if (err && err.code === "ENOENT") {
        clearEntryDiagnostics(entryFsPath);
        return;
      }

      let payload = null;
      if (typeof stdout === "string" && stdout.trim().length > 0) {
        try {
          const candidate = JSON.parse(stdout);
          if (
            candidate &&
            typeof candidate === "object" &&
            typeof candidate.ok === "boolean" &&
            Array.isArray(candidate.diagnostics)
          ) {
            payload = candidate;
          }
        } catch {
          payload = null;
        }
      }

      let parsed;
      if (payload !== null) {
        if (payload.ok === true) {
          clearEntryDiagnostics(entryFsPath);
          return;
        }
        parsed = new Map();
        for (const d of payload.diagnostics) {
          const rawFile = typeof d.file === "string" && d.file.length > 0 ? d.file : entryFsPath;
          const resolved = path.isAbsolute(rawFile)
            ? path.normalize(rawFile)
            : path.resolve(cwd, rawFile);
          const lineNum = Math.max(0, (Number(d.line) || 1) - 1);
          const colNum = Math.max(0, (Number(d.column) || 1) - 1);
          const range = new vscode.Range(
            new vscode.Position(lineNum, colNum),
            new vscode.Position(lineNum, colNum + 1)
          );
          const message =
            typeof d.hint === "string" && d.hint.length > 0
              ? `${d.message}\nhint: ${d.hint}`
              : String(d.message || "Erro de compilação");
          const diag = new vscode.Diagnostic(range, message, vscode.DiagnosticSeverity.Error);
          if (typeof d.code === "string" && d.code.length > 0) {
            diag.code = d.code;
          }
          diag.source = "trix";
          if (!parsed.has(resolved)) {
            parsed.set(resolved, []);
          }
          parsed.get(resolved).push(diag);
        }
      } else {
        if (!err) {
          clearEntryDiagnostics(entryFsPath);
          return;
        }
        const output = [stderr, stdout].filter(Boolean).join("\n").trim();
        parsed = parseDiagnosticsOutput(output, entryFsPath);
      }

      const prevFiles = trackedByEntry.get(entryFsPath) || new Set();
      const nextFiles = new Set();

      for (const [filePath, diags] of parsed.entries()) {
        nextFiles.add(filePath);
        diagnosticCollection.set(vscode.Uri.file(filePath), diags);
      }

      for (const oldFile of prevFiles) {
        if (!nextFiles.has(oldFile)) {
          diagnosticCollection.delete(vscode.Uri.file(oldFile));
        }
      }

      if (!nextFiles.has(entryFsPath)) {
        diagnosticCollection.delete(vscode.Uri.file(entryFsPath));
      }

      trackedByEntry.set(entryFsPath, nextFiles);
    });
  };

  const runFallbackForAllOpenDocs = () => {
    for (const doc of vscode.workspace.textDocuments) {
      if (doc.languageId === "trix" && doc.uri.scheme === "file") {
        runCheckFallback(doc);
      }
    }
  };

  const syncAllOpenDocsToLsp = (client) => {
    for (const doc of vscode.workspace.textDocuments) {
      if (doc.languageId === "trix") {
        client.didOpen(doc);
      }
    }
  };

  let startGeneration = 0;

  const startOrRestartLsp = async () => {
    const gen = ++startGeneration;
    if (activeLspClient) {
      const prev = activeLspClient;
      activeLspClient = null;
      await prev.stop();
    }
    if (gen !== startGeneration) return;

    diagnosticCollection.clear();
    trackedByEntry.clear();

    const client = new TrixLspClient(diagnosticCollection, () => {
      if (activeLspClient === client) {
        activeLspClient = null;
        runFallbackForAllOpenDocs();
      }
    });

    const started = await client.start();
    if (gen !== startGeneration) {
      await client.stop();
      return;
    }

    if (started) {
      activeLspClient = client;
      syncAllOpenDocsToLsp(client);
    } else {
      activeLspClient = null;
      runFallbackForAllOpenDocs();
    }
  };

  const hoverProvider = vscode.languages.registerHoverProvider("trix", {
    async provideHover(document, position) {
      if (!activeLspClient || !activeLspClient.isReady()) {
        return undefined;
      }
      try {
        const res = await activeLspClient.sendRequest("textDocument/hover", {
          textDocument: { uri: document.uri.toString() },
          position: toLspPosition(position),
        });
        return toVscodeHover(res);
      } catch {
        return undefined;
      }
    },
  });

  const definitionProvider = vscode.languages.registerDefinitionProvider("trix", {
    async provideDefinition(document, position) {
      if (!activeLspClient || !activeLspClient.isReady()) {
        return undefined;
      }
      try {
        const res = await activeLspClient.sendRequest("textDocument/definition", {
          textDocument: { uri: document.uri.toString() },
          position: toLspPosition(position),
        });
        return toVscodeLocations(res);
      } catch {
        return undefined;
      }
    },
  });

  const completionProvider = vscode.languages.registerCompletionItemProvider(
    "trix",
    {
      async provideCompletionItems(document, position) {
        if (activeLspClient && activeLspClient.isReady()) {
          try {
            const res = await activeLspClient.sendRequest("textDocument/completion", {
              textDocument: { uri: document.uri.toString() },
              position: toLspPosition(position),
            });
            return toVscodeCompletionItems(res);
          } catch {
            // Fallback seguro se o request LSP falhar
          }
        }
        return provideFallbackCompletions(document, position);
      },
    },
    ":",
    "."
  );

  const formattingProvider = vscode.languages.registerDocumentFormattingEditProvider("trix", {
    async provideDocumentFormattingEdits(document, options) {
      if (activeLspClient && activeLspClient.isReady()) {
        try {
          const res = await activeLspClient.sendRequest("textDocument/formatting", {
            textDocument: { uri: document.uri.toString() },
            options: {
              tabSize: options && typeof options.tabSize === "number" ? options.tabSize : 2,
              insertSpaces: options && typeof options.insertSpaces === "boolean" ? options.insertSpaces : true,
            },
          });
          return toVscodeTextEdits(res);
        } catch {
          return [];
        }
      }
      return formatDocumentFallback(document);
    },
  });

  context.subscriptions.push(
    diagnosticCollection,
    hoverProvider,
    definitionProvider,
    completionProvider,
    formattingProvider,
    vscode.workspace.onDidOpenTextDocument((doc) => {
      if (doc.languageId !== "trix") return;
      if (activeLspClient && activeLspClient.isReady()) {
        activeLspClient.didOpen(doc);
      } else {
        runCheckFallback(doc);
      }
    }),
    vscode.workspace.onDidChangeTextDocument((event) => {
      const doc = event.document;
      if (doc.languageId !== "trix") return;
      if (activeLspClient && activeLspClient.isReady()) {
        activeLspClient.didChange(doc);
      }
    }),
    vscode.workspace.onDidSaveTextDocument((doc) => {
      if (doc.languageId !== "trix") return;
      if (activeLspClient && activeLspClient.isReady()) {
        activeLspClient.didSave(doc);
      } else {
        runCheckFallback(doc);
      }
    }),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId !== "trix") return;
      if (activeLspClient && activeLspClient.isReady()) {
        activeLspClient.didClose(doc);
      } else if (doc.uri.scheme === "file") {
        clearEntryDiagnostics(path.normalize(doc.uri.fsPath));
      }
    }),
    vscode.workspace.onDidChangeConfiguration((event) => {
      if (
        event.affectsConfiguration("trix.lspPath") ||
        event.affectsConfiguration("trix.executablePath")
      ) {
        startOrRestartLsp();
      }
    }),
    {
      dispose: () => {
        if (activeLspClient) {
          const client = activeLspClient;
          activeLspClient = null;
          client.stop();
        }
      },
    }
  );

  startOrRestartLsp();
}

function deactivate() {
  if (activeLspClient) {
    const client = activeLspClient;
    activeLspClient = null;
    return client.stop();
  }
  return undefined;
}

module.exports = {
  activate,
  deactivate,
};
