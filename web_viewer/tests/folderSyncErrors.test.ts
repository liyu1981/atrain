import { describe, expect, it } from 'vitest';
import { mapFolderSyncError } from '../src/sync/syncLocal';

describe('mapFolderSyncError (phase 4)', () => {
  it('turns a revoked permission into re-pick guidance', () => {
    const err = mapFolderSyncError(new DOMException('denied', 'NotAllowedError')) as Error;
    expect(err).toBeInstanceOf(Error);
    expect(err.message).toMatch(/re-pick it from the home page/);
    const security = mapFolderSyncError(new DOMException('x', 'SecurityError')) as Error;
    expect(security.message).toMatch(/re-pick/);
  });

  it('turns a full OPFS into evict guidance', () => {
    const err = mapFolderSyncError(new DOMException('full', 'QuotaExceededError')) as Error;
    expect(err.message).toMatch(/OPFS\) is full/);
    expect(err.message).toMatch(/evict a cached repo/);
  });

  it('passes anything else through untouched', () => {
    const other = new Error('boom');
    expect(mapFolderSyncError(other)).toBe(other);
    const notFound = new DOMException('gone', 'NotFoundError');
    expect(mapFolderSyncError(notFound)).toBe(notFound);
  });
});