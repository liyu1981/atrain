import { createFileRoute } from '@tanstack/react-router';
import { DocsLayout } from '~/chrome';
import { PAGES } from '~/manifest.generated';
import { PAGES_RAW } from '~/pages.generated';

/** Fragment/manifest keys are page stems ("cli-reference"); the URL keeps the
 *  historical ".html" suffix so every existing link and llms.txt entry works. */
function stemOf(slug: string): string {
  return slug.replace(/\.html$/, '');
}

export const Route = createFileRoute('/docs/$slug')({
  head: ({ params }) => {
    const meta = PAGES[stemOf(params.slug)];
    if (!meta) return { meta: [{ title: 'atrain' }] };
    return {
      meta: [
        { title: meta.title },
        { name: 'description', content: meta.description },
        { property: 'og:title', content: meta.ogTitle },
        { property: 'og:description', content: meta.ogDescription },
        { property: 'og:url', content: meta.ogUrl },
      ],
      links: [{ rel: 'canonical', href: meta.canonical }],
    };
  },
  component: DocPage,
});

function DocPage() {
  const { slug } = Route.useParams();
  const html = PAGES_RAW[stemOf(slug)] ?? '';
  return (
    <DocsLayout current={slug}>
      <div dangerouslySetInnerHTML={{ __html: html }} />
    </DocsLayout>
  );
}