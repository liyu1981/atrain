import { ReAgent } from '@liyu1981/reagent';

/**
 * The last tab: an in-browser ReAgent chat, hosted inside the viewer. The
 * agent loop runs entirely client-side (keys/conversations stay in the
 * browser); ReAgent fills its parent, so the container supplies the height.
 */
export default function ReAgentView() {
  return (
    <div className="h-[70vh] min-h-[420px]">
      <ReAgent storagePrefix="atrain-web-viewer" />
    </div>
  );
}