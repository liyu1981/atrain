// English UI strings for the web viewer (source of truth for the key set —
// tests/i18n.test.ts asserts zh.json matches this shape exactly). Client-side
// only; bundled into the SPA. Keep keys stable: they are referenced from the
// views via t('ns.key').
export default {
  app: {
    title: 'atrain web viewer — browse agent trajectory archives',
    description:
      'Offline-first, read-only browser for atrain archives published on GitHub. Shards are cached in OPFS and browsed locally.',
    tagline: 'web viewer',
    loading: 'Loading atrain viewer…',
  },
  nav: {
    website: 'Website',
    github: 'GitHub',
    issues: 'Issues',
    license: 'License',
  },
  topbar: {
    hint: 'read-only · offline-first · shards cached in OPFS',
  },
  footer: {
    copyright: '© 2026 atrain contributors · MIT · data stays in your browser',
  },
  notFound: {
    title: 'Not found',
    back: 'Back to the repo picker',
  },
  mobile: {
    title: 'Desktop browser required',
    body: 'Sorry — the atrain web viewer is not available on mobile browsers. The session tables, keyboard search, and the assistant tab are built for a desktop screen; please open the viewer on a desktop or laptop.',
    link: 'atrain website',
  },
  lang: {
    label: 'Language',
  },
};