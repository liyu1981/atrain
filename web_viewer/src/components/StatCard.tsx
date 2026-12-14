import type { ReactNode } from 'react';

export function StatCard({
  label,
  value,
  hint,
}: {
  label: string;
  value: ReactNode;
  hint?: ReactNode;
}) {
  return (
    <div
      className="atrain-glass rounded-2xl border p-3"
      style={{ borderColor: 'var(--atrain-border)' }}
    >
      <div className="atrain-muted text-[11px] font-medium uppercase tracking-wider">{label}</div>
      <div className="atrain-mono mt-1 text-xl font-semibold">{value}</div>
      {hint ? <div className="atrain-muted mt-1 text-xs">{hint}</div> : null}
    </div>
  );
}

export function BarRow({
  label,
  value,
  max,
  right,
}: {
  label: ReactNode;
  value: number;
  max: number;
  right?: ReactNode;
}) {
  const pct = max > 0 ? Math.max(1, Math.round((value / max) * 100)) : 0;
  return (
    <div className="grid grid-cols-[minmax(0,1fr)_auto] items-center gap-2 text-sm">
      <div className="min-w-0">
        <div className="mb-1 flex items-center justify-between gap-2">
          <span className="truncate">{label}</span>
          <span className="atrain-muted atrain-mono text-xs">{right}</span>
        </div>
        <div className="h-2 overflow-hidden rounded-full bg-black/10 dark:bg-white/10">
          <div
            className="h-full rounded-full bg-emerald-500/80"
            style={{ width: `${pct}%` }}
          />
        </div>
      </div>
    </div>
  );
}
