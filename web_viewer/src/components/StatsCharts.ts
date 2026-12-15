// Chart definitions for the stats view (TanStack Charts).
// Definitions capture the rows directly and their identity is the host update
// boundary, so each one is rebuilt (memoized) when the stats data changes.
import { useMemo } from 'react';
import { barX, barY, defineChart } from '@tanstack/charts';
import { scaleBand } from '@tanstack/charts/scales/band';
import { scaleLinear } from '@tanstack/charts/scales/linear';
import { tooltip } from '@tanstack/charts/tooltip';
import { formatCompact, formatNumber, formatUsd } from '~/utils/format';
import type { Stats } from '~/db/queries';

/** Tooltip rows shared by the bar charts: sessions first, then the extras. */
const tooltipItems = (extra: (point: { datum: Record<string, unknown> }) => string | null) => [
  { channel: 'y' as const, label: 'category' },
  { label: 'sessions', text: (point: { datum: Record<string, unknown> }) => formatNumber(Number(point.datum.sessions ?? 0)) },
  { label: 'detail', text: extra },
  { label: 'cost', text: (point: { datum: Record<string, unknown> }) => formatUsd(Number(point.datum.cost ?? 0)) },
];

export interface SourceRow {
  label: string;
  sessions: number;
  messages: number;
  cost: number;
}

export interface ModelRow {
  label: string;
  sessions: number;
  total_tokens: number;
  cost: number;
}

export interface DayRow {
  label: string;
  sessions: number;
  cost: number;
}

/** Sessions by source (horizontal bars: the labels read better that way). */
export function useSourceStats(stats: Stats | undefined) {
  return useMemo(() => {
    if (!stats || stats.bySource.length === 0) return null;
    const rows: SourceRow[] = stats.bySource.map((r) => ({
      label: r.source_kind,
      sessions: r.sessions,
      messages: r.messages,
      cost: r.cost,
    }));
    const definition = defineChart({
      marks: [barX(rows, { x: 'sessions', y: 'label', inset: 2 })],
      scales: {
        x: { scale: scaleLinear, nice: true, grid: true },
        y: { scale: () => scaleBand<string>().domain(rows.map((r) => r.label)).padding(0.2) },
      },
      tooltip: {
        use: tooltip,
        items: [
          { channel: 'y' },
          { id: 'sessions', label: 'sessions', text: (p) => formatNumber(p.datum.sessions) },
          { id: 'messages', label: 'messages', text: (p) => formatNumber(p.datum.messages) },
          { id: 'cost', label: 'cost', text: (p) => formatUsd(p.datum.cost) },
        ],
      },
    });
    return { rows, definition };
  }, [stats]);
}

/** Sessions by model, busiest first, capped so the axis stays readable. */
export function useModelStats(stats: Stats | undefined, limit = 12) {
  return useMemo(() => {
    if (!stats || stats.byModel.length === 0) return null;
    const rows: ModelRow[] = [...stats.byModel]
      .sort((a, b) => b.sessions - a.sessions)
      .slice(0, limit)
      .map((r) => ({
        label: `${r.model_id ?? 'unknown'}${r.provider ? ` · ${r.provider}` : ''}`,
        sessions: r.sessions,
        total_tokens: r.total_tokens,
        cost: r.cost,
      }));
    const definition = defineChart({
      marks: [barX(rows, { x: 'sessions', y: 'label', inset: 2 })],
      scales: {
        x: { scale: scaleLinear, nice: true, grid: true },
        y: { scale: () => scaleBand<string>().domain(rows.map((r) => r.label)).padding(0.2) },
      },
      tooltip: {
        use: tooltip,
        items: [
          { channel: 'y' },
          { id: 'sessions', label: 'sessions', text: (p) => formatNumber(p.datum.sessions) },
          { id: 'tokens', label: 'tokens', text: (p) => formatCompact(p.datum.total_tokens) },
          { id: 'cost', label: 'cost', text: (p) => formatUsd(p.datum.cost) },
        ],
      },
    });
    return { rows, definition };
  }, [stats, limit]);
}

/** Sessions per day (vertical bars over the calendar order). */
export function useDailyStats(stats: Stats | undefined) {
  return useMemo(() => {
    if (!stats || stats.byDay.length === 0) return null;
    const rows: DayRow[] = stats.byDay.map((r) => ({
      label: r.day,
      sessions: r.sessions,
      cost: r.cost,
    }));
    const definition = defineChart({
      marks: [barY(rows, { x: 'label', y: 'sessions' })],
      scales: {
        x: {
          scale: () => scaleBand<string>().domain(rows.map((r) => r.label)).padding(0.25),
          // Thin out labels once the archive spans many days.
          tickRotate: rows.length > 14 ? -45 : 0,
        },
        y: { scale: scaleLinear, nice: true, grid: true },
      },
      tooltip: {
        use: tooltip,
        items: [
          { channel: 'x' },
          { id: 'sessions', label: 'sessions', text: (p) => formatNumber(p.datum.sessions) },
          { id: 'cost', label: 'cost', text: (p) => formatUsd(p.datum.cost) },
        ],
      },
    });
    return { rows, definition };
  }, [stats]);
}