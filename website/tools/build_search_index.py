#!/usr/bin/env python3
"""Regenerate website/assets/search-index.js from the docs pages.

Run this after adding or editing pages in website/docs/:

    python3 tools/build_search_index.py

The output is a small JS file (window.ATRAIN_SEARCH_INDEX) that assets/app.js
uses for full-text search across all documentation pages.
"""
import glob
import html.parser
import json
import os
import re
import sys

SITE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
DOCS_DIR = os.path.join(SITE, "docs")
OUT = os.path.join(SITE, "assets", "search-index.js")


class TextExtractor(html.parser.HTMLParser):
    SKIP = {"script", "style"}

    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.parts = []
        self._skip_depth = 0

    def handle_starttag(self, tag, attrs):
        if tag in self.SKIP:
            self._skip_depth += 1

    def handle_endtag(self, tag):
        if tag in self.SKIP and self._skip_depth:
            self._skip_depth -= 1

    def handle_data(self, data):
        if not self._skip_depth:
            self.parts.append(data)

    def text(self):
        return re.sub(r"\s+", " ", "".join(self.parts)).strip()


def plain_text(fragment):
    parser = TextExtractor()
    parser.feed(fragment)
    return parser.text()


def match(pattern, source, flags=0):
    m = re.search(pattern, source, flags)
    return m.group(1).strip() if m else ""


def main():
    paths = sorted(glob.glob(os.path.join(DOCS_DIR, "*.html")))
    if not paths:
        sys.exit("no pages found in %s" % DOCS_DIR)

    entries = []
    for path in paths:
        page = os.path.splitext(os.path.basename(path))[0]
        source = open(path, encoding="utf-8").read()

        article = match(r'(<article class="doc-article prose"[^>]*>.*?</article>)', source, re.S)
        if not article:
            sys.exit("no <article class=\"doc-article\"> in %s" % path)

        title = match(r"<h1>(.*?)</h1>", article)
        section = plain_text(match(r'<p class="eyebrow">(.*?)</p>', article)) or "Docs"
        desc = plain_text(match(r'<p class="page-lede">(.*?)</p>', article))

        headings = [
            {"id": m.group(2), "text": plain_text(m.group(3))}
            for m in re.finditer(r'<h([23]) id="([^"]+)">(.*?)</h\1>', article, re.S)
        ]

        body_only = re.sub(r'<header class="page-header">.*?</header>', "", article, flags=re.S)
        entries.append({
            "page": page,
            "section": section,
            "title": title or page,
            "desc": desc,
            "headings": headings,
            "text": plain_text(body_only),
        })

    with open(OUT, "w", encoding="utf-8") as fh:
        fh.write("/* Generated from website/docs/*.html by tools/build_search_index.py. Do not edit. */\n")
        fh.write("window.ATRAIN_SEARCH_INDEX = ")
        json.dump(entries, fh, ensure_ascii=False)
        fh.write(";\n")

    print("wrote %s (%d pages, %d KB)" % (OUT, len(entries), os.path.getsize(OUT) // 1024))


if __name__ == "__main__":
    main()