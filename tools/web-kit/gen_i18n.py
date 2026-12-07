#!/usr/bin/env python3
"""Generate egui Fluent catalogs and web JSON catalogs from assets/design/i18n.

Usage:
    python tools/web-kit/gen_i18n.py --write   # regenerate all catalogs
    python tools/web-kit/gen_i18n.py --check   # verify parity + generated files (default)
"""

import json
import re
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
SOURCE = ROOT / "assets" / "design" / "i18n"
LOCALES = ("en", "ru", "zh")
PRODUCTS = {
    "explorer": ROOT / "tools" / "explorer" / "web" / "src" / "i18n",
    "console": ROOT / "tools" / "agent-console" / "src" / "i18n",
    "faucet": ROOT / "tools" / "faucet" / "web" / "src" / "i18n",
}
EGUI_OUTPUT = ROOT / "crates" / "strangecoin-ui" / "locales"
PLACEHOLDER = re.compile(r"\{\s*\$\s*(\w+)\s*\}")


def fluent(path):
    entries = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        stripped = line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        key, separator, value = stripped.partition(" = ")
        if not separator:
            raise ValueError(f"invalid Fluent entry in {path}: {line}")
        if key in entries:
            raise ValueError(f"duplicate Fluent key {key} in {path}")
        entries[key] = value
    return entries


def load_source():
    mapping = tomllib.loads((SOURCE / "key_map.toml").read_text(encoding="utf-8"))
    catalogs = {}
    for locale in LOCALES:
        locale_dir = SOURCE / locale
        catalogs[locale] = {
            "ui": (locale_dir / "ui.ftl").read_text(encoding="utf-8"),
            **{product: fluent(locale_dir / f"{product}.ftl") for product in PRODUCTS},
        }
    return mapping, catalogs


def web_value(value):
    return PLACEHOLDER.sub(lambda match: "{" + match.group(1) + "}", value)


def emit_web(entries, mapping):
    result = {}
    for fluent_id, value in entries.items():
        if fluent_id not in mapping:
            raise ValueError(f"missing key_map entry for Fluent id {fluent_id}")
        result[mapping[fluent_id]] = web_value(value)
    return json.dumps(result, ensure_ascii=False, indent=2) + "\n"


def verify_parity(mapping, catalogs):
    problems = []
    for product in PRODUCTS:
        keys = set(catalogs["en"][product])
        if keys != set(mapping[product]):
            problems.append(f"{product}: Fluent ids and key_map differ")
        if len(set(mapping[product].values())) != len(mapping[product]):
            problems.append(f"{product}: key_map web keys are not unique")
        for locale in LOCALES:
            if set(catalogs[locale][product]) != keys:
                problems.append(f"{locale}/{product}: key set differs from en")
            for fluent_id, value in catalogs[locale][product].items():
                if not value.strip():
                    problems.append(f"{locale}/{product}/{fluent_id}: empty value")
    return problems


def main():
    mapping, catalogs = load_source()
    problems = verify_parity(mapping, catalogs)
    if problems:
        for problem in problems:
            print("FAIL " + problem)
        return 1

    outputs = {}
    for locale in LOCALES:
        outputs[EGUI_OUTPUT / locale / "main.ftl"] = catalogs[locale]["ui"]
        for product, directory in PRODUCTS.items():
            outputs[directory / f"{locale}.json"] = emit_web(
                catalogs[locale][product], mapping[product]
            )

    if "--write" in sys.argv[1:]:
        for path, text in outputs.items():
            path.write_text(text, encoding="utf-8", newline="\n")
        print(f"wrote {len(outputs)} catalog files")
        return 0

    failures = 0
    for path, text in outputs.items():
        if not path.exists():
            print(f"FAIL {path.relative_to(ROOT)} missing: run gen_i18n.py --write")
            failures += 1
        elif path.read_text(encoding="utf-8") != text:
            print(f"FAIL {path.relative_to(ROOT)} stale: run gen_i18n.py --write")
            failures += 1
    if failures == 0:
        print(
            f"OK {len(outputs)} generated catalogs; 100% en/ru/zh key parity "
            f"across egui + {', '.join(PRODUCTS)}"
        )
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
