// Full-screen image lightbox for media refs in session parts. Loads the blob
// on demand: OPFS-cached pack → forge download (with progress) → wasm
// extract + blake3 verify. Closes on Escape, backdrop click, or the ✕ button.
import { useEffect, useState } from 'react';
import { useArchiveContext } from '~/app/context';
import { loadMediaBlob, MediaUnavailableError, type MediaProgress } from '~/media/media';
import { formatBytes } from '~/utils/format';
import { useTranslation } from 'react-i18next';
import type { TFunction } from 'i18next';

interface LoadState {
  status: 'loading' | 'ready' | 'error';
  /** Object URL for the loaded image (ready only). */
  url?: string;
  mediaType?: string;
  rawSize?: number;
  /** Last progress report (loading only). */
  progress?: MediaProgress;
  error?: string;
}

function progressLabel(p: MediaProgress | undefined, t: TFunction): string {
  if (!p) return t('lightbox.resolving');
  if (p.phase === 'extract') return t('lightbox.extracting');
  const name = p.pack?.split('/').pop() ?? t('lightbox.mediaPack');
  if (p.total && p.total > 0) {
    const pct = Math.min(100, Math.round((p.received! / p.total) * 100));
    return t('lightbox.downloading', {
      name,
      done: formatBytes(p.received),
      total: formatBytes(p.total),
      pct,
    });
  }
  return t('lightbox.downloadingNoTotal', { name, done: formatBytes(p.received ?? 0) });
}

export function Lightbox({ mediaId, onClose }: { mediaId: string; onClose: () => void }) {
  const { t } = useTranslation();
  const { archive } = useArchiveContext();
  const [state, setState] = useState<LoadState>({ status: 'loading' });

  useEffect(() => {
    let cancelled = false;
    let url: string | null = null;
    setState({ status: 'loading' });
    const controller = new AbortController();
    loadMediaBlob(archive.db, archive.store, archive, mediaId, {
      signal: controller.signal,
      onProgress: (progress) => {
        if (!cancelled) setState((s) => ({ ...s, progress }));
      },
    })
      .then(({ bytes, mediaType }) => {
        if (cancelled) return;
        url = URL.createObjectURL(new Blob([bytes.slice()], { type: mediaType }));
        setState({ status: 'ready', url, mediaType, rawSize: bytes.byteLength });
      })
      .catch((err: unknown) => {
        if (cancelled) return;
        if (controller.signal.aborted) return;
        const message =
          err instanceof MediaUnavailableError
            ? err.message
            : t('lightbox.loadFailed', {
                id: mediaId.slice(0, 12),
                error: err instanceof Error ? err.message : String(err),
              });
        setState({ status: 'error', error: message });
      });
    return () => {
      cancelled = true;
      controller.abort();
      if (url) URL.revokeObjectURL(url);
    };
  }, [archive, mediaId]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') onClose();
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t('lightbox.viewerAria')}
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/80 p-4"
      onClick={onClose}
    >
      <div
        className="flex max-h-full max-w-5xl flex-col items-center gap-2"
        onClick={(e) => e.stopPropagation()}
      >
        <div className="flex w-full items-center justify-between gap-2 text-xs text-white/80">
          <span className="atrain-mono truncate">{t('lightbox.mediaId', { id: mediaId.slice(0, 12) })}</span>
          <button
            type="button"
            onClick={onClose}
            aria-label={t('viewer.close')}
            className="rounded bg-white/10 px-2 py-1 hover:bg-white/20"
          >
            {t('lightbox.close')}
          </button>
        </div>
        {state.status === 'ready' && state.url ? (
          <>
            <img
              src={state.url}
              alt={t('lightbox.imageAlt', { id: mediaId })}
              className="max-h-[80vh] max-w-full rounded-lg bg-white object-contain"
            />
            <p className="text-xs text-white/60">
              {state.mediaType} · {formatBytes(state.rawSize)}
            </p>
          </>
        ) : state.status === 'error' ? (
          <div className="max-w-md rounded-xl bg-black/60 p-4 text-center text-sm text-white/90">
            <p className="font-medium">{t('lightbox.unavailable')}</p>
            <p className="atrain-muted mt-1 text-xs">{state.error}</p>
          </div>
        ) : (
          <div className="rounded-xl bg-black/60 px-6 py-4 text-center text-sm text-white/90">
            <p>{progressLabel(state.progress, t)}</p>
            {state.progress?.phase === 'download' && state.progress.total ? (
              <div className="mt-2 h-1.5 w-64 overflow-hidden rounded bg-white/10">
                <div
                  className="h-full bg-sky-400 transition-[width]"
                  style={{
                    width: `${Math.min(100, ((state.progress.received ?? 0) / state.progress.total) * 100)}%`,
                  }}
                />
              </div>
            ) : null}
          </div>
        )}
      </div>
    </div>
  );
}
