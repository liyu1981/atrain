// Media index ingestion + on-demand blob extraction against the real archive.
import { describe, expect, it } from 'vitest';
import fs from 'node:fs';
import path from 'node:path';
import { read_media_blob } from '../src/wasm/atrain';
import { getMediaEntry } from '../src/db/queries';
import { ingestMediaIndex } from '../src/sync/sync';
import { parseJsonl, type MediaIndexEntry } from '../src/hosts';
import { initWasmForTests, REPO_ROOT, newTestDb } from './helpers';

const MEDIA_INDEX = path.join(REPO_ROOT, 'atrain/media/media.index.jsonl');
const hasMedia = fs.existsSync(MEDIA_INDEX);

function realIndex(): MediaIndexEntry[] {
  return parseJsonl<MediaIndexEntry>(fs.readFileSync(MEDIA_INDEX, 'utf8'));
}

describe.skipIf(!hasMedia)('media index ingestion + blob extraction', () => {
  it('ingests the real archive media index into the query DB', async () => {
    const db = await newTestDb();
    const entries = realIndex();
    expect(entries.length).toBeGreaterThan(0);
    const count = await ingestMediaIndex(db, entries);
    expect(count).toBe(entries.length);

    const first = entries[0];
    const row = await getMediaEntry(db, first.id);
    expect(row).toMatchObject({
      id: first.id,
      media_type: first.media_type,
      raw_size: first.raw_size,
      pack: first.pack,
      offset: first.offset,
      length: first.length,
    });
    expect(await getMediaEntry(db, 'no-such-id')).toBeNull();

    // Re-ingesting replaces the table (idempotent refresh).
    await ingestMediaIndex(db, []);
    expect(await getMediaEntry(db, first.id)).toBeNull();
    await db.close();
  });

  it('extracts a real blob from a real pack via wasm', async () => {
    await initWasmForTests();
    const entries = realIndex();
    const entry = entries[0];
    const pack = fs.readFileSync(path.join(REPO_ROOT, entry.pack));
    const bytes = read_media_blob(pack, BigInt(entry.offset), BigInt(entry.length), entry.id);
    expect(bytes.byteLength).toBe(entry.raw_size);
    if (entry.media_type === 'image/png') {
      // PNG magic: 89 50 4E 47 0D 0A 1A 0A
      expect([...bytes.slice(0, 8)]).toEqual([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
    }
    // A wrong expected id must fail blake3 verification.
    expect(() => read_media_blob(pack, BigInt(entry.offset), BigInt(entry.length), 'f'.repeat(64))).toThrow();
  });
});
