import { describe, expect, it } from 'vitest';
import { assistantIdFor, assistantPrefix } from '../src/storage/assistantStore';

// Node has no OPFS, so assistantIdFor exercises the deterministic fallback:
// stable per address, distinct per repo, and never containing separators that
// would break the IndexedDB/database naming.
describe('assistantStore', () => {
  it('returns a stable fallback id without OPFS', async () => {
    const a = await assistantIdFor('github.com', 'o', 'r');
    const b = await assistantIdFor('github.com', 'o', 'r');
    expect(a).toBe(b);
    expect(a).toMatch(/^[0-9a-f]{8}$/);
    const other = await assistantIdFor('github.com', 'o', 'r2');
    expect(other).not.toBe(a);
  });

  it('namespaces the ReAgent prefix under the viewer namespace', () => {
    expect(assistantPrefix('abc123')).toBe('atrain-web-viewer-abc123');
  });
});