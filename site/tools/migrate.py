#!/usr/bin/env python3
"""One-time migration: split the hand-written website pages into fragments.

Reads website/*.html and website/docs/*.html and writes, under site/src/:
  - pages/<slug>.html        the <main> content of each page (verbatim)
  - partials/topbar-home.html, partials/topbar-docs.html, partials/footer.html
  - nav.json                 docs sidebar structure (sections -> links)
  - manifest.generated.ts    per-page head metadata + body attributes

Re-running is safe: outputs are regenerated from the current website/ pages.
"""
from __future__ import annotations

import json
import re
from pathlib import Path

REPO = Path(__file__).resolve().parents[2]
SITE = REPO / "site"
SRC = SITE / "src"


def grab(text: str, start: str, end: str, name: str) -> str:
    i = text.find(start)
    if i < 0:
        raise SystemExit(f"missing {start!r} in {name}")
    j = text.find(end, i)
    if j < 0:
        raise SystemExit(f"missing {end!r} in {name}")
    return text[i + len(start) : j]


SITE_BASE = "/atrain/"


def absolutize(html: str, dir_path: str, keep_src: bool = False) -> str:
    """Rewrite relative hrefs (and srcs) to base-absolute paths.

    The prerender crawler only follows hrefs starting with '/' or './', and
    one copy of the chrome must work at every directory depth — absolute
    paths solve both. '/atrain/index.html' collapses to the directory URL so
    the crawl lands on the index route instead of a splat catch-all.
    """
    import posixpath

    def fix(m: re.Match) -> str:
        name, href = m.group(1), m.group(2)
        if href.startswith(("http://", "https://", "mailto:", "#", "/")):
            return m.group(0)
        resolved = posixpath.normpath(posixpath.join(dir_path, href))
        if not resolved.startswith("/"):
            resolved = "/" + resolved
        if resolved == SITE_BASE + "index.html":
            resolved = SITE_BASE
        return f'{name}="{resolved}"'

    html = re.sub(r'(href|src)="([^"]+)"', fix, html)
    return html


def meta(text: str, name: str) -> dict:
    def one(pattern: str, group: int = 1) -> str | None:
        m = re.search(pattern, text)
        return m.group(group).strip() if m else None

    body_m = re.search(r"<body([^>]*)>", text)
    attrs = body_m.group(1) if body_m else ""
    cls = re.search(r'class="([^"]*)"', attrs)
    page = re.search(r'data-page="([^"]*)"', attrs)
    return {
        "title": one(r"<title>(.*?)</title>") or "",
        "description": one(r'<meta name="description" content="([^"]*)">') or "",
        "canonical": one(r'<link rel="canonical" href="([^"]*)">') or "",
        "ogTitle": one(r'<meta property="og:title" content="([^"]*)">') or "",
        "ogDescription": one(r'<meta property="og:description" content="([^"]*)">') or "",
        "ogUrl": one(r'<meta property="og:url" content="([^"]*)">') or "",
        "themeColor": one(r'<meta name="theme-color" content="([^"]*)">') or "#080c14",
        "bodyClass": cls.group(1) if cls else "",
        "dataPage": page.group(1) if page else "",
        "searchBase": (re.search(r'data-search-base="([^"]*)"', attrs) or [None, ""])[1],
    }


def main() -> None:
    pages_dir = SRC / "pages"
    partials_dir = SRC / "partials"
    pages_dir.mkdir(parents=True, exist_ok=True)
    partials_dir.mkdir(parents=True, exist_ok=True)

    manifest: dict[str, dict] = {}
    nav: list[dict] = []
    nav_done = False
    topbar_done = False

    files = sorted(REPO.glob("website/*.html")) + sorted(REPO.glob("website/docs/*.html"))
    for f in files:
        slug = f.stem  # index, docs, cli-reference, ...
        text = f.read_text()
        m = re.search(r'<main[^>]*id="main"[^>]*>', text)
        if not m:
            raise SystemExit(f"missing <main id=main> in {f.name}")
        j = text.find("</main>", m.end())
        if j < 0:
            raise SystemExit(f"missing </main> in {f.name}")
        main_html = text[m.end() : j]
        dir_path = SITE_BASE + ("docs/" if f.parent.name == "docs" else "")
        (pages_dir / f"{slug}.html").write_text(
            absolutize(main_html.strip(), dir_path, keep_src=True) + "\n"
        )
        manifest[slug] = meta(text, f.name)

        is_docs = 'class="page-docs"' in text
        if is_docs and not nav_done:
            # Sidebar structure -> nav.json (active markers stripped).
            sidebar = grab(text, '<aside class="docs-sidebar"', "</aside>", f.name)
            for sec_m in re.finditer(r'<div class="sidebar-section">(.*?)</div>', sidebar, re.S):
                sec = sec_m.group(1)
                heading = re.search(r'<p class="sidebar-heading">(.*?)</p>', sec)
                links = [
                    {"slug": m.group(1), "label": m.group(2)}
                    for m in re.finditer(
                        r'<li><a href="(?:[^/"]*/)?([^/"]+)"[^>]*>([^<]+)</a></li>', sec
                    )
                ]
                if heading and links:
                    nav.append({"heading": heading.group(1), "links": links})
            nav_done = True
        if not topbar_done and 'class="topbar"' in text:
            inner = grab(text, '<header class="topbar">', "</header>", f.name).strip()
            (partials_dir / "topbar-inner.html").write_text(
                absolutize(inner, SITE_BASE) + "\n"
            )
            topbar_done = True
        if f.name == "index.html":
            inner = grab(text, '<footer class="site-footer">', "</footer>", f.name).strip()
            (partials_dir / "footer-inner.html").write_text(
                absolutize(inner, SITE_BASE) + "\n"
            )

    (SRC / "nav.json").write_text(json.dumps(nav, indent=2) + "\n")

    # Page manifest for the static generator (tools/prerender.mjs).
    page_list = []
    for slug in sorted(manifest):
        if slug == "404":
            continue  # GitHub Pages serves its own 404 page
        kind = "home" if slug == "index" else "hub" if slug == "docs" else "doc"
        page_list.append({"slug": slug, "kind": kind})
    (SRC / "pages.json").write_text(json.dumps(page_list, indent=2) + "\n")

    # Raw fragment imports, keyed by page slug.
    imports = []
    entries = []
    for slug in sorted(manifest):
        # Manifest keys are page stems ("cli-reference"); fragments live as
        # <stem>.html on disk.
        ident = 'page_' + re.sub(r'[^0-9A-Za-z]+', '_', slug)
        imports.append(f"import {ident} from './pages/{slug}.html?raw';")
        entries.append(f"  {json.dumps(slug)}: {ident},")
    (SRC / "pages.generated.ts").write_text(
        "// Generated by site/tools/migrate.py — do not edit by hand.\n"
        + "\n".join(imports)
        + "\n\nexport const PAGES_RAW: Record<string, string> = {\n"
        + "\n".join(entries)
        + "\n};\n"
    )
    manifest_ts = (
        "// Generated by site/tools/migrate.py — do not edit by hand.\n"
        "export interface PageMeta {\n"
        "  title: string;\n"
        "  description: string;\n"
        "  canonical: string;\n"
        "  ogTitle: string;\n"
        "  ogDescription: string;\n"
        "  ogUrl: string;\n"
        "  themeColor: string;\n"
        "  bodyClass: string;\n"
        "  dataPage: string;\n"
        "  searchBase: string;\n"
        "}\n\n"
        "export const PAGES: Record<string, PageMeta> = "
        + json.dumps(manifest, indent=2)
        + " as const;\n"
    )
    (SRC / "manifest.generated.ts").write_text(manifest_ts)
    print(f"pages={len(manifest)} nav_sections={len(nav)}")


if __name__ == "__main__":
    main()