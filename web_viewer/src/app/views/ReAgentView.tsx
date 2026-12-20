import { useEffect, useState } from 'react';
import { ReAgent } from '@liyu1981/reagent';
import { ASSISTANT_SYSTEM_PROMPT } from '~/app/assistantPrompt';
import { createAssistantMarkdown } from '~/app/views/assistantMarkdown';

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
 * browser); ReAgent fills its parent, so the container supplies the height.
 */
export default function ReAgentView() {
  const theme = useResolvedTheme();
  return (
    <div className="h-[70vh] min-h-[420px]">
      <ReAgent
        theme={theme}
        renderMarkdown={createAssistantMarkdown()}
        messages={{ 'agent.systemPrompt': ASSISTANT_SYSTEM_PROMPT }}
        storagePrefix="atrain-web-viewer"
      />
    </div>
  );
}