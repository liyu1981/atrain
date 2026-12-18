// Chart definitions for the stats view (TanStack Charts).
// Definitions capture the rows directly and their identity is the host update
// boundary, so each one is rebuilt (memoized) when the stats data changes.
import { useMemo } from 'react';
import { barY, defineChart } from '@tanstack/charts';
import { scaleBand } from '@tanstack/charts/scales/band';
import { scaleLinear } from '@tanstack/charts/scales/linear';
import { tooltip } from '@tanstack/charts/tooltip';
import { formatCompact, formatNumber, formatUsd } from '~/utils/format';
import type { CommitterStatRow, Stats, ToolUsageRow } from '~/db/queries';
import type { AuthorEntry } from '~/app/authors';

/**
 * Categorical palette: mid-tone and evenly weighted so every entry stays
 * legible on both the light (#f8fafc) and dark (#080c14) page backgrounds.
 * Ordered to avoid two similar hues next to each other.
 */
const PALETTE = [
  '#6366f1', // indigo
  '#14b8a6', // teal
  '#f59e0b', // amber
  '#ec4899', // pink
  '#0ea5e9', // sky
  '#a3e635', // lime
  '#8b5cf6', // violet
  '#f43f5e', // rose
  '#22c55e', // green
  '#eab308', // yellow
] as const;

const swatch = (i: number) => PALETTE[i % PALETTE.length];

export interface SourceRow {
  label: string;
  sessions: number;
  messages: number;
  cost: number;
  swatch: string;
}

export type ModelMetric = 'sessions' | 'messages' | 'cost';
export type CommitterMetric = 'sessions' | 'messages';

export interface ModelRow {
  label: string;
  /** The selected metric's value; what the bar length shows. */
  value: number;
  sessions: number;
  messages: number;
  total_tokens: number;
  cost: number;
  swatch: string;
}

export interface CommitterRow {
  label: string;
  sessions: number;
  messages: number;
  value: number;
  swatch: string;
}

const metricValue = (r: { sessions: number; messages: number; cost: number }, m: ModelMetric) =>
  m === 'sessions' ? r.sessions : m === 'messages' ? r.messages : r.cost;

export interface DayRow {
  label: string;
  /** YYYY-MM, used to tint each day's bar by month. */
  month: string;
  sessions: number;
  messages: number;
  cost: number;
  swatch: string;
}

const BAR_RADIUS = 3;
/**
 * Cap the painted bar width so sparse charts (few categories) keep slim bars
 * instead of stretching fat ones across the band.
 */
const BAR_MAX_THICKNESS = 28;

/** Sessions by source (vertical bars). */
export function useSourceStats(stats: Stats | undefined) {
  return useMemo(() => {
    if (!stats || stats.bySource.length === 0) return null;
    const rows: SourceRow[] = stats.bySource.map((r, i) => ({
      label: r.source_kind,
      sessions: r.sessions,
      messages: r.messages,
      cost: r.cost,
      swatch: swatch(i),
    }));
    const definition = defineChart({
      marks: [
        barY(rows, {
          x: 'label',
          y: 'sessions',
          radius: BAR_RADIUS,
          fill: (d) => d.swatch,
          maxThickness: BAR_MAX_THICKNESS,
        }),
      ],
      scales: {
        x: { scale: () => scaleBand<string>().domain(rows.map((r) => r.label)).padding(0.25) },
        y: { scale: scaleLinear, nice: true, grid: true },
      },
      tooltip: {
        use: tooltip,
        items: [
          { channel: 'x' },
          { id: 'sessions', label: 'sessions', text: (p) => formatNumber(p.datum.sessions) },
          { id: 'messages', label: 'messages', text: (p) => formatNumber(p.datum.messages) },
          { id: 'cost', label: 'cost', text: (p) => formatUsd(p.datum.cost) },
        ],
      },
    });
    return { rows, definition };
  }, [stats]);
}

/**
 * By model, biggest first for the selected metric (sessions, messages or
 * cost), capped so the chart stays readable.
 */
export function useModelStats(
  stats: Stats | undefined,
  metric: ModelMetric = 'sessions',
  limit = 10,
) {
  return useMemo(() => {
    if (!stats || stats.byModel.length === 0) return null;
    const rows: ModelRow[] = [...stats.byModel]
      .sort((a, b) => metricValue(b, metric) - metricValue(a, metric))
      .slice(0, limit)
      .map((r, i) => ({
        label: `${r.model_id ?? 'unknown'}${r.provider ? ` · ${r.provider}` : ''}`,
        value: metricValue(r, metric),
        sessions: r.sessions,
        messages: r.messages,
        total_tokens: r.total_tokens,
        cost: r.cost,
        swatch: swatch(i),
      }));
    const definition = defineChart({
      marks: [
        barY(rows, {
          x: 'label',
          y: 'value',
          radius: BAR_RADIUS,
          fill: (d) => d.swatch,
          maxThickness: BAR_MAX_THICKNESS,
        }),
      ],
      scales: {
        // Model names are long: no x-axis labels, colors + legend below instead.
        x: { scale: () => scaleBand<string>().domain(rows.map((r) => r.label)).padding(0.25), axis: false },
        y: { scale: scaleLinear, nice: true, grid: true },
      },
      tooltip: {
        use: tooltip,
        items: [
          { channel: 'x' },
          { id: 'sessions', label: 'sessions', text: (p) => formatNumber(p.datum.sessions) },
          { id: 'messages', label: 'messages', text: (p) => formatNumber(p.datum.messages) },
          { id: 'tokens', label: 'tokens', text: (p) => formatCompact(p.datum.total_tokens) },
          { id: 'cost', label: 'cost', text: (p) => formatUsd(p.datum.cost) },
        ],
      },
    });
    return { rows, definition };
  }, [stats, metric, limit]);
}

/** Registered committers ranked by session or message count. */
export function useCommitterStats(
  stats: CommitterStatRow[] | undefined,
  authors: AuthorEntry[],
  metric: CommitterMetric,
) {
  return useMemo(() => {
    if (authors.length === 0) return null;
    const byHash = new Map((stats ?? []).map((r) => [r.hash, r]));
    const rows: CommitterRow[] = authors
      .map((author, i) => {
        const counts = byHash.get(author.hash);
        const sessions = counts?.sessions ?? 0;
        const messages = counts?.messages ?? 0;
        return {
          label: `${author.name || author.hash} (${author.hash.slice(0, 7)})`,
          sessions,
          messages,
          value: metric === 'sessions' ? sessions : messages,
          swatch: swatch(i),
        };
      })
      .sort((a, b) => b.value - a.value);
    const definition = defineChart({
      marks: [
        barY(rows, {
          x: 'label',
          y: 'value',
          radius: BAR_RADIUS,
          fill: (d) => d.swatch,
          maxThickness: BAR_MAX_THICKNESS,
        }),
      ],
      scales: {
        x: {
          scale: () => scaleBand<string>().domain(rows.map((r) => r.label)).padding(0.25),
          tickRotate: rows.length > 2 ? -35 : 0,
        },
        y: { scale: scaleLinear, nice: true, grid: true },
      },
      tooltip: {
        use: tooltip,
        items: [
          { channel: 'x' },
          { id: 'sessions', label: 'sessions', text: (p) => formatNumber(p.datum.sessions) },
          { id: 'messages', label: 'messages', text: (p) => formatNumber(p.datum.messages) },
        ],
      },
    });
    return { rows, definition };
  }, [stats, authors, metric]);
}

export interface ToolRow {
  tool: string;
  calls: number;
  errors: number;
  swatch: string;
}

/** Tool-call counts per tool, busiest first (errors in the tooltip). */
export function useToolStats(tools: ToolUsageRow[] | undefined, limit = 10) {
  return useMemo(() => {
    if (!tools || tools.length === 0) return null;
    const rows: ToolRow[] = tools.slice(0, limit).map((r, i) => ({
      tool: r.tool,
      calls: r.calls,
      errors: r.errors,
      swatch: swatch(i),
    }));
    const definition = defineChart({
      marks: [
        barY(rows, {
          x: 'tool',
          y: 'calls',
          radius: BAR_RADIUS,
          fill: (d) => d.swatch,
          maxThickness: BAR_MAX_THICKNESS,
        }),
      ],
      scales: {
        x: { scale: () => scaleBand<string>().domain(rows.map((r) => r.tool)).padding(0.25) },
        y: { scale: scaleLinear, nice: true, grid: true },
      },
      tooltip: {
        use: tooltip,
        items: [
          { channel: 'x' },
          { id: 'calls', label: 'calls', text: (p) => formatNumber(p.datum.calls) },
          { id: 'errors', label: 'errors', text: (p) => formatNumber(p.datum.errors) },
        ],
      },
    });
    return { rows, definition };
  }, [tools, limit]);
}

/**
 * Sessions per day (vertical bars). Bars are tinted by month so a long archive
 * still reads as distinct blocks of time rather than one flat column.
 */
export function useDailyStats(stats: Stats | undefined) {
  return useMemo(() => {
    if (!stats || stats.byDay.length === 0) return null;
    const months = [...new Set(stats.byDay.map((r) => r.day.slice(0, 7)))];
    const monthSwatch = new Map(months.map((m, i) => [m, swatch(i)]));
    const rows: DayRow[] = stats.byDay.map((r) => ({
      label: r.day,
      month: r.day.slice(0, 7),
      sessions: r.sessions,
      messages: r.messages,
      cost: r.cost,
      swatch: monthSwatch.get(r.day.slice(0, 7)) ?? swatch(0),
    }));
    const definition = defineChart({
      marks: [
        barY(rows, {
          x: 'label',
          y: 'sessions',
          radius: BAR_RADIUS,
          fill: (d) => d.swatch,
          maxThickness: BAR_MAX_THICKNESS,
        }),
      ],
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
          { id: 'month', label: 'month', text: (p) => p.datum.month },
          { id: 'sessions', label: 'sessions', text: (p) => formatNumber(p.datum.sessions) },
          { id: 'messages', label: 'messages', text: (p) => formatNumber(p.datum.messages) },
          { id: 'cost', label: 'cost', text: (p) => formatUsd(p.datum.cost) },
        ],
      },
    });
    return { rows, definition, months };
  }, [stats]);
}
