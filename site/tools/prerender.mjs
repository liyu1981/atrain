#!/usr/bin/env node
/** Generate the static site by fetching the built Start server.
 *
 * `vite build` emits the client bundle; the node server in dist/server renders
 * every route with the shared root document (theme script, chrome, head meta).
 * We fetch each page URL once and write the HTML to the exact deploy path
 * (index.html, docs.html, docs/<page>.html), injecting the per-page body
 * attributes the stylesheet keys off. Assets come from dist/client/assets and
 * site/public/.
 *
 * Usage: node tools/prerender.mjs   (after `pnpm build`)
 * Output: dist/site/
 */
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const BASE = process.env.ATRAIN_SITE_BASE ?? '/atrain/';
const PORT = Number(process.env.SITE_PRERENDER_PORT ?? 3999);
const OUT = path.join(ROOT, 'dist', 'site');

const pages = JSON.parse(fs.readFileSync(path.join(ROOT, 'src', 'pages.json'), 'utf8'));

const BODY_ATTRS = {
  home: 'class="page-home" data-page="home"',
  hub: 'class="page-docs" data-page="docs" data-search-base="docs/"',
  doc: 'class="page-docs" data-page="docs" data-search-base=""',
};

function urlFor(page) {
  if (page.kind === 'home') return '';
  if (page.kind === 'hub') return 'docs.html';
  return `docs/${page.slug}.html`;
}

function outFor(page) {
  const url = urlFor(page);
  return path.join(OUT, url === '' ? 'index.html' : url);
}

const mod = await import(pathToFileURL(path.join(ROOT, 'dist', 'server', 'server.js')).href);
const fetchFn = mod.default.fetch;

const httpServer = http.createServer(async (req, res) => {
  try {
    const url = new URL(req.url ?? '/', `http://${req.headers.host ?? '127.0.0.1'}`);
    const headers = {};
    for (const [k, v] of Object.entries(req.headers)) {
      if (v !== undefined) headers[k] = Array.isArray(v) ? v.join(', ') : v;
    }
    const response = await fetchFn(new Request(url, { method: req.method, headers }));
    res.writeHead(response.status, Object.fromEntries(response.headers));
    res.end(Buffer.from(await response.arrayBuffer()));
  } catch (err) {
    res.statusCode = 500;
    res.end(String(err));
  }
});

try {
  await new Promise((resolve) => httpServer.listen(PORT, '127.0.0.1', resolve));
  fs.rmSync(OUT, { recursive: true, force: true });
  fs.mkdirSync(OUT, { recursive: true });

  for (const page of pages) {
    const url = `http://127.0.0.1:${PORT}${BASE}${urlFor(page)}`;
    const res = await fetch(url);
    if (!res.ok) throw new Error(`${url} -> ${res.status}`);
    let html = await res.text();
    html = html.replace('<body>', `<body ${BODY_ATTRS[page.kind]}>`);
    const file = outFor(page);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, html);
    console.log('wrote', path.relative(ROOT, file));
  }

  // Client bundle assets + static public files.
  fs.cpSync(path.join(ROOT, 'dist', 'client', 'assets'), path.join(OUT, 'assets'), {
    recursive: true,
  });
  for (const f of fs.readdirSync(path.join(ROOT, 'public'))) {
    const src = path.join(ROOT, 'public', f);
    if (fs.statSync(src).isDirectory()) continue;
    fs.copyFileSync(src, path.join(OUT, f));
  }
  // Canonical assets live in website/assets until the B4 cutover moves the
  // site source of truth into site/public/.
  const publicAssets = path.join(ROOT, 'public', 'assets');
  fs.cpSync(
    fs.existsSync(publicAssets) ? publicAssets : path.join(ROOT, '..', 'website', 'assets'),
    path.join(OUT, 'assets'),
    { recursive: true },
  );
  console.log('site generated at', OUT);
} finally {
  httpServer.close();
}