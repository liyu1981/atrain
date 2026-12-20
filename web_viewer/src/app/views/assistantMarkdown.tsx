// The assistant's markdown renderer: detects links that point back into the
// viewer (same-origin /r deep links to a session/message) and turns them into
// in-app SPA navigations during processing, while keeping ReAgent's built-in
// behaviour for external links.
import type { MouseEvent, ReactNode } from 'react';
import { useNavigate } from '@tanstack/react-router';
import { createMarkdown } from '@liyu1981/reagent/markdown';
import type { MarkdownComponents } from '@liyu1981/reagent/markdown';

function AtrrainAwareLink({ href, children }: { href?: string; children?: ReactNode }) {
  const navigate = useNavigate();

  const onClick = (e: MouseEvent<HTMLAnchorElement>) => {
    if (!href || e.defaultPrevented) return;
    // Modified clicks / middle clicks keep normal browser behavior.
    if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;

    // Same-origin archive links must stay in the SPA: switch to the sessions
    // tab when they carry a session/message, instead of a full page reload.
    let url: URL;
    try {
      url = new URL(href, window.location.href);
    } catch {
      return;
    }
    if (url.origin !== window.location.origin || !/(^|\/)r$/.test(url.pathname)) return;
    const sp = new URLSearchParams(url.search);
    const session = sp.get('session') ?? undefined;
    const msg = sp.get('msg') ?? undefined;
    if (!session && !msg) return;
    e.preventDefault();
    navigate({
      to: '/r',
      search: (prev) => ({ ...prev, tab: 'sessions' as const, session, msg }),
    });
  };

  // ReAgent built-in default: external links open in a new tab.
  const external = href !== undefined && /^(https?:|mailto:)/i.test(href);
  return (
    <a href={href} onClick={onClick} {...(external ? { target: '_blank', rel: 'noreferrer noopener' } : {})}>
      {children}
    </a>
  );
}

const COMPONENTS: MarkdownComponents = { a: AtrrainAwareLink };

/** The assistant's renderMarkdown: built-in styling + in-app /r deep links. */
export function createAssistantMarkdown() {
  return createMarkdown({ components: COMPONENTS });
}