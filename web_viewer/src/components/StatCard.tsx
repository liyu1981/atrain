import type { ReactNode } from 'react';
import { Glass } from '~/components/Glass';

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
    // Same liquid-glass surface as the chart cards (Panel), just more compact.
    <Glass className="atrain-glass atrain-panel p-3">
      <div className="atrain-muted text-[11px] font-medium uppercase tracking-wider">{label}</div>
      <div className="atrain-mono mt-1 text-xl font-semibold">{value}</div>
      {hint ? <div className="atrain-muted mt-1 text-xs">{hint}</div> : null}
    </Glass>
  );
}
