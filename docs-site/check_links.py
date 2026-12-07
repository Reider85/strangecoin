#!/usr/bin/env python3
"""S4-ui-P03: offline link check for the generated mdBook source tree.

Relative Markdown links must resolve to a generated file; absolute http(s)
links are counted but not fetched (CI gates stay network-free). Anchors and
query strings are stripped before resolution.
"""

from __future__ import annotations

import argparse
import re
import sys
from pathlib import Path

LINK = re.compile(r"\[[^\]]*\]\(([^)]+)\)")
SKIP_PREFIXES = ("http://", "https://", "mailto:", "data:", "#")


def check(src: Path) -> int:
    if not src.is_dir():
        print(f"link-check: missing {src} (run generate.py first)", file=sys.stderr)
        return 1
    broken: list[str] = []
    checked = 0
    external = 0
    for path in sorted(src.rglob("*.md")):
        text = path.read_text(encoding="utf-8")
        for number, line in enumerate(text.splitlines(), 1):
            for target in LINK.findall(line):
                raw = target.strip().split()[0]
                if raw.startswith(SKIP_PREFIXES):
                    external += 1
                    continue
                cleaned = raw.split("#", 1)[0].split("?", 1)[0]
                if not cleaned:
                    continue
                checked += 1
                resolved = (path.parent / cleaned).resolve()
                if not resolved.is_file():
                    broken.append(f"{path.relative_to(src.parent)}:{number}: {raw}")
    if broken:
        print(f"link-check: {len(broken)} broken relative link(s):", file=sys.stderr)
        for item in broken:
            print(f"  {item}", file=sys.stderr)
        return 1
    print(f"link-check: {checked} relative links OK, {external} external links skipped")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("src", nargs="?", default="docs-site/src", help="generated mdBook src directory")
    args = parser.parse_args()
    return check(Path(args.src).resolve())


if __name__ == "__main__":
    sys.exit(main())
