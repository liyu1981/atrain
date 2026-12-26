import type { ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Panel, Spinner } from './Glass';

export function LoadingPanel({ label }: { label?: string }) {
  const { t } = useTranslation();
  return (
    <Panel className="flex items-center gap-3">
      <Spinner />
      <span>{label ?? t('common.loading')}</span>
    </Panel>
  );
}

export function ErrorPanel({
  title,
  error,
  children,
}: {
  title?: string;
  error: unknown;
  children?: ReactNode;
}) {
  const { t } = useTranslation();
  const message = error instanceof Error ? error.message : String(error);
  return (
    <Panel className="border-red-400/40">
      <h2 className="text-base font-semibold">{title ?? t('common.somethingWrong')}</h2>
      <p className="mt-2 break-words text-sm">{message}</p>
      {children ? <div className="mt-3">{children}</div> : null}
    </Panel>
  );
}