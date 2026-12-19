// Multi-select companion to Picker: the same glass trigger + type-to-filter
// dropdown, but rows toggle on/off (custom check glyph — no native controls)
// and the dropdown stays open while picking. The trigger summarises the
// selection ("N selected") so long labels can never escape its box.
import { useEffect, useMemo, useRef, useState } from 'react';
import { filterPickerItems, type PickerItem } from './Picker';

export interface MultiPickerItem extends PickerItem {
  /** Optional leading colour dot (e.g. the committer's lane colour). */
  color?: string;
  /** Optional trailing count (e.g. sessions per committer). */
  count?: number;
}

interface MultiPickerProps {
  items: MultiPickerItem[];
  /** Currently selected values. */
  values: Set<string>;
  onValuesChange: (next: Set<string>) => void;
  'aria-label': string;
  /** Label shown when nothing is selected. */
  placeholder?: string;
  /** Noun for the trigger summary ("1 committer selected"). */
  noun?: string;
  className?: string;
}

export function MultiPicker({
  items,
  values,
  onValuesChange,
  placeholder = '…',
  noun = 'item',
  className,
  ...aria
}: MultiPickerProps) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const filtered = useMemo(() => filterPickerItems(items, query), [items, query]);

  // Close on outside pointerdown and on Escape, same as Picker.
  useEffect(() => {
    if (!open) return;
    const onDown = (e: PointerEvent) => {
      if (!rootRef.current?.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false);
    };
    document.addEventListener('pointerdown', onDown);
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('pointerdown', onDown);
      document.removeEventListener('keydown', onKey);
    };
  }, [open]);

  // Opening focuses the filter input; the query resets each time.
  useEffect(() => {
    if (open) {
      setQuery('');
      setActive(0);
      // Focus after paint so the listbox has laid out.
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [open]);

  // Keep the active row in view while arrowing through a long list.
  useEffect(() => {
    if (!open) return;
    listRef.current
      ?.querySelector(`[data-idx="${active}"]`)
      ?.scrollIntoView({ block: 'nearest' });
  }, [active, open]);

  const toggle = (item: MultiPickerItem) => {
    const next = new Set(values);
    if (next.has(item.value)) next.delete(item.value);
    else next.add(item.value);
    onValuesChange(next);
  };

  // Arrows/Enter inside the filter input walk + toggle the filtered list.
  const onInputKey = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive((a) => Math.min(filtered.length - 1, a + 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((a) => Math.max(0, a - 1));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const item = filtered[active];
      if (item) toggle(item);
    } else if (e.key === 'Escape') {
      e.preventDefault();
      setOpen(false);
    }
  };

  // The closed trigger behaves like a button: open on click/Enter/Space/arrows.
  const onTriggerKey = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown' || e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      setOpen(true);
    }
  };

  return (
    <div ref={rootRef} className={`relative ${className ?? ''}`}>
      <button
        type="button"
        aria-haspopup="listbox"
        aria-expanded={open}
        {...aria}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={onTriggerKey}
        className="atrain-picker-trigger lg-glass lg-select flex h-full w-full min-w-0 max-w-full items-center gap-1 overflow-hidden rounded-full text-left outline-none focus-visible:ring-2 focus-visible:ring-emerald-400/70"
        data-size="md"
      >
        {/* pr-8 reserves the chevron's absolute slot (glisse pins it at
            right: 12px) so the summary ellipsizes before it. */}
        <span className="atrain-mono min-w-0 max-w-full flex-1 truncate pl-3 pr-8 text-xs">
          {values.size === 0
            ? placeholder
            : `${values.size} ${noun}${values.size === 1 ? '' : 's'} selected`}
        </span>
        <svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" aria-hidden>
          <path d="m5 6.5 3-3 3 3M5 9.5l3 3 3-3" />
        </svg>
      </button>
      {open ? (
        <div
          className="absolute z-50 mt-1 flex w-full min-w-max max-w-[420px] flex-col rounded-xl border shadow-lg"
          style={{
            borderColor: 'var(--atrain-border)',
            background: 'var(--atrain-surface)',
          }}
        >
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value);
              setActive(0);
            }}
            onKeyDown={onInputKey}
            placeholder="Type to filter…"
            aria-label={`${aria['aria-label']} — type to filter`}
            className="mx-1 mt-1 rounded-lg border px-2 py-1 text-xs outline-none"
            style={{
              borderColor: 'var(--atrain-border)',
              background: 'transparent',
            }}
          />
          <div
            ref={listRef}
            role="listbox"
            aria-multiselectable="true"
            className="max-h-56 overflow-auto p-1"
          >
            {filtered.length === 0 ? (
              <p className="atrain-muted px-2 py-1 text-xs">No matches.</p>
            ) : (
              filtered.map((item, i) => {
                const isSelected = values.has(item.value);
                return (
                  <button
                    key={item.value}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    data-idx={i}
                    title={item.label}
                    className={`flex w-full items-center gap-2 rounded-lg px-2 py-1 text-left text-xs ${
                      i === active ? 'bg-black/5 dark:bg-white/10' : ''
                    }`}
                    onMouseEnter={() => setActive(i)}
                    onClick={() => toggle(item)}
                  >
                    {/* Custom check glyph — not a native checkbox. */}
                    <span
                      aria-hidden
                      className={`flex h-3.5 w-3.5 shrink-0 items-center justify-center rounded border ${
                        isSelected
                          ? 'border-emerald-500 bg-emerald-500/20 text-emerald-600 dark:text-emerald-300'
                          : ''
                      }`}
                      style={isSelected ? undefined : { borderColor: 'var(--atrain-border)' }}
                    >
                      {isSelected ? (
                        <svg
                          viewBox="0 0 16 16"
                          width="10"
                          height="10"
                          fill="none"
                          stroke="currentColor"
                          strokeWidth="2.5"
                          strokeLinecap="round"
                          strokeLinejoin="round"
                        >
                          <path d="m3 8.5 3.5 3.5L13 4.5" />
                        </svg>
                      ) : null}
                    </span>
                    {item.color ? (
                      <span
                        aria-hidden
                        className="h-2.5 w-2.5 shrink-0 rounded-full"
                        style={{ background: item.color }}
                      />
                    ) : null}
                    <span className={`min-w-0 flex-1 truncate ${isSelected ? 'font-medium' : ''}`}>
                      {item.label}
                    </span>
                    {item.count !== undefined ? (
                      <span className="atrain-muted ml-auto shrink-0">{item.count}</span>
                    ) : null}
                  </button>
                );
              })
            )}
          </div>
        </div>
      ) : null}
    </div>
  );
}