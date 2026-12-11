#!/usr/bin/env python3
"""BF-S4-P04: dependency-free PromQL sanity gate for tools/metrics/dashboard.json.

This is a parser stub, not promtool: it checks structural mistakes that broke
Grafana panels in the past (unbalanced delimiters, range functions without a
[5m]-style window, wildcard metric names). It runs in the `source-gates` CI
job so no Rust build or Grafana instance is needed.
"""

import json
import re
import sys
from pathlib import Path

DASHBOARD = Path(__file__).resolve().parents[2] / "tools" / "metrics" / "dashboard.json"
RANGE_FUNCS = ("rate", "irate", "increase", "delta", "deriv")
WINDOW = re.compile(r"\[\d+(?:ms|s|m|h|d|w|y)\]")
PAIRS = {")": "(", "]": "[", "}": "{"}


def expressions(document):
    for panel in document.get("panels", []):
        for target in panel.get("targets", []):
            if "expr" in target:
                yield f"panel {panel.get('title', '?')}", target["expr"]
    for variable in document.get("templating", {}).get("list", []):
        query = variable.get("query")
        if isinstance(query, str):
            yield f"variable {variable.get('name', '?')}", query


def check(label, expr, errors):
    stack = []
    in_string = False
    escaped = False
    for char in expr:
        if escaped:
            escaped = False
            continue
        if char == "\\" and in_string:
            escaped = True
            continue
        if char == '"':
            in_string = not in_string
            continue
        if in_string:
            continue
        if char in "([{":
            stack.append(char)
        elif char in ")]}":
            if not stack or stack.pop() != PAIRS[char]:
                errors.append(f"{label}: unbalanced delimiter '{char}' in {expr!r}")
                return
    if stack:
        errors.append(f"{label}: unclosed delimiters {stack} in {expr!r}")
        return
    for func in RANGE_FUNCS:
        for match in re.finditer(rf"\b{func}\s*\(", expr):
            tail = expr[match.end() :]
            depth = 1
            end = 0
            for index, char in enumerate(tail):
                if char == "(":
                    depth += 1
                elif char == ")":
                    depth -= 1
                    if depth == 0:
                        end = index
                        break
            body = tail[:end] if end else tail
            if not WINDOW.search(body):
                errors.append(f"{label}: {func}() without a range window in {expr!r}")
    if re.match(r"^\s*[A-Za-z_:][\w:]*\*", expr):
        errors.append(f"{label}: wildcard in metric-name position in {expr!r}")


def main():
    document = json.loads(DASHBOARD.read_text(encoding="utf-8"))
    errors = []
    count = 0
    for label, expr in expressions(document):
        count += 1
        check(label, expr, errors)
    if errors:
        for error in errors:
            print(f"promql: {error}", file=sys.stderr)
        return 1
    print(f"promql: {count} expressions OK ({DASHBOARD.relative_to(Path.cwd())})")
    return 0


if __name__ == "__main__":
    sys.exit(main())
