// Shared page chrome: topbar, footer, docs sidebar and TOC. The markup lives
// once (extracted by tools/migrate.py into partials/ with {{ROOT}} tokens for
// directory depth) instead of being duplicated on every hand-written page.
import type { ReactNode } from 'react';
import footerInner from './partials/footer-inner.html?raw';
import topbarInner from './partials/topbar-inner.html?raw';
import nav from './nav.json';

export function Topbar() {
  return (
    <header className="topbar" dangerouslySetInnerHTML={{ __html: topbarInner }} />
  );
}

export function Footer() {
  return <footer className="site-footer" dangerouslySetInnerHTML={{ __html: footerInner }} />;
}

export function DocsSidebar({ current }: { current: string }) {
  return (
    <aside className="docs-sidebar" id="docs-sidebar" aria-label="Documentation navigation">
      <div className="sidebar-inner">
        {nav.map((sec) => (
          <div className="sidebar-section" key={sec.heading}>
            <p className="sidebar-heading">{sec.heading}</p>
            <ul>
              {sec.links.map((l) => (
                <li key={l.slug}>
                  <a
                    href={`/atrain/docs/${l.slug}`}
                    className={l.slug === current ? 'active' : undefined}
                    aria-current={l.slug === current ? 'page' : undefined}
                  >
                    {l.label}
                  </a>
                </li>
              ))}
            </ul>
          </div>
        ))}
      </div>
    </aside>
  );
}

/** Empty shell; assets/app.js fills the list from the page headings at runtime. */
export function DocsToc() {
  return (
    <aside className="docs-toc" aria-label="On this page">
      <div className="toc-inner">
        <p className="toc-title">On this page</p>
        <ul className="toc-list" />
      </div>
    </aside>
  );
}

export function HomeLayout({ children }: { children: ReactNode }) {
  return (
    <>
      <Topbar />
      <main id="main">{children}</main>
      <Footer />
    </>
  );
}

export function DocsLayout({
  current,
  children,
}: {
  current: string;
  children: ReactNode;
}) {
  return (
    <>
      <Topbar />
      <div className="sidebar-overlay" id="sidebar-overlay" hidden />
      <div className="docs-shell">
        <DocsSidebar current={current} />
        <main className="docs-main" id="main">
          {children}
        </main>
        <DocsToc />
      </div>
      <Footer />
    </>
  );
}