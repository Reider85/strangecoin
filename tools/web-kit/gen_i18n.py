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
# BF-S5-008 (S5-ui-P02 "0 stubs in production strings" grep gate):
# unavailable rows must be labeled honestly, never as stub/заглушка/占位.
STUB_LITERAL = re.compile(r"stub|заглушка|占位", re.IGNORECASE)
# zh fee-tip glossary (BF-S5-005): "tip (fee)" -> 小费, never 顶 (chain tip / 链顶).
ZH_FEE_TIP_IDS = {
    "ui": (
        "wallet-send-tip",
        "wallet-send-fee-warning-tip",
        "tx-detail-fee-tip",
        "tx-detail-fee-unavailable",
    ),
    "explorer": ("fee-miner", "tx-fee-tip"),
    "console": ("escrow-fee-tip",),
}


def fluent_text(text, path):
    entries = {}
    for line in text.splitlines():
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


def fluent(path):
    return fluent_text(path.read_text(encoding="utf-8"), path)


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


def verify_glossary(catalogs):
    problems = []
    zh = catalogs["zh"]
    entries_by_product = {**zh, "ui": fluent_text(zh["ui"], "zh/ui.ftl")}
    for product, ids in ZH_FEE_TIP_IDS.items():
        for fluent_id in ids:
            value = entries_by_product[product].get(fluent_id)
            if value is None:
                problems.append(
                    f"zh/{product}/{fluent_id}: missing fee-tip glossary key"
                )
            elif "小费" not in value or "顶" in value:
                problems.append(
                    f"zh/{product}/{fluent_id}: fee-tip must use 小费, not 顶: {value}"
                )
    return problems


def verify_no_stub_literals(catalogs):
    problems = []
    for locale in LOCALES:
        for product, entries in catalogs[locale].items():
            items = (
                fluent_text(entries, f"{locale}/{product}.ftl")
                if isinstance(entries, str)
                else entries
            )
            for fluent_id, value in items.items():
                if STUB_LITERAL.search(value):
                    problems.append(
                        f"{locale}/{product}/{fluent_id}: stub literal in production string: {value}"
                    )
    return problems


def main():
    mapping, catalogs = load_source()
    problems = (
        verify_parity(mapping, catalogs)
        + verify_glossary(catalogs)
        + verify_no_stub_literals(catalogs)
    )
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
