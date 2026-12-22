// Model field normalization shared by archive catalog readers and the links
// graph. Mirrors `atrain-core::model::normalize_model_fields` so legacy
// opencode shards/catalogs (raw JSON in `model_id`, or split across
// `model_provider`/`model_id`) display the same as newly mapped archives.

type ModelFields = [string | null, string | null];

function clean(value: string | null | undefined): string | null {
  if (typeof value !== 'string') return null;
  const trimmed = value.trim();
  return trimmed ? trimmed : null;
}

function parseJsonModel(raw: string): ModelFields | null {
  let value: unknown;
  try {
    value = JSON.parse(raw.trim());
  } catch {
    return null;
  }
  if (!value || typeof value !== 'object' || Array.isArray(value)) return null;
  const obj = value as Record<string, unknown>;
  const pick = (...keys: string[]): string | null => {
    for (const key of keys) {
      const v = clean(obj[key] as string | undefined);
      if (v) return v;
    }
    return null;
  };
  const provider = pick('providerID', 'providerId', 'provider');
  const id = pick('id', 'modelID', 'modelId', 'model');
  if (provider !== null || id !== null) return [provider, id];
  return null;
}

/** Parse a raw opencode model field into `(provider, model id)`. */
export function parseModel(raw: string): ModelFields {
  const trimmed = raw.trim();
  if (!trimmed) return [null, null];
  const json = parseJsonModel(trimmed);
  if (json) return json;
  const slash = trimmed.indexOf('/');
  if (slash > 0 && slash < trimmed.length - 1) {
    return [trimmed.slice(0, slash), trimmed.slice(slash + 1)];
  }
  return [null, trimmed];
}

/** Normalize a stored `(model_provider, model_id)` pair for display. */
export function normalizeModelFields(
  provider: string | null | undefined,
  modelId: string | null | undefined,
): ModelFields {
  const p = clean(provider);
  const id = clean(modelId);
  if (p && p.startsWith('{')) {
    if (id) {
      const joined = parseJsonModel(`${p}/${id}`);
      if (joined) return joined;
    }
    const alone = parseJsonModel(p);
    if (alone) return alone;
  }
  if (id) {
    const parsed = parseJsonModel(id);
    if (parsed) return parsed;
  }
  return [p, id];
}
