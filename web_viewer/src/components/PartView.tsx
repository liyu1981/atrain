import { useState } from 'react';
import { highlightText } from '~/components/Highlight';
import { formatDuration, safeJsonParse } from '~/utils/format';
import { useTranslation } from 'react-i18next';

export interface PartData {
  id: string;
  seq: number;
  kind: string;
  text: string | null;
  media_id: string | null;
  tool_call_id: string | null;
  tool_name: string | null;
  tool_args_json: string | null;
  is_error: number | null;
  duration_ms: number | null;
  metadata_json: string | null;
}

/** Part-kind badge labels live in the i18n catalog (parts.kind*). */
const KIND_KEY: Record<string, string> = {
  text: 'parts.kindText',
  thinking: 'parts.kindThinking',
  tool_call: 'parts.kindToolCall',
  tool_result: 'parts.kindToolResult',
  image: 'parts.kindImage',
  other: 'parts.kindOther',
};

export function PartView({
  part,
  onOpenMedia,
  highlight = '',
}: {
  part: PartData;
  /** When set, the media chip opens the blob in a lightbox. */
  onOpenMedia?: (mediaId: string) => void;
  /** Case-insensitive find box: matching substrings get <mark>. */
  highlight?: string;
}) {
  const { t } = useTranslation();
  const isSystemPrompt = part.id.endsWith(':system-prompt');
  const [open, setOpen] = useState(part.kind === 'text' && !isSystemPrompt);
  const label = isSystemPrompt
    ? t('parts.systemPrompt')
    : (KIND_KEY[part.kind] ? t(KIND_KEY[part.kind]) : part.kind);
  const text = part.text ?? '';
  const args = part.tool_args_json ? safeJsonParse(part.tool_args_json) : null;

  return (
    <div
      data-part-kind={part.kind}
      className="rounded-r-xl bg-black/[0.03] p-2 pl-3 dark:bg-white/[0.04]"
    >
      <button
        type="button"
        onClick={() => setOpen((v) => !v)}
        aria-expanded={open}
        className="flex w-full flex-wrap items-center gap-2 text-left text-xs"
      >
        <span className="atrain-muted" aria-hidden>
          {open ? '▾' : '▸'}
        </span>
        <span className="atrain-mono font-medium uppercase tracking-wide">{label}</span>
        {part.tool_name ? (
          <span className="atrain-mono rounded bg-sky-500/15 px-1.5 py-0.5 text-sky-700 dark:text-sky-300">
            {part.tool_name}
          </span>
        ) : null}
        {part.is_error ? (
          <span className="rounded bg-red-500/15 px-1.5 py-0.5 text-red-600 dark:text-red-300">
            {t('parts.error')}
          </span>
        ) : null}
        {part.duration_ms != null ? (
          <span className="atrain-muted atrain-mono">{formatDuration(0, part.duration_ms)}</span>
        ) : null}
        {part.media_id ? (
          onOpenMedia ? (
            <span
              role="button"
              tabIndex={0}
              title={t('parts.loadMedia')}
              onClick={(e) => {
                e.stopPropagation();
                onOpenMedia(part.media_id!);
              }}
              onKeyDown={(e) => {
                if (e.key === 'Enter' || e.key === ' ') {
                  e.preventDefault();
                  e.stopPropagation();
                  onOpenMedia(part.media_id!);
                }
              }}
              className="atrain-mono cursor-pointer rounded bg-sky-500/15 px-1.5 py-0.5 text-sky-700 hover:bg-sky-500/30 dark:text-sky-300"
            >
              🖼 {t('parts.media')} {part.media_id.slice(0, 12)}…
            </span>
          ) : (
            <span className="atrain-muted atrain-mono">{t('parts.media')} {part.media_id.slice(0, 12)}…</span>
          )
        ) : null}
        {!open && text ? (
          <span className="atrain-muted truncate">{text.replace(/\s+/g, ' ').slice(0, 110)}</span>
        ) : null}
      </button>
      {open ? (
        <div className="mt-2 space-y-2 text-sm">
          {args != null ? (
            <pre className="atrain-mono max-h-80 overflow-auto rounded-lg bg-black/[0.05] p-2 text-xs whitespace-pre-wrap dark:bg-white/[0.05]">
              {highlightText(typeof args === 'string' ? args : JSON.stringify(args, null, 2), highlight)}
            </pre>
          ) : null}
          {text ? (
            <pre className="whitespace-pre-wrap break-words font-sans text-[13px] leading-relaxed">
              {highlightText(text, highlight)}
            </pre>
          ) : null}
          {!text && args == null && part.kind === 'text' ? (
            <p className="atrain-muted text-xs">
              {t('parts.oversized')}
            </p>
          ) : null}
          {part.metadata_json ? (
            <details className="text-xs">
              <summary className="atrain-muted cursor-pointer">{t('parts.metadata')}</summary>
              <pre className="atrain-mono mt-1 overflow-auto whitespace-pre-wrap">
                {JSON.stringify(safeJsonParse(part.metadata_json), null, 2)}
              </pre>
            </details>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
