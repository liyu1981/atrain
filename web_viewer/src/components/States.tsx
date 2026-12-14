import type { ReactNode } from 'react';
import { Panel, Spinner } from './Glass';

export function LoadingPanel({ label = 'Loading…' }: { label?: string }) {
  return (
    <Panel className="flex items-center gap-3">
      <Spinner />
      <span>{label}</span>
    </Panel>
  );
}

export function ErrorPanel({
  title = 'Something went wrong',
  error,
  children,
}: {
  title?: string;
  error: unknown;
  children?: ReactNode;
}) {
  const message = error instanceof Error ? error.message : String(error);
  return (
    <Panel className="border-red-400/40">
      <h2 className="text-base font-semibold">{title}</h2>
      <p className="mt-2 break-words text-sm">{message}</p>
      {children ? <div className="mt-3">{children}</div> : null}
    </Panel>
  );
}

export function EmptyState({ children }: { children: ReactNode }) {
  return <Panel className="atrain-muted text-sm">{children}</Panel>;
}
