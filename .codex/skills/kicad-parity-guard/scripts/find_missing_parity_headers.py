#!/usr/bin/env python3
"""List owning/transitional Rust functions that likely lack a parity header.

Scope follows the tightened AGENTS.md "Touched Function Rule": a
function is in scope only when at least one of these holds:

  * it is `pub` or `pub(crate)` (an owning upstream routine), or
  * it lives in src/connectivity/reduced.rs (transitional carrier), or
  * its nearby comment block marks it `local-only-transitional`.

Excluded: functions inside #[cfg(test)] / `mod tests` spans, functions
carrying a #[test] attribute, files under a tests/ directory (or named
tests.rs), and small private helpers everywhere else.

A function counts as documented when the contiguous comment block
above it (attribute lines may intervene) contains a legacy
"Upstream parity:" note, or both an "upstream:" line and a
"parity_status:" line. Heuristic only: verify against real ownership
and upstream code before editing comments.
"""

from __future__ import annotations

import bisect
import re
import sys
from pathlib import Path

FN_RE = re.compile(
    r"^\s*(pub(?:\s*\((?:crate|super|self)\))?\s+)?"
    r"((?:async|const|unsafe|extern(?:\s+\"[^\"]*\")?)\s+)*"
    r"fn\s+([A-Za-z_][A-Za-z0-9_]*)\s*(?:<[^>()]*>)?\s*\("
)
UPSTREAM_RE = re.compile(r"//\s*upstream\s*:")
PARITY_STATUS_RE = re.compile(r"parity_status\s*:")
TEST_MOD_RE = re.compile(
    r"#\[\s*cfg\s*\(\s*test\s*\)\s*\]\s*"
    r"(?:pub(?:\s*\([^)]*\))?\s+)?mod\s+[A-Za-z_][A-Za-z0-9_]*\s*\{"
    r"|\bmod\s+tests\s*\{"
)
TEST_ATTR_RE = re.compile(r"#\[\s*(?:tokio::)?test\b|#\[\s*cfg\s*\(\s*test\s*\)\s*\]")


def blank_strings_comments(text: str) -> str:
    """Blank string/char literals and comments, preserving offsets/newlines."""
    out = list(text)
    i, n = 0, len(text)
    while i < n:
        c = text[i]
        two = text[i : i + 2]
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
        elif c in "\"'":
            j = i + 1
            while j < n:
                if text[j] == "\\":
                    j += 2
                    continue
                if text[j] == c or text[j] == "\n":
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


def match_brace(text: str, open_idx: int) -> int:
    depth = 0
    for i in range(open_idx, len(text)):
        if text[i] == "{":
            depth += 1
        elif text[i] == "}":
            depth -= 1
            if depth == 0:
                return i
    return len(text) - 1


def test_module_spans(cleaned: str) -> list[tuple[int, int]]:
    """Byte spans of #[cfg(test)] / `mod tests` bodies."""
    spans = []
    for m in TEST_MOD_RE.finditer(cleaned):
        brace = cleaned.find("{", m.start())
        if brace >= 0:
            spans.append((brace, match_brace(cleaned, brace)))
    return spans


def header_block(lines: list[str], index: int) -> str:
    """Contiguous comment block above lines[index] (attrs/blanks skipped)."""
    block: list[str] = []
    i = index - 1
    while i >= 0 and len(block) < 40:
        text = lines[i].strip()
        if text.startswith("#[") or not text:
            i -= 1
            continue
        if text.startswith("//"):
            block.append(lines[i])
            i -= 1
            continue
        break
    return "\n".join(reversed(block))


def has_test_attribute(lines: list[str], index: int) -> bool:
    i = index - 1
    while i >= 0:
        text = lines[i].strip()
        if text.startswith("#["):
            if TEST_ATTR_RE.search(text):
                return True
            i -= 1
            continue
        break
    return False


def is_test_path(path: Path) -> bool:
    parts = path.parts
    return "tests" in parts or path.stem == "tests"


def is_reduced_rs(path: Path) -> bool:
    parts = path.parts
    return len(parts) >= 3 and parts[-3:] == ("src", "connectivity", "reduced.rs")


def scan_file(path: Path) -> list[tuple[int, str, str]]:
    if is_test_path(path):
        return []
    text = path.read_text()
    lines = text.splitlines()
    cleaned = blank_strings_comments(text)
    spans = test_module_spans(cleaned)
    line_starts = [0]
    for m in re.finditer("\n", text):
        line_starts.append(m.end())
    reduced = is_reduced_rs(path)

    missing: list[tuple[int, str, str]] = []
    for index, line in enumerate(lines):
        match = FN_RE.match(line)
        if not match:
            continue
        name = match.group(3)
        offset = line_starts[index]
        if any(start <= offset <= end for start, end in spans):
            continue
        if has_test_attribute(lines, index):
            continue

        visibility = (match.group(1) or "").replace(" ", "").replace("\t", "")
        is_pub_owning = visibility in ("pub", "pub(crate)")
        block = header_block(lines, index)
        transitional = "local-only-transitional" in block

        if transitional:
            reason = "transitional"
        elif reduced:
            reason = "reduced.rs"
        elif is_pub_owning:
            reason = "pub"
        else:
            continue

        documented = (
            "Upstream parity:" in block
            or bool(UPSTREAM_RE.search(block) and PARITY_STATUS_RE.search(block))
        )
        if not documented:
            missing.append((index + 1, name, reason))
    return missing


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print(
            "usage: find_missing_parity_headers.py <rust-file-or-dir> "
            "[<rust-file-or-dir> ...]",
            file=sys.stderr,
        )
        return 1

    files: list[Path] = []
    exit_code = 0
    for raw_path in argv[1:]:
        path = Path(raw_path)
        if path.is_dir():
            files.extend(sorted(path.rglob("*.rs")))
        elif path.exists():
            files.append(path)
        else:
            print(f"{raw_path}: missing file", file=sys.stderr)
            exit_code = 1

    total = 0
    for path in files:
        missing = scan_file(path)
        if not missing:
            print(f"{path}: OK")
            continue
        total += len(missing)
        print(f"{path}:")
        for line, name, reason in missing:
            print(f"  {line}: {name} [{reason}]")
    print(f"# total: {total} missing parity headers in {len(files)} file(s)", file=sys.stderr)
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
