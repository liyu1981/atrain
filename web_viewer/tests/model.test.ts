import { describe, expect, it } from 'vitest';
import { normalizeModelFields, parseModel } from '../src/utils/model';

describe('model normalization', () => {
  it('parses opencode JSON and legacy provider/id forms', () => {
    expect(
      parseModel('{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}'),
    ).toEqual(['opencode-go', 'mimo-v2.5']);
    expect(parseModel('{"id":"stealth/ox-alpha","providerID":"openrouter"}')).toEqual([
      'openrouter',
      'stealth/ox-alpha',
    ]);
    expect(parseModel('opencode/example-model')).toEqual(['opencode', 'example-model']);
    expect(parseModel('bare-model')).toEqual([null, 'bare-model']);
    expect(parseModel('')).toEqual([null, null]);
  });

  it('normalizes raw JSON and split legacy pairs', () => {
    expect(
      normalizeModelFields(
        null,
        '{"id":"mimo-v2.5","providerID":"opencode-go","variant":"default"}',
      ),
    ).toEqual(['opencode-go', 'mimo-v2.5']);
    expect(
      normalizeModelFields(
        '{"id":"stealth',
        'ox-alpha","providerID":"openrouter","variant":"default"}',
      ),
    ).toEqual(['openrouter', 'stealth/ox-alpha']);
    expect(normalizeModelFields('openrouter', 'xiaomi/mimo-v2.5')).toEqual([
      'openrouter',
      'xiaomi/mimo-v2.5',
    ]);
    expect(normalizeModelFields('  ', '  ')).toEqual([null, null]);
  });
});
