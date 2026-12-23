#!/usr/bin/env python3
"""Generate and verify PWA manifests and responsive-pass contracts for all SPAs.

Single source for theme/background colors: assets/design/tokens.toml (ADR-0033).

Usage:
    python tools/web-kit/gen_pwa.py --write   # regenerate manifests + icon
    python tools/web-kit/gen_pwa.py --check   # verify byte-identity + contracts (default)
"""

import argparse
import json
import re
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
TOKENS = ROOT / "assets" / "design" / "tokens.toml"
ICON = HERE / "pwa-icon.svg"

PRODUCTS = {
    "explorer": {
        "dir": ROOT / "tools" / "explorer" / "web",
        "name": "Strangecoin Explorer",
        "short_name": "Explorer",
        "description": "Read-only Strangecoin block explorer web UI over the explorer REST API",
    },
    "console": {
        "dir": ROOT / "tools" / "agent-console",
        "name": "Strangecoin Agent Console",
        "short_name": "Console",
        "description": "Strangecoin agent console: ACP activity, escrow lifecycle and agent RPC",
    },
    "faucet": {
        "dir": ROOT / "tools" / "faucet" / "web",
        "name": "Strangecoin Faucet",
        "short_name": "Faucet",
        "description": "Strangecoin testnet faucet web UI",
    },
}

def icon_svg(tokens):
    c_from = tokens["colors"]["primary"]["500"]
    c_to = tokens["colors"]["accent"]["500"]
    c_bg = tokens["colors"]["neutral"]["900"]
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" '
        'width="64" height="64" role="img" aria-label="Strangecoin">\n'
        '  <defs>\n'
        '    <linearGradient id="sc-pwa-g" x1="0" y1="0" x2="1" y2="1">\n'
        f'      <stop offset="0" stop-color="{c_from}"/>\n'
        f'      <stop offset="1" stop-color="{c_to}"/>\n'
        '    </linearGradient>\n'
        '  </defs>\n'
        f'  <rect width="64" height="64" rx="14" fill="{c_bg}"/>\n'
        '  <path fill="url(#sc-pwa-g)" d="M32 10l5.6 12.4 13.4 1.4-9.9 8.9 '
        '2.8 13.2L32 39.3 20.1 45.9l2.8-13.2L13 23.8l13.4-1.4L32 10z"/>\n'
        f'  <circle cx="32" cy="32" r="5" fill="{c_bg}"/>\n'
        '</svg>\n'
    )

REQUIRED_MANIFEST_KEYS = (
    "name", "short_name", "description", "start_url", "scope",
    "display", "background_color", "theme_color", "lang", "icons",
)
REQUIRED_CSS = (
    "@media (max-width: 720px)",
    "@media (max-width: 480px)",
    "env(safe-area-inset-",
    "var(--sc-target-min)",
)


def resolve_role(tokens, role):
    spec = tokens["semantic"]["light"][role]
    if "color" in spec:
        return spec["color"]
    return tokens["colors"][spec["hue"]][str(spec["shade"])]


def manifest_for(product, meta, tokens):
    return {
        "name": meta["name"],
        "short_name": meta["short_name"],
        "description": meta["description"],
        "start_url": "./",
        "scope": "./",
        "display": "standalone",
        "background_color": resolve_role(tokens, "bg"),
        "theme_color": resolve_role(tokens, "primary"),
        "lang": "en",
        "icons": [
            {
                "src": "./pwa-icon.svg",
                "sizes": "any",
                "type": "image/svg+xml",
                "purpose": "any maskable",
            }
        ],
    }


def manifest_text(data):
    return json.dumps(data, indent=2, ensure_ascii=False, sort_keys=True) + "\n"


def check_index_html(spa_dir, manifest_name, theme_color):
    text = (spa_dir / "index.html").read_text(encoding="utf-8")
    viewport = re.search(r'<meta\s+name="viewport"\s+content="([^"]+)"', text)
    errors = []
    if not viewport:
        errors.append("missing viewport meta")
    else:
        for part in ("width=device-width", "initial-scale=1", "viewport-fit=cover"):
            if part not in viewport.group(1):
                errors.append(f"viewport meta missing {part}")
    if f'<meta name="theme-color" content="{theme_color}" />' not in text:
        errors.append(f"missing theme-color meta {theme_color}")
    if f'<link rel="manifest" href="./{manifest_name}" />' not in text:
        errors.append(f"missing manifest link ./{manifest_name}")
    if '<link rel="icon" type="image/svg+xml" href="./pwa-icon.svg" />' not in text:
        errors.append("missing pwa icon link")
    return errors


def check_css(spa_dir):
    css = (spa_dir / "src" / "styles" / "app.css").read_text(encoding="utf-8")
    return [f"CSS missing {token}" for token in REQUIRED_CSS if token not in css]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="regenerate manifests and icon")
    parser.add_argument("--check", action="store_true", help="verify contracts (default)")
    args = parser.parse_args()
    write = args.write and not args.check

    tokens = tomllib.loads(TOKENS.read_text(encoding="utf-8"))
    expected_icon = icon_svg(tokens)
    errors = []

    if write:
        ICON.write_text(expected_icon, encoding="utf-8")
    elif not ICON.is_file() or ICON.read_text(encoding="utf-8") != expected_icon:
        errors.append("tools/web-kit/pwa-icon.svg is missing or stale (run gen_pwa.py --write)")

    for name, meta in PRODUCTS.items():
        spa_dir = meta["dir"]
        manifest_name = f"{name}-manifest.webmanifest"
        manifest_path = spa_dir / "public" / manifest_name
        data = manifest_for(name, meta, tokens)
        expected = manifest_text(data)
        if write:
            manifest_path.write_text(expected, encoding="utf-8")
        else:
            if not manifest_path.is_file():
                errors.append(f"{manifest_path}: missing (run gen_pwa.py --write)")
            else:
                actual = manifest_path.read_text(encoding="utf-8")
                if actual != expected:
                    errors.append(f"{manifest_path}: content differs from tokens.toml source")
                try:
                    parsed = json.loads(actual)
                except json.JSONDecodeError as exc:
                    errors.append(f"{manifest_path}: invalid JSON ({exc})")
                else:
                    for key in REQUIRED_MANIFEST_KEYS:
                        if key not in parsed:
                            errors.append(f"{manifest_path}: missing required key {key}")
        icon_path = spa_dir / "public" / "pwa-icon.svg"
        if write:
            icon_path.write_text(expected_icon, encoding="utf-8")
        elif not icon_path.is_file() or icon_path.read_text(encoding="utf-8") != expected_icon:
            errors.append(f"{icon_path}: missing or differs from generated icon")
        errors.extend(check_index_html(spa_dir, manifest_name, data["theme_color"]))
        errors.extend(check_css(spa_dir))

    for error in errors:
        print("FAIL " + error)
    if write:
        print("wrote PWA manifests + icon from assets/design/tokens.toml")
    else:
        print(f"pwa/responsive check: {len(errors)} violations")
    return 1 if errors else 0


if __name__ == "__main__":
    sys.exit(main())
