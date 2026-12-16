#!/usr/bin/env python3
"""Static Phase-1 CLI reachability over upstream eeschema/ sources.

Seeds (ki2 Phase 1 entrypoints -> upstream routines):
  validate    SCH_IO_KICAD_SEXPR::LoadSchematicFile
  erc         EESCHEMA_JOBS_HANDLER::JobSchErc        (registered job "erc")
  netlist     EESCHEMA_JOBS_HANDLER::JobExportNetlist (non-SPICE formats only)
  bom         EESCHEMA_JOBS_HANDLER::JobExportBom
  python-bom  EESCHEMA_JOBS_HANDLER::JobExportPythonBom

Method: heuristic static analysis (no compile database is available for a
Clang AST pass over this tree). Definitions are extracted from .cpp files
and inline methods from class bodies in headers; class inheritance and
member types are read from headers. Calls are resolved in tiers:
  exact     qualified Class::Method call, or receiver type known and the
            method is defined in that class (walking base classes)
  virtual   receiver type is a base and derived classes define the method
            (all overrides are followed; over-approximation)
  name      receiver type unknown: followed only if <= NAME_FANOUT classes
            define a method with that name
  external  not defined under eeschema/ (common/, wxWidgets, std) - leaf

Known limits: macros, templates/lambdas attributed to the enclosing
definition, function pointers and std::function bindings are not modelled;
virtual fan-out and name fallback are over-approximations; out-of-line
definitions without a "Class::" qualifier at brace depth 0 are missed.
This map is prioritization evidence, not execution truth.
"""

import argparse
import json
import os
import re
import subprocess
import sys
from collections import defaultdict

NAME_FANOUT = 1
KEYWORDS = {
    "if", "for", "while", "switch", "catch", "return", "sizeof", "alignof",
    "static_cast", "dynamic_cast", "reinterpret_cast", "const_cast",
    "new", "delete", "throw", "case", "else", "do", "typedef", "using",
    "template", "class", "struct", "namespace", "enum", "union",
    "wxCHECK", "wxASSERT", "wxFAIL_MSG", "assert",
}
SPICE_CLASSES = {"NETLIST_EXPORTER_SPICE", "NETLIST_EXPORTER_SPICE_MODEL"}
SPICE_PREFIXES = ("SIM_", "SPICE_", "KIBIS", "IBIS")

# Source-verified dispatch restriction: Phase 1 CLI jobs select only KiCad
# schematic/symbol plugins (SCH_IO_KICAD_SEXPR / SCH_IO_KICAD_LEGACY), so
# SCH_IO virtual fan-out is restricted to those two plugins across all SCH_IO
# methods (LoadSchematicFile, LoadSymbol, EnumerateSymbolLib, etc.).
# Third-party importers (Altium/Eagle/gEDA/LTspice/EasyEDA/Cadstar/Pads) are
# out of scope for Phase 1.
VIRTUAL_CLASS_RESTRICT = {
    "SCH_IO": {"SCH_IO_KICAD_SEXPR", "SCH_IO_KICAD_LEGACY"},
}

CLASS_DEF_RE = re.compile(
    r"\b(?:class|struct)\s+"
    r"(?:(?:APIEXPORT|KICAD_API|EDA_API|\[\[[^\]]*\]\]|alignas\s*\([^)]*\))\s+)*"
    r"([A-Za-z_]\w*)(?:\s+final)?\s*(?::\s*([^{;]*?))?\s*\{"
)


def blank_strings_comments(text):
    """Replace string/char literals and comments with spaces (same length)."""
    out = list(text)
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        two = text[i:i + 2]
        if two == "//":
            j = text.find("\n", i)
            j = n if j < 0 else j
            for k in range(i, j):
                out[k] = " "
            i = j
        elif two == "/*":
            j = text.find("*/", i + 2)
            j = n if j < 0 else j + 2
            for k in range(i, j):
                if out[k] != "\n":
                    out[k] = " "
            i = j
        elif c == "R" and i + 1 < n and text[i + 1] == '"' and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            # C++11 raw string literal: R"delim(...)delim"
            paren = text.find("(", i + 2)
            if paren >= 0 and "\n" not in text[i + 2:paren]:
                delim = text[i + 2:paren]
                close_seq = f"){delim}\""
                end_idx = text.find(close_seq, paren + 1)
                j = n if end_idx < 0 else end_idx + len(close_seq)
                for k in range(i, j):
                    if out[k] != "\n":
                        out[k] = " "
                i = j
            else:
                i += 1
        elif c == "'" and i > 0 and text[i - 1].isalnum():
            # C++14 digit separator (e.g. 10'000), not a character literal
            i += 1
        elif c in "\"'":
            quote = c
            j = i + 1
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == quote or text[j] == "\n":
                    break
                j += 1
            j = min(j + 1, n)
            for k in range(i, j):
                if out[k] != "\n":
                    out[k] = " "
            i = j
        else:
            i += 1
    return "".join(out)


def match_brace(text, open_idx):
    depth = 0
    for i in range(open_idx, len(text)):
        if text[i] == "{":
            depth += 1
        elif text[i] == "}":
            depth -= 1
            if depth == 0:
                return i
    return len(text) - 1


def namespace_scope_map(text):
    """Return a list of bools: True where index is at file or namespace scope."""
    in_ns_scope = [False] * (len(text) + 1)
    # Stack entries are True for namespace braces, False for any other brace.
    stack = []
    ns_depth = 0
    ns_re = re.compile(r"\bnamespace(?:\s+[A-Za-z_]\w*(?:::[A-Za-z_]\w*)*)?\s*$")
    for i, ch in enumerate(text):
        in_ns_scope[i] = (len(stack) == ns_depth)
        if ch == "{":
            is_ns = (len(stack) == ns_depth) and bool(ns_re.search(text[max(0, i - 80):i]))
            stack.append(is_ns)
            if is_ns:
                ns_depth += 1
        elif ch == "}":
            if stack:
                was_ns = stack.pop()
                if was_ns:
                    ns_depth -= 1
    in_ns_scope[len(text)] = (len(stack) == ns_depth)
    return in_ns_scope


DEF_RE = re.compile(
    r"(?P<name>(?:[A-Za-z_]\w*::)+[A-Za-z_~]\w*|[A-Za-z_]\w*)\s*"
    r"\((?P<params>(?:[^()]|\([^()]*\))*)\)\s*"
    r"(?:const\s*)?(?:noexcept(?:\([^)]*\))?\s*)?(?:override\s*)?(?:final\s*)?"
    r"(?:->\s*[A-Za-z_][\w:<>,&*\s]*?)?(?:\s*:\s*[^{;]*?)?\{"
)


def is_spice_blocked(class_name, rel_file, blocked):
    if not blocked:
        return False
    if class_name in SPICE_CLASSES or class_name.startswith(SPICE_PREFIXES):
        return True
    return bool(re.match(r"sim/", rel_file))


def _is_spice_class(node):
    cls = node.split("::")[-2] if "::" in node else ""
    return cls in SPICE_CLASSES or cls.startswith(SPICE_PREFIXES)


class Analyzer:
    def __init__(self, root):
        self.root = root
        self.defs = {}            # node -> {"file": rel, "params": str, "body": (s,e), "text": cleaned}
        self.by_class_method = defaultdict(dict)   # class -> method -> node
        self.by_name = defaultdict(set)            # method -> {node}
        self.bases = defaultdict(set)              # class -> {base}
        self.children = defaultdict(set)           # class -> {derived}
        self.member_types = {}                     # (class, member) -> type
        self.virtuals = set()                      # (class, method) declared virtual
        self.class_files = {}                      # class -> rel header
        self.edges_cache = {}

    # ---- indexing -----------------------------------------------------
    def index(self):
        files = []
        for dirpath, _dirs, names in os.walk(self.root):
            for name in names:
                if name.endswith((".cpp", ".cc", ".cxx", ".h", ".hpp", ".hh")):
                    files.append(os.path.join(dirpath, name))
        files.sort()
        for path in files:
            rel = os.path.relpath(path, self.root)
            with open(path, encoding="utf-8", errors="replace") as fh:
                raw = fh.read()
            text = blank_strings_comments(raw)
            self._index_classes(rel, text)
            if path.endswith((".cpp", ".cc", ".cxx")):
                self._index_cpp_defs(rel, text)
            else:
                self._index_inline_defs(rel, text)
        for cls, bs in self.bases.items():
            for b in bs:
                self.children[b].add(cls)

    def _add_def(self, node, cls, method, rel, params, body, text):
        if method in KEYWORDS or method.startswith("operator"):
            return
        entry = self.defs.get(node)
        if entry is None:
            self.defs[node] = {"file": rel, "params": params, "bodies": [(body, text)]}
            self.by_class_method[cls][method] = node
            self.by_name[method].add(node)
        else:
            entry["bodies"].append((body, text))

    def _index_classes(self, rel, text):
        for m in CLASS_DEF_RE.finditer(text):
            cls = m.group(1)
            self.class_files.setdefault(cls, rel)
            if m.group(2):
                for base in re.findall(r"(?:public|protected|private|virtual|\s)+([A-Za-z_]\w*)", m.group(2)):
                    self.bases[cls].add(base)
            body_end = match_brace(text, m.end() - 1)
            body = text[m.end():body_end]
            for vm in re.finditer(r"\bvirtual\b[^;{}]*?\b([A-Za-z_]\w*)\s*\(", body):
                self.virtuals.add((cls, vm.group(1)))
            # member types: Type [*&] m_name ;
            for mm in re.finditer(r"\b(?:std::unique_ptr|std::shared_ptr)<\s*([A-Za-z_]\w*)\s*>[^;{}]*?\b(m_\w+)\s*(?:=|;)", body):
                self.member_types[(cls, mm.group(2))] = mm.group(1)
            for mm in re.finditer(r"\b([A-Za-z_]\w*)\s*(?:\*|&)?\s+(m_\w+)\s*(?:=|;|\[)", body):
                if mm.group(1) not in KEYWORDS:
                    self.member_types.setdefault((cls, mm.group(2)), mm.group(1))

    def _index_cpp_defs(self, rel, text):
        at_scope = namespace_scope_map(text)
        for m in DEF_RE.finditer(text):
            if not at_scope[m.start()]:
                continue
            full = m.group("name")
            if "::" in full:
                parts = full.split("::")
                cls, method = parts[-2], parts[-1]
            else:
                cls, method = "", full
            if method in KEYWORDS:
                continue
            brace = text.find("{", m.end() - 1)
            end = match_brace(text, brace)
            node = f"{cls}::{method}" if cls else method
            self._add_def(node, cls, method, rel, m.group("params"), (brace, end), text)

    def _index_inline_defs(self, rel, text):
        inline_re = re.compile(
            r"(?<![\w:.>~])(?P<method>[A-Za-z_~]\w*)\s*"
            r"\((?P<params>(?:[^()]|\([^()]*\))*)\)\s*"
            r"(?:const\s*)?(?:noexcept(?:\([^)]*\))?\s*)?(?:override\s*)?(?:final\s*)?"
            r"(?:->\s*[A-Za-z_][\w:<>,&*\s]*?)?(?:\s*:\s*[^{;]*?)?\{"
        )
        for m in CLASS_DEF_RE.finditer(text):
            cls = m.group(1)
            body_end = match_brace(text, m.end() - 1)
            body_start = m.end()
            body = text[body_start:body_end]
            for dm in inline_re.finditer(body):
                # skip init-list entries: match immediately follows ") :" of a ctor
                pre = body[:dm.start()].rstrip()
                if pre.endswith(":") and pre[:-1].rstrip().endswith(")"):
                    continue
                method = dm.group("method")
                if method in KEYWORDS or method.startswith("operator"):
                    continue
                brace = body_start + body.find("{", dm.end() - 1)
                end = match_brace(text, brace)
                params = dm.group("params")
                self._add_def(f"{cls}::{method}", cls, method, rel, params, (brace, end), text)

    # ---- resolution ---------------------------------------------------
    def lookup(self, cls, method):
        """Exact-or-base lookup; returns node or None."""
        seen, stack = set(), [cls]
        while stack:
            cur = stack.pop()
            if cur in seen:
                continue
            seen.add(cur)
            node = self.by_class_method.get(cur, {}).get(method)
            if node:
                return node
            stack.extend(self.bases.get(cur, ()))
        return None

    def lookup2(self, cls, method):
        seen, stack = set(), [cls]
        while stack:
            cur = stack.pop()
            if cur in seen:
                continue
            seen.add(cur)
            node = self.by_class_method.get(cur, {}).get(method)
            if node:
                return node, cur
            stack.extend(self.bases.get(cur, ()))
        return None, None

    def derived_overrides(self, cls, method):
        restrict = VIRTUAL_CLASS_RESTRICT.get(cls)
        out = set()
        stack = list(self.children.get(cls, ()))
        seen = set()
        while stack:
            cur = stack.pop()
            if cur in seen:
                continue
            seen.add(cur)
            node = self.by_class_method.get(cur, {}).get(method)
            if node and (restrict is None or cur in restrict):
                out.add(node)
            stack.extend(self.children.get(cur, ()))
        return out

    def var_types(self, node, text, span, params):
        types = {}
        # parameters: last identifier of each comma-separated chunk
        for chunk in params.split(","):
            ids = re.findall(r"(?:^|[\s*&<>])([A-Za-z_]\w*)\s*$", chunk.strip())
            t = re.search(r"\b([A-Za-z_]\w*)\s*(?:\*|&)?\s*$", chunk.strip())
            if t and len(chunk.strip().split()) >= 2:
                types[t.group(1)] = self._chunk_type(chunk)
        body = text[span[0]:span[1]]
        for scope in (body,):
            for mm in re.finditer(r"\bstd::(?:unique_ptr|shared_ptr)\s*<\s*([A-Za-z_]\w*)[^>]*>\s*[*&]?\s*([A-Za-z_]\w*)", scope):
                types[mm.group(2)] = mm.group(1)
            for mm in re.finditer(r"\b([A-Za-z_]\w*)\s*<\s*([A-Za-z_]\w*)[^>]*>\s*[*&]?\s+([A-Za-z_]\w*)\s*(?=[=(;])", scope):
                if mm.group(1) not in ("vector", "map", "set", "unordered_map", "unordered_set", "list", "array", "optional", "pair"):
                    types[mm.group(3)] = mm.group(2)
            for mm in re.finditer(r"(?:^|[;{}(\n])\s*(?:const\s+)?([A-Za-z_]\w*(?:::\w+)?)\s*[*&]{0,2}\s+([A-Za-z_]\w*)\s*(?=[=;(\[])", scope):
                if mm.group(1).split("::")[-1] not in KEYWORDS:
                    types[mm.group(2)] = mm.group(1).split("::")[-1]
            for mm in re.finditer(r"\b([A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s*\([^;{}]*\)\s*;", scope):
                types[mm.group(2)] = mm.group(1)
        return types

    @staticmethod
    def _chunk_type(chunk):
        m = re.search(r"\b([A-Za-z_]\w*)\s*(?:<[^>]*>)?\s*[*&]?\s*[A-Za-z_]\w*\s*(?:=|$)", chunk)
        return m.group(1) if m else ""

    def edges(self, node):
        if node in self.edges_cache:
            return self.edges_cache[node]
        entry = self.defs[node]
        cls = node.split("::")[-2] if "::" in node else ""
        out = {}   # callee node or "ext:..." -> tier
        for (bs, be), text in entry["bodies"]:
            body = text[bs:be]
            vtypes = self.var_types(node, text, (bs, be), entry["params"])
            rel = entry["file"]

            def record(callee, tier):
                if callee == node:
                    return
                prev = out.get(callee)
                rank = {"exact": 0, "virtual": 1, "name": 2, "external": 3}
                if prev is None or rank[tier] < rank[prev]:
                    out[callee] = tier

            def resolve_method(rtype, method, force_name=False):
                if rtype:
                    found, fcls = self.lookup2(rtype, method)
                    if found:
                        record(found, "exact")
                        if (fcls, method) in self.virtuals:
                            for n in self.derived_overrides(fcls, method):
                                if n != found:
                                    record(n, "virtual")
                        return True
                    ov = self.derived_overrides(rtype, method)
                    if ov:
                        for n in ov:
                            record(n, "virtual")
                        return True
                    record(f"ext:{rtype}::{method}", "external")
                    return True
                cands = {n for n in self.by_name.get(method, set())
                         if not _is_spice_class(n)}
                if not force_name and cls:
                    found = self.lookup(cls, method)
                    if found:
                        record(found, "exact")
                        return True
                if 0 < len(cands) <= NAME_FANOUT:
                    for n in cands:
                        record(n, "name")
                    return True
                record(f"ext::{method}", "external")
                return True

            # qualified calls Class::Method(
            for mm in re.finditer(r"\b([A-Za-z_]\w*)::([A-Za-z_~]\w*)\s*\(", body):
                c, meth = mm.group(1), mm.group(2)
                if meth in KEYWORDS:
                    continue
                if c in ("std", "wx", "boost"):
                    continue
                if meth == c:  # constructor-ish qualified
                    continue
                resolve_method(c, meth)
            # member calls recv->Method( / recv.Method(
            for mm in re.finditer(r"(?<![\w:.])(\w+)\s*(?:->|\.)\s*([A-Za-z_]\w*)\s*\(", body):
                recv, meth = mm.group(1), mm.group(2)
                if meth in KEYWORDS:
                    continue
                if recv == "this":
                    resolve_method(cls or None, meth)
                elif recv.startswith("m_"):
                    resolve_method(self.member_types.get((cls, recv)), meth, force_name=True)
                else:
                    resolve_method(vtypes.get(recv), meth, force_name=True)
            # constructions: new X(, make_unique<X>(, make_shared<X>(
            for mm in re.finditer(r"\bnew\s+([A-Za-z_]\w*)\s*(?:<[^>]*>)?\s*\(", body):
                resolve_method(mm.group(1), mm.group(1))
            for mm in re.finditer(r"\bmake_(?:unique|shared)\s*<\s*([A-Za-z_]\w*)", body):
                resolve_method(mm.group(1), mm.group(1))
            # bare calls
            for mm in re.finditer(r"(?<![\w.:>~\"])(\w+)\s*\(", body):
                name = mm.group(1)
                if name in KEYWORDS:
                    continue
                if cls and name in self.by_class_method.get(cls, {}):
                    record(self.by_class_method[cls][name], "exact")
                    continue
                if cls:
                    found = self.lookup(cls, name)
                    if found:
                        record(found, "exact")
                        continue
                if name in self.by_name and self.by_name[name]:
                    cands = self.by_name[name]
                    # free function (no class) wins
                    frees = [n for n in cands if "::" not in n]
                    if frees:
                        for n in frees:
                            record(n, "exact")
                        continue
                    cands = {n for n in cands if not _is_spice_class(n)}
                    if 0 < len(cands) <= NAME_FANOUT:
                        for n in cands:
                            record(n, "name")
                        continue
                if name[0].isupper() and name in self.class_files:
                    resolve_method(name, name)
        self.edges_cache[node] = out
        return out

    # ---- traversal ----------------------------------------------------
    def traverse(self, seeds, blocked=False):
        seen = {}
        for s in seeds:
            if s in self.defs:
                seen[s] = None
        frontier = list(seeds)
        while frontier:
            nxt = []
            for node in frontier:
                if node not in self.defs:
                    continue
                for callee, tier in sorted(self.edges(node).items()):
                    if callee.startswith("ext:"):
                        continue
                    ccls = callee.split("::")[-2] if "::" in callee else ""
                    cfile = self.defs[callee]["file"]
                    if blocked and is_spice_blocked(ccls, cfile, True):
                        continue
                    if callee not in seen:
                        seen[callee] = node
                        nxt.append(callee)
            frontier = nxt
        return seen


ROOTS = [
    ("validate", "ki2 validate (load-only validation path)",
     ["SCH_IO_KICAD_SEXPR::LoadSchematicFile"], True,
     "Seeded at the exact plugin routine named by the user. The jobs below "
     "also reach it through EESCHEMA_JOBS_HANDLER::getSchematic -> "
     "EESCHEMA_HELPERS::LoadSchematic -> SCH_IO_MGR::FindPlugin (virtual). "
     "SPICE/IBIS subtrees pruned per Phase 1 scope."),
    ("erc", "ki2 erc (EESCHEMA_JOBS_HANDLER job \"erc\")",
     ["EESCHEMA_JOBS_HANDLER::JobSchErc"], True,
     "Upstream registers this job as JobSchErc (not JobErc); verified in "
     "eeschema_jobs_handler.cpp Register(\"erc\", ...). SPICE/IBIS subtrees "
     "pruned per Phase 1 scope."),
    ("netlist", "ki2 netlist (non-SPICE formats only)",
     ["EESCHEMA_JOBS_HANDLER::JobExportNetlist"], True,
     "SPICE/SPICEMODEL branches pruned: NETLIST_EXPORTER_SPICE{,_MODEL} and "
     "eeschema/sim/ subtree are not traversed from this root."),
    ("bom", "ki2 bom (EESCHEMA_JOBS_HANDLER job \"bom\")",
     ["EESCHEMA_JOBS_HANDLER::JobExportBom"], True,
     "SPICE/IBIS subtrees pruned per Phase 1 scope."),
    ("python-bom", "ki2 python-bom (EESCHEMA_JOBS_HANDLER job \"pythonbom\")",
     ["EESCHEMA_JOBS_HANDLER::JobExportPythonBom"], True,
     "SPICE/IBIS subtrees pruned per Phase 1 scope."),
]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--kicad", default="/Users/Daniel/Desktop/kicad")
    ap.add_argument("--out-md", default="PHASE1_REACHABILITY.md")
    ap.add_argument("--out-tree", default="PHASE1_REACHABILITY_TREE.txt")
    ap.add_argument("--out-json", default="")
    args = ap.parse_args()

    src = os.path.join(args.kicad, "eeschema")
    an = Analyzer(src)
    an.index()

    rev = "unknown"
    try:
        rev = subprocess.run(["git", "-C", args.kicad, "rev-parse", "--short", "HEAD"],
                             capture_output=True, text=True, timeout=20).stdout.strip() or rev
    except Exception:
        pass

    sys.setrecursionlimit(100000)
    per_root = {}
    for key, _label, seeds, blocked, _note in ROOTS:
        seen = an.traverse(seeds, blocked=blocked)
        per_root[key] = seen

    # union / intersection (internal nodes only)
    sets = {k: set(v) for k, v in per_root.items()}
    union = set().union(*sets.values()) if sets else set()
    shared = set.intersection(*sets.values()) if sets else set()
    all_nodes = set(an.defs)
    unreachable = all_nodes - union

    def classes_of(nodes):
        c = defaultdict(int)
        for nd in nodes:
            cls = nd.split("::")[-2] if "::" in nd else "(free)"
            c[cls] += 1
        return c

    # ---- tree text ----------------------------------------------------
    lines = []
    lines.append(f"# Phase 1 reachability tree (eeschema/ @ {rev})")
    lines.append("# Generated by tools/phase1_reachability.py - do not hand-edit.")
    lines.append("# Indent = call depth; '…' = expanded earlier in this root;")
    lines.append("# tag: [exact] [virtual] [name] resolution tier. ext: = leaf not defined in eeschema/.")
    for key, label, seeds, blocked, note in ROOTS:
        lines.append("")
        lines.append(f"## {key}: {label}")
        if note:
            lines.append(f"# {note}")
        expanded = set()

        def emit(node, depth, tier):
            cls = node.split("::")[-2] if "::" in node else ""
            f = an.defs.get(node, {}).get("file", "?")
            tag = f" [{tier}]" if tier else ""
            if node in expanded:
                lines.append("  " * depth + f"{node}{tag} …")
                return
            expanded.add(node)
            lines.append("  " * depth + f"{node}{tag}  ({f})")
            for callee, ctier in sorted(an.edges(node).items()):
                if callee.startswith("ext:"):
                    lines.append("  " * (depth + 1) + f"{callee} [{ctier}]")
                    continue
                ccls = callee.split("::")[-2] if "::" in callee else ""
                if blocked and is_spice_blocked(ccls, an.defs[callee]["file"], True):
                    lines.append("  " * (depth + 1) + f"{callee} [pruned: non-SPICE netlist root]")
                    continue
                emit(callee, depth + 1, ctier)

        for seed in seeds:
            if seed in an.defs:
                emit(seed, 0, None)
            else:
                lines.append(f"{seed}  (SEED NOT FOUND)")
    tree_text = "\n".join(lines) + "\n"

    # ---- summary markdown --------------------------------------------
    md = []
    md.append("# Phase 1 CLI Reachability (upstream `eeschema/`)")
    md.append("")
    md.append(f"Generated by `tools/phase1_reachability.py` against KiCad `eeschema/` "
              f"@ `{rev}`. Regenerate:")
    md.append("")
    md.append("```sh")
    md.append("python3 tools/phase1_reachability.py --kicad <path-to-kicad>")
    md.append("```")
    md.append("")
    md.append("Full expanded tree: `PHASE1_REACHABILITY_TREE.txt` (same directory). "
              "This map is the Phase 1 scope evidence for `PARITY_BACKLOG.md` "
              "prioritization: only classes/methods reachable from these roots are "
              "in scope for `validate` / `erc` / non-SPICE `netlist` / `bom` / "
              "`python-bom` parity work (AGENTS.md Phase 1 Scope Gate).")
    md.append("")
    md.append("## Entrypoints")
    md.append("")
    md.append("| ki2 command | Upstream entrypoint | Internal methods | Classes |")
    md.append("|---|---|---:|---:|")
    for key, label, seeds, blocked, note in ROOTS:
        nodes = sets[key]
        md.append(f"| {key} | `{seeds[0]}` | {len(nodes)} | {len(classes_of(nodes))} |")
    md.append(f"| **union (Phase 1)** | — | **{len(union)}** | **{len(classes_of(union))}** |")
    md.append(f"| shared by all 5 roots | — | {len(shared)} | {len(classes_of(shared))} |")
    md.append(f"| defined in eeschema/ but not Phase-1 reachable | — | {len(unreachable)} | {len(classes_of(unreachable))} |")
    md.append("")
    for key, label, seeds, blocked, note in ROOTS:
        if note:
            md.append(f"- **{key}**: {note}")
    md.append("- **validate** seed note: every job also loads through this routine "
              "(`getSchematic -> EESCHEMA_HELPERS::LoadSchematic -> SCH_IO_MGR::FindPlugin`). "
              "The `SCH_IO::LoadSchematicFile` virtual fan-out is restricted to the two "
              "plugins that dispatch can select (`SCH_IO_KICAD_SEXPR` for `.kicad_sch`, "
              "`SCH_IO_KICAD_LEGACY` for `.sch`); other importer plugins are GUI-path only.")
    sim_reach = {nd for nd in union if _is_spice_class(nd)}
    if sim_reach:
        sim_roots = sorted(k for k in sets if any(_is_spice_class(nd) for nd in sets[k]))
        md.append(f"- **Reachable but gated out**: {len(sim_reach)} sim/IBIS methods are "
                  f"statically reachable from {', '.join(sim_roots)} (load-time text-var "
                  "resolution `SCH_SYMBOL::ResolveTextVar -> SIM_LIB_MGR::CreateModel`, "
                  "and ERC's `TestSimModelIssues`); pruned from the non-SPICE netlist root. "
                  "Per the AGENTS.md Phase 1 Scope Gate these are out of scope unless "
                  "explicitly requested.")
    md.append("")
    md.append("## Per-entrypoint top classes (reachable method count)")
    md.append("")
    for key, label, seeds, blocked, note in ROOTS:
        top = sorted(classes_of(sets[key]).items(), key=lambda kv: -kv[1])[:15]
        md.append(f"### {key} — {label}")
        md.append("")
        md.append(", ".join(f"`{c}`×{n}" for c, n in top))
        md.append("")
    md.append("## Shared core (reachable from every root)")
    md.append("")
    top = sorted(classes_of(shared).items(), key=lambda kv: -kv[1])
    md.append(", ".join(f"`{c}`×{n}" for c, n in top[:40]) if top else "(none)")
    md.append("")
    md.append("## Defined in eeschema/ but NOT Phase-1 reachable (out of scope by default)")
    md.append("")
    bydir = defaultdict(int)
    for nd in unreachable:
        f = an.defs[nd]["file"]
        d = f.split("/")[0] if "/" in f else "(eeschema/ top-level files)"
        bydir[d] += 1
    md.append(", ".join(f"`{d}/`×{n}" for d, n in sorted(bydir.items(), key=lambda kv: -kv[1])))
    md.append("")
    top = sorted(classes_of(unreachable).items(), key=lambda kv: -kv[1])[:25]
    md.append("Largest unreachable classes: " + ", ".join(f"`{c}`×{n}" for c, n in top))
    md.append("")
    md.append("## Methodology and limits")
    md.append("")
    md.append("- Heuristic static analysis over `eeschema/**/*.{cpp,h}` only (no compile "
              "database exists for a Clang AST pass without a full wxWidgets build): "
              "definition extraction by brace-depth-0 `Class::Method(` patterns in `.cpp` "
              "and inline methods inside header class bodies, inheritance and member "
              "types from headers.")
    md.append("- Call resolution tiers: `exact` (qualified call or known receiver type, "
              "walking base classes), `virtual` (receiver is a base; all derived overrides "
              "followed — over-approximation, e.g. every "
              "`NETLIST_EXPORTER_BASE` format), `name` (receiver type unknown; followed "
              "only when exactly one class defines the name and it is not a sim/SPICE class), `ext:` (leaf not defined under "
              "`eeschema/` — `common/`, wxWidgets, std; not traversed).")
    md.append("- Not modelled: macros that expand to calls, templates (attributed to the "
              "enclosing definition), lambdas/`std::function` (attributed to the enclosing "
              "definition), function pointers, and methods defined only in headers of "
              "classes declared elsewhere. `validate`'s seed is the named plugin routine "
              "itself, not the `SCH_IO_MGR::FindPlugin` dispatch that selects it.")
    md.append("- Treat this as prioritization evidence (which owning routines Phase 1 may "
              "touch), not as proof a given method executes on every input. Porting still "
              "starts from the owning upstream routine and its branches (AGENTS.md).")
    md.append("")

    with open(args.out_md, "w") as fh:
        fh.write("\n".join(md))
    with open(args.out_tree, "w") as fh:
        fh.write(tree_text)
    if args.out_json:
        payload = {
            "kicad_rev": rev,
            "roots": {k: sorted(v) for k, v in per_root.items()},
            "union": sorted(union),
            "shared": sorted(shared),
            "unreachable": sorted(unreachable),
        }
        with open(args.out_json, "w") as fh:
            json.dump(payload, fh, indent=1, sort_keys=True)
    print(f"defs={len(all_nodes)} union={len(union)} shared={len(shared)} unreachable={len(unreachable)}")
    for key in per_root:
        print(f"  {key}: {len(per_root[key])}")
    print(f"wrote {args.out_md}, {args.out_tree}" + (f", {args.out_json}" if args.out_json else ""))


if __name__ == "__main__":
    main()
