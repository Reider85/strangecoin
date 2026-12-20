#!/usr/bin/env python3
"""ADR-0036 Amendment D: offline gate for the static GitHub Pages landing page.

Checks the committed landing tree under ``docs-site/landing/`` without network
access or third-party packages:

* required files exist (HTML, CSS, JS, favicon, robots, sitemap);
* every relative ``href``/``src`` resolves to a landing file or a staged
  repository asset (allowlist matches ``.github/workflows/pages.yml``);
* the star CTA, canonical URL, Open Graph / Twitter metadata and JSON-LD exist;
* interactive wiring is sound (copy targets exist, ids are unique);
* ``assets/social-preview.png`` is a real 1280x640 PNG.

The check is deterministic: same repository -> same verdict, no clock/RNG.
"""

from __future__ import annotations

import argparse
import re
import struct
import sys
from html.parser import HTMLParser
from pathlib import Path

REPO_URL = "https://github.com/Reider85/strangecoin"
STARS_URL = "https://github.com/Reider85/strangecoin/stargazers"
SITE_URL = "https://reider85.github.io/strangecoin/"
REQUIRED_FILES = (
    "index.html",
    "landing.css",
    "landing.js",
    "favicon.svg",
    "robots.txt",
    "sitemap.xml",
)
STAGED_ASSETS = {
    "assets/tokens.css": "tools/web-kit/tokens.css",
    "assets/strangecoin-demo.gif": "assets/strangecoin-demo.gif",
    "assets/strangecoin-demo.mp4": "assets/strangecoin-demo.mp4",
    "assets/architecture.png": "assets/architecture.png",
    "assets/social-preview.png": "assets/social-preview.png",
}
STAGED_DIRS = ("docs/", "explorer/", "console/", "faucet/")
SKIP_PREFIXES = ("http://", "https://", "mailto:", "data:", "javascript:", "#")
CSS_URL = re.compile(r"url\(\s*['\"]?([^'\")]+)['\"]?\s*\)")


class LandingParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.ids: list[str] = []
        self.hrefs: list[str] = []
        self.srcs: list[str] = []
        self.canonical: list[str] = []
        self.stylesheets: list[str] = []
        self.scripts: list[str] = []
        self.meta: dict[str, str] = {}
        self.anchors: list[dict[str, str]] = []
        self.copy_targets: list[str] = []
        self.buttons: list[dict[str, str]] = []
        self.h1_count = 0
        self.has_main = False
        self.lang = ""
        self.title = ""
        self._in_title = False
        self._in_jsonld = False
        self.jsonld: list[str] = []
        self._jsonld_buf: list[str] = []
        self._title_buf: list[str] = []
        self.has_textarea_fallback = False

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        values = {key: value or "" for key, value in attrs}
        if "id" in values:
            self.ids.append(values["id"])
        if tag == "html":
            self.lang = values.get("lang", "")
        elif tag == "title":
            self._in_title = True
        elif tag == "main":
            self.has_main = True
        elif tag == "h1":
            self.h1_count += 1
        elif tag == "a":
            href = values.get("href", "")
            self.anchors.append(values)
            if href:
                self.hrefs.append(href)
        elif tag == "link":
            rel = values.get("rel", "").lower()
            href = values.get("href", "")
            if href:
                self.hrefs.append(href)
            if "canonical" in rel.split():
                self.canonical.append(href)
            if "stylesheet" in rel.split():
                self.stylesheets.append(href)
        elif tag == "meta":
            key = values.get("name") or values.get("property")
            if key:
                self.meta[key] = values.get("content", "")
        elif tag == "script":
            src = values.get("src", "")
            if src:
                self.scripts.append(src)
                self.srcs.append(src)
            if values.get("type", "").lower() == "application/ld+json":
                self._in_jsonld = True
                self._jsonld_buf = []
        elif tag in ("img", "source", "video", "audio", "embed", "iframe"):
            for attr in ("src", "poster"):
                value = values.get(attr, "")
                if value:
                    self.srcs.append(value)
        elif tag == "button":
            self.buttons.append(values)
            target = values.get("data-copy-target", "")
            if target:
                self.copy_targets.append(target)

    def handle_endtag(self, tag: str) -> None:
        if tag == "title" and self._in_title:
            self._in_title = False
            self.title = "".join(self._title_buf).strip()
        elif tag == "script" and self._in_jsonld:
            self._in_jsonld = False
            self.jsonld.append("".join(self._jsonld_buf).strip())

    def handle_data(self, data: str) -> None:
        if self._in_title:
            self._title_buf.append(data)
        if self._in_jsonld:
            self._jsonld_buf.append(data)


def png_size(path: Path) -> tuple[int, int] | None:
    data = path.read_bytes()
    if len(data) < 24 or data[:8] != b"\x89PNG\r\n\x1a\n" or data[12:16] != b"IHDR":
        return None
    return struct.unpack(">II", data[16:24])


def resolve_relative(root: Path, landing: Path, raw: str) -> str | None:
    """Return a human-readable reason if ``raw`` cannot be resolved."""
    cleaned = raw.split("#", 1)[0].split("?", 1)[0]
    if not cleaned:
        return None
    if cleaned in (".", "./"):
        return None
    if cleaned in STAGED_ASSETS:
        if not (root / STAGED_ASSETS[cleaned]).is_file():
            return f"staged asset missing: {STAGED_ASSETS[cleaned]}"
        return None
    if cleaned in STAGED_DIRS or any(cleaned.startswith(prefix) for prefix in STAGED_DIRS):
        return None
    candidate = (landing / cleaned).resolve()
    try:
        candidate.relative_to(landing.resolve())
    except ValueError:
        return f"path escapes landing directory: {raw}"
    if candidate.is_file() or candidate.is_dir():
        return None
    return f"missing landing file: {raw}"


def check(root: Path) -> int:
    landing = root / "docs-site" / "landing"
    errors: list[str] = []

    for name in REQUIRED_FILES:
        if not (landing / name).is_file():
            errors.append(f"missing required landing file: docs-site/landing/{name}")
    if errors:
        print("landing-check: FAILED", file=sys.stderr)
        for item in errors:
            print(f"  {item}", file=sys.stderr)
        return 1

    html = (landing / "index.html").read_text(encoding="utf-8")
    parser = LandingParser()
    parser.feed(html)
    parser.close()

    if parser.lang != "en":
        errors.append(f"<html lang='en'> expected, got {parser.lang!r}")
    if not parser.title:
        errors.append("missing <title>")
    if parser.h1_count != 1:
        errors.append(f"expected exactly one <h1>, found {parser.h1_count}")
    if not parser.has_main:
        errors.append("missing <main> landmark")
    if "#main" not in parser.hrefs:
        errors.append("missing skip link to #main")

    duplicates = sorted({item for item in parser.ids if parser.ids.count(item) > 1})
    if duplicates:
        errors.append(f"duplicate ids: {', '.join(duplicates)}")
    missing_ids = [target for target in parser.copy_targets if target not in parser.ids]
    if missing_ids:
        errors.append(f"data-copy-target points to missing ids: {', '.join(sorted(set(missing_ids)))}")
    if not parser.copy_targets:
        errors.append("no copy buttons found")

    for raw in parser.hrefs + parser.srcs:
        if raw.startswith(SKIP_PREFIXES):
            continue
        reason = resolve_relative(root, landing, raw)
        if reason:
            errors.append(f"index.html: {reason}")

    for sheet in parser.stylesheets:
        if sheet.startswith(SKIP_PREFIXES):
            continue
        reason = resolve_relative(root, landing, sheet)
        if reason:
            errors.append(f"stylesheet: {reason}")
    if "assets/tokens.css" not in parser.stylesheets:
        errors.append("landing must link the generated tokens stylesheet assets/tokens.css")

    css = (landing / "landing.css").read_text(encoding="utf-8")
    for raw in CSS_URL.findall(css):
        if raw.startswith(SKIP_PREFIXES):
            continue
        reason = resolve_relative(root, landing, raw)
        if reason:
            errors.append(f"landing.css: {reason}")

    star_links = [
        anchor
        for anchor in parser.anchors
        if anchor.get("href") == STARS_URL
    ]
    if len(star_links) < 2:
        errors.append(f"expected at least two star CTA links to {STARS_URL}, found {len(star_links)}")
    for anchor in star_links:
        if "noopener" not in anchor.get("rel", "").split():
            errors.append("star CTA link is missing rel=noopener")
    if not any("btn-primary" in anchor.get("class", "").split() for anchor in star_links):
        errors.append("star CTA link must use the primary button style")
    if not any(anchor.get("href") == REPO_URL for anchor in parser.anchors):
        errors.append(f"missing repository link {REPO_URL}")

    if parser.canonical != [SITE_URL]:
        errors.append(f"canonical link must be {SITE_URL}, got {parser.canonical}")

    required_meta = {
        "description": None,
        "og:type": "website",
        "og:site_name": "Strangecoin",
        "og:title": None,
        "og:description": None,
        "og:url": SITE_URL,
        "og:image": f"{SITE_URL}assets/social-preview.png",
        "og:image:width": "1280",
        "og:image:height": "640",
        "og:image:alt": None,
        "twitter:card": "summary_large_image",
        "twitter:title": None,
        "twitter:description": None,
        "twitter:image": f"{SITE_URL}assets/social-preview.png",
    }
    for key, expected in required_meta.items():
        value = parser.meta.get(key, "")
        if not value:
            errors.append(f"missing meta {key}")
        elif expected is not None and value != expected:
            errors.append(f"meta {key} must be {expected!r}, got {value!r}")

    if not any("SoftwareSourceCode" in block for block in parser.jsonld):
        errors.append("missing JSON-LD SoftwareSourceCode block")
    elif not any(f'"{REPO_URL}"' in block for block in parser.jsonld):
        errors.append("JSON-LD block must reference codeRepository URL")

    robots = (landing / "robots.txt").read_text(encoding="utf-8")
    if f"Sitemap: {SITE_URL}sitemap.xml" not in robots:
        errors.append("robots.txt must point to the Pages sitemap")
    sitemap = (landing / "sitemap.xml").read_text(encoding="utf-8")
    for path in ("", "docs/", "explorer/", "console/", "faucet/"):
        if f"<loc>{SITE_URL}{path}</loc>" not in sitemap:
            errors.append(f"sitemap.xml missing {SITE_URL}{path}")

    favicon = (landing / "favicon.svg").read_text(encoding="utf-8").lstrip()
    if not favicon.startswith("<svg"):
        errors.append("favicon.svg is not an SVG document")

    preview = root / "assets" / "social-preview.png"
    size = png_size(preview) if preview.is_file() else None
    if size is None:
        errors.append("assets/social-preview.png is not a PNG file (magic/IHDR missing)")
    elif size != (1280, 640):
        errors.append(f"assets/social-preview.png must be 1280x640, got {size[0]}x{size[1]}")

    if errors:
        print("landing-check: FAILED", file=sys.stderr)
        for item in errors:
            print(f"  {item}", file=sys.stderr)
        return 1

    print(
        "landing-check: OK "
        f"({len(parser.hrefs) + len(parser.srcs)} links/assets, "
        f"{len(star_links)} star CTAs, social-preview 1280x640 PNG)"
    )
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", default=None, help="repository root (default: script parent)")
    args = parser.parse_args()
    root = Path(args.root).resolve() if args.root else Path(__file__).resolve().parents[1]
    return check(root)


if __name__ == "__main__":
    sys.exit(main())
