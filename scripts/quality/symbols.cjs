const ts = require("../../web/node_modules/typescript");
const fs = require("node:fs");

function inspect(path, source) {
  const file = ts.createSourceFile(path, source, ts.ScriptTarget.Latest, true);
  if (file.parseDiagnostics.length) throw new Error(path + ": " + file.parseDiagnostics[0].messageText);
  const symbols = new Set();
  const comments = new Map();

  function ranges(items) {
    for (const {pos, end} of items || []) {
      comments.set(pos, [Buffer.byteLength(source.slice(0, pos)), Buffer.byteLength(source.slice(0, end))]);
    }
  }

  function visit(node, prefix = "") {
    if (!ts.isJsxText(node)) {
      ranges(ts.getLeadingCommentRanges(source, node.pos));
      ranges(ts.getTrailingCommentRanges(source, node.end));
    }
    if (node.name && (
      ts.isFunctionDeclaration(node) || ts.isClassDeclaration(node) ||
      ts.isInterfaceDeclaration(node) || ts.isEnumDeclaration(node) ||
      ts.isTypeAliasDeclaration(node) || ts.isMethodDeclaration(node) ||
      ts.isMethodSignature(node) || ts.isGetAccessor(node) || ts.isSetAccessor(node) ||
      (ts.isVariableDeclaration(node) && ts.isIdentifier(node.name) &&
        (ts.isSourceFile(node.parent.parent.parent) || (node.initializer &&
          (ts.isArrowFunction(node.initializer) || ts.isFunctionExpression(node.initializer)))))
    )) {
      const name = prefix + node.name.getText(file);
      symbols.add(name);
      prefix = name + ".";
    }
    for (const child of node.getChildren(file)) visit(child, prefix);
  }
  visit(file);
  return {symbols: [...symbols], comments: [...comments.values()]};
}

const result = {};
for (const path of JSON.parse(fs.readFileSync(0, "utf8"))) {
  const source = fs.readFileSync(path, "utf8");
  if (path.endsWith(".astro")) {
    const front = /^---\r?\n([\s\S]*?)^---$/m.exec(source);
    const blocks = [...source.matchAll(/<script\b[^>]*>([\s\S]*?)<\/script>/gi)];
    if (front) blocks.unshift(front);
    result[path] = {symbols: [], comments: []};
    for (const block of blocks) {
      const offset = Buffer.byteLength(source.slice(0, block.index + block[0].indexOf(block[1])));
      const part = inspect(path + ".ts", block[1]);
      result[path].symbols.push(...part.symbols);
      result[path].comments.push(...part.comments.map(pair => pair.map(n => n + offset)));
    }
  } else result[path] = inspect(path, source);
}
process.stdout.write(JSON.stringify(result));
