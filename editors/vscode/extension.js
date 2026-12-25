"use strict";

const vscode = require("vscode");
const { execFile } = require("node:child_process");
const path = require("node:path");

const MAX_BUFFER = 10 * 1024 * 1024;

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

function getExecutablePath() {
  const cfg = vscode.workspace.getConfiguration("trix");
  const value = cfg.get("executablePath");
  return typeof value === "string" && value.trim().length > 0 ? value.trim() : "trix";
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

function formatDocument(document) {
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

function activate(context) {
  const diagnosticCollection = vscode.languages.createDiagnosticCollection("trix");
  // Rastreia quais arquivos receberam diagnósticos ao checar cada arquivo de entrada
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

  const runCheck = (document) => {
    if (!document || document.languageId !== "trix" || document.uri.scheme !== "file") {
      return;
    }

    const exe = getExecutablePath();
    const entryFsPath = path.normalize(document.uri.fsPath);
    const cwd = path.dirname(entryFsPath);

    execFile(exe, ["check", "--json", entryFsPath], { cwd, maxBuffer: MAX_BUFFER }, (err, stdout, stderr) => {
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

  const formattingProvider = vscode.languages.registerDocumentFormattingEditProvider("trix", {
    provideDocumentFormattingEdits(document) {
      return formatDocument(document);
    },
  });

  const completionProvider = vscode.languages.registerCompletionItemProvider(
    "trix",
    {
      provideCompletionItems(document, position) {
        const linePrefix = document.lineAt(position).text.slice(0, position.character);
        const match = /\b([A-Za-z_][A-Za-z0-9_]*):([A-Za-z0-9_]*)$/.exec(linePrefix);
        if (!match) {
          return undefined;
        }

        const modName = match[1];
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
      },
    },
    ":"
  );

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
  ];

  const wordCompletionProvider = vscode.languages.registerCompletionItemProvider("trix", {
    provideCompletionItems(document, position) {
      const linePrefix = document.lineAt(position).text.slice(0, position.character);
      if (/\b[A-Za-z_][A-Za-z0-9_]*:[A-Za-z0-9_]*$/.test(linePrefix)) {
        return undefined;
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
    },
  });

  context.subscriptions.push(
    diagnosticCollection,
    formattingProvider,
    completionProvider,
    wordCompletionProvider,
    vscode.workspace.onDidOpenTextDocument(runCheck),
    vscode.workspace.onDidSaveTextDocument(runCheck),
    vscode.workspace.onDidCloseTextDocument((doc) => {
      if (doc.languageId === "trix" && doc.uri.scheme === "file") {
        clearEntryDiagnostics(path.normalize(doc.uri.fsPath));
      }
    })
  );

  // Checa arquivos .txr já abertos no momento da ativação
  for (const doc of vscode.workspace.textDocuments) {
    if (doc.languageId === "trix" && doc.uri.scheme === "file") {
      runCheck(doc);
    }
  }
}

function deactivate() {}

module.exports = {
  activate,
  deactivate,
};
