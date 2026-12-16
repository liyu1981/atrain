import { createFileRoute } from '@tanstack/react-router';
import { DocsLayout } from '~/chrome';
import { PAGES } from '~/manifest.generated';
import { PAGES_RAW } from '~/pages.generated';

const meta = PAGES.docs;

export const Route = createFileRoute('/docs/html')({
  head: () => ({
    meta: [
      { title: meta.title },
      { name: 'description', content: meta.description },
      { property: 'og:title', content: meta.ogTitle },
      { property: 'og:description', content: meta.ogDescription },
      { property: 'og:url', content: meta.ogUrl },
    ],
    links: [{ rel: 'canonical', href: meta.canonical }],
  }),
  component: DocsHub,
});

function DocsHub() {
  return (
    <DocsLayout current="">
      <div dangerouslySetInnerHTML={{ __html: PAGES_RAW.docs }} />
    </DocsLayout>
  );
}