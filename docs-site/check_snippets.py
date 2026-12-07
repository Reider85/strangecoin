#!/usr/bin/env python3
"""S4-ui-P03: prove the Agent-quickstart mcp.json is copied, not retyped.

Three sources must carry the same stdio snippet after normalisation:
  - docs/agents/cookbook.md:15-24 (truth),
  - docs-site/src/agent-quickstart{,.ru,.zh}.md (generated copies),
  - tools/agent-console/src/pages/McpCatalog.tsx (STDIO_SNIPPET, `<path>` normalised).
"""

from __future__ import annotations

import argparse
import json
import re
import sys
from pathlib import Path

FENCE = re.compile(r"```json\s*\n(.*?)\n```", re.DOTALL)
TS_SNIPPET = re.compile(r"const STDIO_SNIPPET = `(.*?)`;", re.DOTALL)


def first_json_block(path: Path) -> str:
    match = FENCE.search(path.read_text(encoding="utf-8"))
    if not match:
        raise ValueError(f"no json block in {path}")
    return canonical(match.group(1))


def canonical(raw: str) -> str:
    raw = raw.replace("<path>", "/tmp/sc-mcp")
    return json.dumps(json.loads(raw), sort_keys=True, separators=(",", ":"))


def check(root: Path) -> int:
    truth = first_json_block(root / "docs" / "agents" / "cookbook.md")
    sources = [
        root / "docs-site" / "src" / "agent-quickstart.md",
        root / "docs-site" / "src" / "agent-quickstart.ru.md",
        root / "docs-site" / "src" / "agent-quickstart.zh.md",
    ]
    errors = []
    for path in sources:
        try:
            value = first_json_block(path)
        except (ValueError, json.JSONDecodeError) as exc:
            errors.append(f"{path}: {exc}")
            continue
        if value != truth:
            errors.append(f"{path}: snippet differs from cookbook")
    ts = root / "tools" / "agent-console" / "src" / "pages" / "McpCatalog.tsx"
    match = TS_SNIPPET.search(ts.read_text(encoding="utf-8"))
    if not match:
        errors.append(f"{ts}: STDIO_SNIPPET not found")
    elif canonical(match.group(1)) != truth:
        errors.append(f"{ts}: STDIO_SNIPPET differs from cookbook")
    if errors:
        print("snippet-check: FAILED", file=sys.stderr)
        for item in errors:
            print(f"  {item}", file=sys.stderr)
        return 1
    print(f"snippet-check: {len(sources) + 1} mcp.json copies byte-equivalent (canonical JSON)")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", default=".", help="repository root")
    args = parser.parse_args()
    return check(Path(args.root).resolve())


if __name__ == "__main__":
    sys.exit(main())
