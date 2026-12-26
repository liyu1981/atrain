#!/usr/bin/env python3
"""Build one browser search index from each rendered locale tree."""
from html.parser import HTMLParser
from pathlib import Path
import json
import re

ROOT = Path(__file__).resolve().parents[1]
DIST = ROOT / "dist"
LOCALES = [item["code"] for item in json.loads((ROOT / "src/i18n/locales.json").read_text(encoding="utf-8"))]


class ArticleParser(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.in_article = False
        self.article_depth = 0
        self.skip_depth = 0
        self.capture = None
        self.capture_tag = None
        self.capture_buffer = ""
        self.article_text = []
        self.captures = {"title": [], "section": [], "desc": []}
        self.headings = []
        self.heading = None

    def handle_starttag(self, tag, attrs):
        attrs = dict(attrs)
        classes = attrs.get("class", "").split()
        if tag == "article" and "doc-article" in classes:
            self.in_article = True
            self.article_depth = 1
            return
        if not self.in_article:
            return
        if tag == "article":
            self.article_depth += 1
        if tag in ("script", "style"):
            self.skip_depth += 1
        if tag == "h1":
            self.capture = "title"
            self.capture_tag = tag
            self.capture_buffer = ""
        elif tag == "p" and "eyebrow" in classes:
            self.capture = "section"
            self.capture_tag = tag
            self.capture_buffer = ""
        elif tag == "p" and "page-lede" in classes:
            self.capture = "desc"
            self.capture_tag = tag
            self.capture_buffer = ""
        elif tag in ("h2", "h3") and attrs.get("id"):
            self.heading = {"id": attrs["id"], "text": []}

    def handle_endtag(self, tag):
        if not self.in_article:
            return
        if tag in ("script", "style") and self.skip_depth:
            self.skip_depth -= 1
        if self.capture and tag == self.capture_tag:
            self.captures[self.capture] = self.capture_buffer
            self.capture = None
            self.capture_tag = None
        if tag in ("h2", "h3") and self.heading:
            self.headings.append({"id": self.heading["id"], "text": clean("".join(self.heading["text"]))})
            self.heading = None
        if tag == "article":
            self.article_depth -= 1
            if self.article_depth == 0:
                self.in_article = False

    def handle_data(self, data):
        if not self.in_article or self.skip_depth:
            return
        self.article_text.append(data)
        if self.capture:
            self.capture_buffer += data
        if self.heading is not None:
            self.heading["text"].append(data)


def clean(value):
    return re.sub(r"\s+", " ", value).strip()


def build(locale):
    prefix = "" if locale == "en" else locale
    docs = DIST / prefix / "docs"
    entries = []
    for path in sorted(docs.glob("*.html")):
        if path.name == "index.html":
            continue
        parser = ArticleParser()
        parser.feed(path.read_text(encoding="utf-8"))
        if not parser.captures["title"]:
            raise SystemExit(f"missing doc article in {path}")
        entries.append({
            "page": path.stem,
            "section": clean(parser.captures["section"]),
            "title": clean(parser.captures["title"]),
            "desc": clean(parser.captures["desc"]),
            "headings": parser.headings,
            "text": clean("".join(parser.article_text)),
        })
    out = DIST / "assets" / ("search-index.js" if locale == "en" else f"{locale}/search-index.js")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("/* Generated from the rendered " + locale + " site. */\nwindow.ATRAIN_SEARCH_INDEX = " + json.dumps(entries, ensure_ascii=False) + ";\n", encoding="utf-8")
    print(f"{locale}: wrote {len(entries)} pages to {out.relative_to(DIST)}")


if __name__ == "__main__":
    for item in LOCALES:
        build(item)
