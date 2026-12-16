import { createFileRoute } from '@tanstack/react-router';
import { HomeLayout } from '~/chrome';
import { PAGES } from '~/manifest.generated';
import { PAGES_RAW } from '~/pages.generated';

const meta = PAGES.index;

export const Route = createFileRoute('/')({
  head: () => ({
    meta: [
      { title: meta.title },
      { name: 'description', content: meta.description },
      { property: 'og:type', content: 'website' },
      { property: 'og:title', content: meta.ogTitle },
      { property: 'og:description', content: meta.ogDescription },
      { property: 'og:url', content: meta.ogUrl },
    ],
    links: [{ rel: 'canonical', href: meta.canonical }],
  }),
  component: HomePage,
});

function HomePage() {
  return (
    <HomeLayout>
      <div dangerouslySetInnerHTML={{ __html: PAGES_RAW.index }} />
    </HomeLayout>
  );
}