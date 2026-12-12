#!/usr/bin/env python3
"""List Rust functions that likely lack a nearby 'Upstream parity:' comment."""

from __future__ import annotations

import re
import sys
from pathlib import Path

FN_RE = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?fn\s+([A-Za-z_][A-Za-z0-9_]*)\s*\(",
)


def has_nearby_parity_comment(lines: list[str], index: int, window: int = 12) -> bool:
    start = max(0, index - window)
    for i in range(index - 1, start - 1, -1):
        text = lines[i].strip()
        if not text:
            continue
        if "Upstream parity:" in text:
            return True
        if not text.startswith("//"):
            return False
    return False


def scan_file(path: Path) -> list[tuple[int, str]]:
    lines = path.read_text().splitlines()
    missing: list[tuple[int, str]] = []
    for index, line in enumerate(lines):
        match = FN_RE.match(line)
        if not match:
            continue
        name = match.group(1)
        if not has_nearby_parity_comment(lines, index):
            missing.append((index + 1, name))
    return missing


def main(argv: list[str]) -> int:
    if len(argv) < 2:
        print("usage: find_missing_parity_headers.py <rust-file> [<rust-file> ...]", file=sys.stderr)
        return 1

    exit_code = 0
    for raw_path in argv[1:]:
        path = Path(raw_path)
        if not path.exists():
            print(f"{raw_path}: missing file", file=sys.stderr)
            exit_code = 1
            continue
        missing = scan_file(path)
        if not missing:
            print(f"{raw_path}: OK")
            continue
        print(f"{raw_path}:")
        for line, name in missing:
            print(f"  {line}: {name}")
    return exit_code


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
