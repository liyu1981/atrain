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
