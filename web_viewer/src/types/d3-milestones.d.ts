// Minimal typings for d3-milestones (the package ships no types). Only the
// surface the TimelineView uses is declared.
declare module 'd3-milestones' {
  interface MilestonesEventDatum {
    text?: string;
    timestamp?: string;
    /** The original entry object passed to render(). */
    attributes?: Record<string, unknown>;
  }

  export interface MilestonesChart {
    mapping(config: Record<string, string>): MilestonesChart;
    parseTime(specifier: string): MilestonesChart;
    labelFormat(specifier: string): MilestonesChart;
    aggregateBy(interval: string): MilestonesChart;
    distribution(d: unknown): MilestonesChart;
    optimize(enabled: boolean): MilestonesChart;
    /** Time-scale bounds (parsed via the aggregate format). Passing
     *  [newest, oldest] flips the horizontal axis. */
    range(values: [string, string]): MilestonesChart;
    autoResize(enabled: boolean): MilestonesChart;
    orientation(o: 'horizontal' | 'vertical'): MilestonesChart;
    scaleType(t: 'time' | 'ordinal'): MilestonesChart;
    useLabels(enabled: boolean): MilestonesChart;
    urlTarget(t: string): MilestonesChart;
    onEventClick(cb: (d: MilestonesEventDatum) => void): MilestonesChart;
    onEventMouseOver(cb: (d: MilestonesEventDatum) => void): MilestonesChart;
    onEventMouseLeave(cb: (d: MilestonesEventDatum) => void): MilestonesChart;
    renderCallback(cb: () => void): MilestonesChart;
    render(data?: unknown[]): MilestonesChart;
  }

  export default function milestones(selector: string | Element): MilestonesChart;
}

declare module 'd3-milestones/build/d3-milestones.css';
