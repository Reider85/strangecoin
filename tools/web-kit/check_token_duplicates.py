#!/usr/bin/env python3
"""S4-ui-P04 grep-gate: no hand-duplicated design token values in sources.

Usage: python tools/web-kit/check_token_duplicates.py
Generated artifacts and documented non-token palettes are allowlisted.
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
SCAN_DIRS = (
    ROOT / "crates" / "strangecoin-ui" / "src",
    ROOT / "tools" / "explorer" / "web" / "src",
    ROOT / "tools" / "agent-console" / "src",
    ROOT / "tools" / "faucet" / "web" / "src",
    ROOT / "tools" / "web-kit" / "ts",
)
ALLOWLIST = {
    "crates/strangecoin-ui/src/tokens_generated.rs": "generated from assets/design/tokens.toml",
    "crates/strangecoin-ui/src/components/codeblock.rs": "syntax-highlighting palette (non-token)",
    "crates/strangecoin-ui/src/components/chart.rs": "computed HSL series palette (non-token)",
}
PATTERNS = (
    (re.compile(r"#[0-9a-fA-F]{6}\b"), "literal hex color"),
    (re.compile(r"Color::new\(\s*0x[0-9a-fA-F]{2}"), "literal Color::new(0x..) value"),
    (re.compile(r"Color32::from_rgb\(\s*\d"), "literal Color32::from_rgb value"),
)
A11Y_LITERALS = re.compile(r"\b(4\.5|3\.0|44\.0|2\.0)\b")
A11Y_FILES = (
    "crates/strangecoin-ui/src/accessibility.rs",
    "crates/strangecoin-ui/src/focus.rs",
    "crates/strangecoin-ui/src/tokens.rs",
)


def main():
    violations = []
    scanned = 0
    css = (ROOT / "tools/web-kit/tokens.css").read_text(encoding="utf-8")
    defined = set(re.findall(r"--sc-[a-z0-9-]+(?=\s*:)", css))
    for directory in SCAN_DIRS:
        for path in sorted(directory.rglob("*")):
            if not path.is_file() or path.suffix not in {".rs", ".css", ".ts", ".tsx"}:
                continue
            relative = path.relative_to(ROOT).as_posix()
            scanned += 1
            if relative in ALLOWLIST:
                continue
            text = path.read_text(encoding="utf-8")
            for number, line in enumerate(text.splitlines(), 1):
                for pattern, label in PATTERNS:
                    if pattern.search(line):
                        violations.append(f"{relative}:{number}: {label}: {line.strip()}")
                if relative in A11Y_FILES and A11Y_LITERALS.search(line):
                    violations.append(f"{relative}:{number}: hardcoded a11y threshold: {line.strip()}")
                for variable in re.findall(r"var\((--sc-[a-z0-9-]+)", line):
                    if variable not in defined:
                        violations.append(f"{relative}:{number}: undefined CSS variable {variable}")
    for violation in violations:
        print("FAIL " + violation)
    print(
        f"scanned {scanned} source files, {len(violations)} duplicate token literals"
    )
    for path, reason in ALLOWLIST.items():
        print(f"allowlisted {path}: {reason}")
    return 1 if violations else 0


if __name__ == "__main__":
    sys.exit(main())
