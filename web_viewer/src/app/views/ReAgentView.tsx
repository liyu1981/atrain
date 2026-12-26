import { useEffect, useState } from 'react';
import { ReAgent } from '@liyu1981/reagent';
import { ASSISTANT_SYSTEM_PROMPT } from '~/app/assistantPrompt';
import { createAssistantMarkdown } from '~/app/views/assistantMarkdown';
import { assistantIdFor, assistantPrefix } from '~/storage/assistantStore';
import type { RepoRef } from '~/hosts/types';
import { useTranslation } from 'react-i18next';

/** The resolved viewer theme, following `data-theme` on <html> live. */
function useResolvedTheme(): 'light' | 'dark' {
  const [theme, setTheme] = useState<'light' | 'dark'>(
    () => (typeof document !== 'undefined' && document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light'),
  );
  useEffect(() => {
    const sync = () => setTheme(document.documentElement.dataset.theme === 'dark' ? 'dark' : 'light');
    const obs = new MutationObserver(sync);
    obs.observe(document.documentElement, { attributes: true, attributeFilter: ['data-theme'] });
    sync();
    return () => obs.disconnect();
  }, []);
  return theme;
}

/**
 * The last tab: an in-browser ReAgent chat, hosted inside the viewer. The
 * agent loop runs entirely client-side (keys/conversations stay in the
 * browser), so ReAgent fills its parent and the container supplies the height.
 *
 * Conversations are namespaced per repo (`assistantStore`): one stable id per
 * repo address, generated on first use and stored in OPFS, so each cached repo
 * keeps its own history and Updates (new shas) never reset the conversation.
 */
export default function ReAgentView({ repo }: { repo: RepoRef | null }) {
  const { t } = useTranslation();
  const theme = useResolvedTheme();
  const [prefix, setPrefix] = useState<string | null>(null);

  useEffect(() => {
    if (!repo) return;
    let cancelled = false;
    void assistantIdFor(repo.host, repo.owner, repo.repo).then((id) => {
      if (!cancelled) setPrefix(assistantPrefix(id));
    });
    return () => {
      cancelled = true;
    };
  }, [repo]);

  if (!prefix) {
    return (
      <div className="atrain-muted flex h-full items-center justify-center p-6 text-sm">
        {t('assistant.preparing')}
      </div>
    );
  }

  return (
    <div className="h-[70vh] min-h-[420px]">
      <ReAgent
        theme={theme}
        renderMarkdown={createAssistantMarkdown()}
        messages={{ 'agent.systemPrompt': ASSISTANT_SYSTEM_PROMPT }}
        storagePrefix={prefix}
      />
    </div>
  );
}