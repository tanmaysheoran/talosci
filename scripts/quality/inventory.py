"""Extract qualified symbol names, foreign interfaces and comment byte ranges."""

import ast
import importlib
import io
import json
import subprocess
import tokenize
from functools import cache
from pathlib import Path

from tree_sitter import Language, Parser

JS = {".js", ".ts", ".tsx", ".mjs", ".cjs", ".astro"}
LANGS = {
    ".rs": "rust",
    ".cu": "cuda",
    ".sh": "bash",
    ".css": "css",
    ".html": "html",
    ".astro": "html",
}
GENERATED = {
    "site/index.html",
    "site/research/measurements.js",
    "site/vendor/three.min.js",
}


def sources():
    names = subprocess.check_output(["git", "ls-files", "-co", "--exclude-standard", "-z"])
    return sorted(
        p
        for p in names.decode().split("\0")
        if p not in GENERATED
        and Path(p).suffix in JS.union(LANGS, {".py", ".sql"})
        and Path(p).is_file()
    )


def python_info(raw, info):
    source = raw.decode()
    starts = [0]
    for line in raw.splitlines(True):
        starts.append(starts[-1] + len(line))
    for tok in tokenize.generate_tokens(io.StringIO(source).readline):
        if tok.type == tokenize.COMMENT:
            start = starts[tok.start[0] - 1] + len(tok.line[: tok.start[1]].encode())
            info["comments"].append((start, start + len(tok.string.encode())))

    module = ast.parse(source)
    prefixes = {}
    for assignment in module.body:
        if (
            isinstance(assignment, ast.Assign)
            and isinstance(assignment.value, ast.Call)
            and ast.unparse(assignment.value.func) == "APIRouter"
        ):
            for keyword in assignment.value.keywords:
                if keyword.arg == "prefix" and isinstance(keyword.value, ast.Constant):
                    prefixes[ast.unparse(assignment.targets[0])] = keyword.value.value

    def visit(node, prefix=""):
        if isinstance(node, (ast.FunctionDef, ast.AsyncFunctionDef, ast.ClassDef)):
            name = prefix + node.name
            info["symbols"].append(name)
            for dec in node.decorator_list:
                if (
                    isinstance(dec, ast.Call)
                    and isinstance(dec.func, ast.Attribute)
                    and dec.func.attr
                    in {"get", "put", "post", "delete", "patch", "websocket", "api_route"}
                    and dec.args
                    and isinstance(dec.args[0], ast.Constant)
                ):
                    url = prefixes.get(ast.unparse(dec.func.value), "") + dec.args[0].value
                    methods = [dec.func.attr.upper()]
                    for keyword in dec.keywords:
                        if keyword.arg == "methods":
                            methods = ast.literal_eval(keyword.value)
                    for method in methods:
                        info.setdefault("routes", []).append(f"{method} {url} → {name}")
            if (
                node.name.startswith("_")
                and not node.name.endswith("__")
                and not node.decorator_list
                and len(node.body) > 1
                and ast.get_docstring(node)
            ):
                doc = node.body[0]
                info["comments"].append(
                    (
                        starts[doc.lineno - 1] + doc.col_offset,
                        starts[doc.end_lineno - 1] + doc.end_col_offset,
                    )
                )
            prefix = name + "."
        for child in ast.iter_child_nodes(node):
            visit(child, prefix)

    visit(module)


@cache
def parser(name):
    grammar = importlib.import_module("tree_sitter_" + name)
    return Parser(Language(grammar.language()))


def native_info(path, raw, info):
    suffix = Path(path).suffix
    tree = parser(LANGS[suffix]).parse(raw)
    if suffix == ".rs" and tree.root_node.has_error:
        raise ValueError(f"Cannot parse Rust in {path}")

    def visit(node, prefix=""):
        kind = node.type
        if kind == "style_element":
            for child in node.named_children:
                if child.type == "raw_text":
                    visit_css(parser("css").parse(child.text).root_node, child.start_byte)
        if kind in {"comment", "line_comment", "block_comment"}:
            info["comments"].append((node.start_byte, node.end_byte))
            return
        name = node.child_by_field_name("name")
        if kind == "impl_item":
            prefix = node.child_by_field_name("type").text.decode() + "::"
        elif name and kind in {
            "trait_item",
            "struct_item",
            "enum_item",
            "union_item",
            "type_item",
            "function_item",
            "function_signature_item",
            "function_definition",
            "mod_item",
            "macro_definition",
        }:
            symbol = prefix + name.text.decode()
            info["symbols"].append(symbol)
            prefix = symbol + "::"
        elif kind == "function_definition" and suffix == ".cu":
            decl = node.child_by_field_name("declarator")
            while decl and decl.child_by_field_name("declarator"):
                decl = decl.child_by_field_name("declarator")
            if decl:
                info["symbols"].append(decl.text.decode())
        if suffix == ".rs" and (
            kind in {"unsafe_block", "foreign_mod_item"}
            or kind in {"impl_item", "function_item", "trait_item"}
            and node.text.startswith(b"unsafe ")
            or kind == "function_type"
            and b"extern " in node.text
        ):
            site = prefix.removesuffix("::")
            if kind == "impl_item":
                site += " as " + node.child_by_field_name("trait").text.decode()
            info.setdefault("boundaries", []).append(site)
        for child in node.named_children:
            visit(child, prefix)

    def visit_css(node, offset):
        if node.type == "comment":
            info["comments"].append((node.start_byte + offset, node.end_byte + offset))
        for child in node.named_children:
            visit_css(child, offset)

    visit(tree.root_node)


def inventory():
    paths = sources()
    js = json.loads(
        subprocess.check_output(
            ["node", "scripts/quality/symbols.cjs"],
            input=json.dumps([p for p in paths if Path(p).suffix in JS]).encode(),
        )
    )
    for path in paths:
        raw = Path(path).read_bytes()
        info = js.get(path, {"symbols": [], "comments": []})
        suffix = Path(path).suffix
        if suffix == ".py":
            python_info(raw, info)
        if suffix in LANGS:
            native_info(path, raw, info)
        comments = []
        for start, end in sorted(info.pop("comments")):
            text = raw[start:end].decode().rstrip()
            if suffix in JS and text == "/* @vite-ignore */":
                continue
            if text.startswith(
                (
                    "#!",
                    "///",
                    "//!",
                    "/**",
                    "/*!",
                    "# noqa",
                    "# type:",
                    "# ruff:",
                    "# shellcheck",
                    "// eslint",
                    "// @ts-",
                    "/* eslint",
                    "/* @__PURE__",
                    "/*#__PURE__",
                    "# fmt:",
                    "# pragma:",
                    "# pyright:",
                )
            ):
                continue
            if any(key in text.lower() for key in ["copyright", "spdx-", "licensed under"]):
                continue
            if suffix in {".cu", ".sh"} and all(
                not line.strip() or line.startswith((b"//", b"# ", b"#!")) or line == b"#"
                for line in raw[:start].splitlines()
            ):
                continue
            if path.startswith("site-src/"):
                continue
            comments.append((start, start + len(text.encode())))
        info["symbols"] = sorted(set(info["symbols"]))
        yield path, info, comments
