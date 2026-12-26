// A shadcn-style combobox selector: a plain trigger button plus a dropdown
// listbox with a type-to-filter
// input. Unlike the native <select>, the trigger truncates its label inside
// its own box — long values (committer `name <email> (hash7)`, session titles)
// can never render outside the panel — while the dropdown lists every option
// at full width and narrows as the user types.
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';

export interface PickerItem {
  value: string;
  label: string;
}

/** Case-insensitive substring filter shared by the combobox (and tests).
 *  Generic so multi-select variants keep their extended item fields. */
export function filterPickerItems<T extends PickerItem>(items: T[], query: string): T[] {
  const q = query.trim().toLowerCase();
  if (!q) return items;
  return items.filter(
    (i) => i.label.toLowerCase().includes(q) || i.value.toLowerCase().includes(q),
  );
}

interface PickerProps {
  items: PickerItem[];
  value: string;
  onValueChange: (value: string) => void;
  'aria-label': string;
  /** Label shown when `value` matches no item (e.g. the empty string). */
  placeholder?: string;
  className?: string;
}

export function Picker({
  items,
  value,
  onValueChange,
  placeholder = '…',
  className,
  ...aria
}: PickerProps) {
  const { t } = useTranslation();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState('');
  const [active, setActive] = useState(0);
  const rootRef = useRef<HTMLDivElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const selected = items.find((i) => i.value === value);
  const filtered = useMemo(() => filterPickerItems(items, query), [items, query]);

  // Close on outside pointerdown and on Escape, shadcn-style.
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
      setActive(Math.max(0, items.findIndex((i) => i.value === value)));
      // Focus after paint so the listbox has laid out.
      requestAnimationFrame(() => inputRef.current?.focus());
    }
  }, [open, items, value]);

  // Keep the active row in view while arrowing through a long list.
  useEffect(() => {
    if (!open) return;
    listRef.current
      ?.querySelector(`[data-idx="${active}"]`)
      ?.scrollIntoView({ block: 'nearest' });
  }, [active, open]);

  const choose = (item: PickerItem | undefined) => {
    if (!item) return;
    onValueChange(item.value);
    setOpen(false);
  };

  // Arrows/Enter inside the filter input walk the filtered list.
  const onInputKey = (e: React.KeyboardEvent) => {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setActive((a) => Math.min(filtered.length - 1, a + 1));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive((a) => Math.max(0, a - 1));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      choose(filtered[active]);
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
        className="atrain-picker-trigger flex h-full w-full min-w-0 max-w-full items-center gap-1 overflow-hidden rounded-full text-left outline-none focus-visible:ring-2 focus-visible:ring-emerald-400/70"
        data-size="sm"
      >
        {/* pr-8 reserves the chevron's absolute slot so a long selected
            label ellipsizes before it. */}
        <span className="atrain-mono min-w-0 max-w-full flex-1 truncate pl-3 pr-8 text-xs">
          {selected?.label ?? placeholder}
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
            placeholder={t('picker.filterPlaceholder')}
            aria-label={t('picker.filterAria', { label: aria['aria-label'] })}
            className="mx-1 mt-1 rounded-lg border px-2 py-1 text-xs outline-none"
            style={{
              borderColor: 'var(--atrain-border)',
              background: 'transparent',
            }}
          />
          <div ref={listRef} role="listbox" className="max-h-56 overflow-auto p-1">
            {filtered.length === 0 ? (
              <p className="atrain-muted px-2 py-1 text-xs">{t('picker.noMatches')}</p>
            ) : (
              filtered.map((item, i) => {
                const isSelected = item.value === value;
                return (
                  <button
                    key={item.value}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    data-idx={i}
                    title={item.label}
                    className={`block w-full truncate rounded-lg px-2 py-1 text-left text-xs ${
                      isSelected
                        ? 'bg-emerald-500/15 text-emerald-700 dark:text-emerald-300'
                        : i === active
                          ? 'bg-black/5 dark:bg-white/10'
                          : ''
                    }`}
                    onMouseEnter={() => setActive(i)}
                    onClick={() => choose(item)}
                  >
                    {item.label}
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