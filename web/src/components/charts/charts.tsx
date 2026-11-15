import { scaleBand, scaleLinear, scalePoint } from 'd3-scale';
import { area, line } from 'd3-shape';
import { useId, type ReactNode } from 'react';
import { t } from '../../i18n';
import { saveFile } from '../../lib/download';
import './charts.css';

/**
 * Hearth's chart kit (PROGRESS_ANALYTICS §3, §7): small SVG charts drawn with d3-scale and
 * d3-shape. Every chart takes color tokens (the student palette), uses the danger color only for a
 * flagged mark, and always renders its numbers as a table, so nothing is shown only as a picture.
 */
export type Tone = 'blue' | 'amber' | 'plum' | 'teal' | 'muted';

const W = 600;
const H = 220;
const M = { top: 12, right: 12, bottom: 28, left: 40 };

type Num = number | null;

/** The figure around every chart: title, the picture, a legend, and the numbers. */
function Frame({
  title,
  label,
  legend,
  columns,
  rows,
  children,
  note,
}: {
  title: string;
  label?: string;
  legend: {
    name: string;
    tone: Tone | 'danger';
    mark?: 'line' | 'dash' | 'dot' | 'bar' | 'band';
    /** For a 'dot' entry: the mark's shape, so the legend tells the shapes apart as the chart does. */
    shape?: TimelinePoint['shape'];
  }[];
  columns: string[];
  rows: (string | number | null)[][];
  children: ReactNode;
  note?: ReactNode;
}) {
  const id = useId();
  return (
    <figure className="hchart" aria-labelledby={`${id}-t`}>
      <figcaption id={`${id}-t`} className="hchart-title">
        {title}
      </figcaption>
      <svg viewBox={`0 0 ${W} ${H}`} role="img" aria-label={label ?? title}>
        {children}
      </svg>
      {legend.length > 0 && (
        <div className="hchart-legend small muted">
          {legend.map((l) => (
            <span key={l.name} className={`legend tone-${l.tone}`}>
              <svg width="18" height="10" aria-hidden="true">
                {l.mark === 'dot' && l.shape ? (
                  <Mark shape={l.shape} x={9} y={5} className="dot" />
                ) : l.mark === 'dot' ? (
                  <circle cx="9" cy="5" r="4" />
                ) : l.mark === 'band' ? (
                  <rect width="18" height="10" className="band" />
                ) : l.mark === 'line' || l.mark === 'dash' ? (
                  <line x1="0" y1="5" x2="18" y2="5" strokeDasharray={l.mark === 'dash' ? '4 3' : undefined} />
                ) : (
                  <rect width="18" height="10" />
                )}
              </svg>
              {l.name}
            </span>
          ))}
        </div>
      )}
      {note && <p className="small muted hchart-note">{note}</p>}
      <button type="button" className="btn btn-small hchart-csv" onClick={() => downloadCsv(title, columns, rows)}>
        {t('charts.downloadCsv')}
        <span className="visually-hidden">{`: ${title}`}</span>
      </button>
      <details className="hchart-data">
        <summary>{t('charts.showNumbers')}</summary>
        <table>
          <caption className="visually-hidden">{title}</caption>
          <thead>
            <tr>
              {columns.map((c, i) => (
                <th key={i} scope="col">
                  {c}
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {rows.map((r, i) => (
              <tr key={i}>
                {r.map((v, j) =>
                  j === 0 ? (
                    <th key={j} scope="row">
                      {v ?? '—'}
                    </th>
                  ) : (
                    <td key={j}>{v ?? '—'}</td>
                  ),
                )}
              </tr>
            ))}
          </tbody>
        </table>
      </details>
    </figure>
  );
}

/** The chart's numbers as CSV (the same table the chart shows). */
type Band = { low: number; high: number; name: string } | undefined;

/** A shaded band's edges as table columns, so the table carries everything the chart draws. */
const bandColumns = (band: Band) =>
  band ? [t('charts.bandLow', { name: band.name }), t('charts.bandHigh', { name: band.name })] : [];
const bandCells = (band: Band) => (band ? [fmt(band.low), fmt(band.high)] : []);

export function toCsv(columns: string[], rows: (string | number | null)[][]): string {
  const cell = (v: string | number | null) => {
    const s = v == null ? '' : String(v);
    return /[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s;
  };
  return [columns, ...rows].map((r) => r.map(cell).join(',')).join('\n') + '\n';
}

function downloadCsv(title: string, columns: string[], rows: (string | number | null)[][]) {
  const bytes = new TextEncoder().encode(
    toCsv(
      columns.map((c, i) => (i === 0 && !c ? t('charts.item') : c)),
      rows,
    ),
  );
  let bin = '';
  bytes.forEach((b) => (bin += String.fromCharCode(b)));
  const name =
    title
      .toLowerCase()
      .replace(/[^a-z0-9]+/g, '-')
      .replace(/^-|-$/g, '') || 'chart';
  saveFile({ fileName: `${name}.csv`, mime: 'text/csv', dataBase64: btoa(bin) });
}

const fmt = (v: Num, digits = 1) => (v == null || Number.isNaN(v) ? null : Number(v.toFixed(digits)));

function yScale(values: Num[], max?: number, min = 0) {
  const hi = max ?? Math.max(1, ...values.filter((v): v is number => v != null));
  return scaleLinear()
    .domain([min, hi])
    .nice()
    .range([H - M.bottom, M.top]);
}

function YAxis({ y }: { y: ReturnType<typeof scaleLinear<number, number>> }) {
  return (
    <g className="axis">
      {y.ticks(4).map((v) => (
        <g key={v}>
          <line x1={M.left} x2={W - M.right} y1={y(v)} y2={y(v)} className="grid" />
          <text x={M.left - 6} y={y(v) + 4} textAnchor="end" className="tick">
            {v}
          </text>
        </g>
      ))}
    </g>
  );
}

function XLabels({ labels, at }: { labels: string[]; at: (i: number) => number }) {
  const every = Math.max(1, Math.ceil(labels.length / 8));
  return (
    <g className="axis">
      {labels.map((l, i) =>
        i % every === 0 ? (
          <text key={i} x={at(i)} y={H - 8} textAnchor="middle" className="tick">
            {l}
          </text>
        ) : null,
      )}
    </g>
  );
}

export interface LineSeries {
  name: string;
  values: Num[];
  tone: Tone;
  dashed?: boolean;
  /** Draw a dot at each value too. */
  dots?: boolean;
}

/** Lines over the same x labels (A2 pace, C2 category gap, E1 scores), optionally with a band. */
export function LineChart({
  title,
  label,
  x,
  series,
  band,
  yMax,
  yMin,
  unit,
  note,
}: {
  title: string;
  label?: string;
  x: string[];
  series: LineSeries[];
  band?: { low: number; high: number; name: string };
  yMax?: number;
  yMin?: number;
  unit?: string;
  note?: ReactNode;
}) {
  const px = scalePoint<number>()
    .domain(x.map((_, i) => i))
    .range([M.left + 8, W - M.right - 8]);
  const at = (i: number) => px(i) ?? 0;
  const y = yScale(series.flatMap((s) => s.values).concat(band ? [band.high] : []), yMax, yMin ?? 0);
  const path = line<Num>()
    .defined((v) => v != null)
    .x((_, i) => at(i))
    .y((v) => y(v ?? 0));
  return (
    <Frame
      title={title}
      label={label}
      note={note}
      legend={[
        ...series.map((s) => ({ name: s.name, tone: s.tone, mark: (s.dashed ? 'dash' : 'line') as 'dash' | 'line' })),
        ...(band ? [{ name: band.name, tone: 'muted' as const, mark: 'band' as const }] : []),
      ]}
      columns={['', ...series.map((s) => (unit ? `${s.name} (${unit})` : s.name)), ...bandColumns(band)]}
      rows={x.map((l, i) => [l, ...series.map((s) => fmt(s.values[i])), ...bandCells(band)])}
    >
      <YAxis y={y} />
      {band && (
        <rect
          className="band"
          x={M.left}
          width={W - M.left - M.right}
          y={y(band.high)}
          height={Math.max(0, y(band.low) - y(band.high))}
        />
      )}
      {series.map((s) => (
        <g key={s.name} className={`tone-${s.tone}`}>
          <path d={path(s.values) ?? ''} className="line" strokeDasharray={s.dashed ? '6 4' : undefined} />
          {s.dots && s.values.map((v, i) => (v == null ? null : <circle key={i} cx={at(i)} cy={y(v)} r={3.5} />))}
        </g>
      ))}
      <XLabels labels={x} at={at} />
    </Frame>
  );
}

export interface BarSeries {
  name: string;
  values: Num[];
  tone: Tone;
}

/**
 * Bars per category (A1 books, A3 minutes, B1 sections, D1 adherence, D2 time on task), grouped or
 * stacked, with optional overlays: a line (rolling median, carry-overs), dots (calendar days on a
 * second scale), a band (median band), and flagged bars drawn in the danger color.
 */
export function BarChart({
  title,
  label,
  categories,
  series,
  stacked,
  overlay,
  dots,
  band,
  flagged = [],
  unit,
  note,
}: {
  title: string;
  label?: string;
  categories: string[];
  series: BarSeries[];
  stacked?: boolean;
  overlay?: { name: string; values: Num[]; tone: Tone };
  dots?: { name: string; values: Num[]; tone: Tone };
  band?: { low: number; high: number; name: string };
  /** Category indexes drawn in the danger color. */
  flagged?: number[];
  unit?: string;
  note?: ReactNode;
}) {
  const bx = scaleBand<number>()
    .domain(categories.map((_, i) => i))
    .range([M.left, W - M.right])
    .padding(0.2);
  const totals = categories.map((_, i) => series.reduce((s, x) => s + (x.values[i] ?? 0), 0));
  const tallest = stacked ? totals : series.flatMap((s) => s.values);
  const y = yScale(tallest.concat(overlay?.values ?? [], band ? [band.high] : []));
  const dy = dots ? yScale(dots.values) : null;
  const inner = (bx.bandwidth() || 1) / (stacked ? 1 : Math.max(1, series.length));
  const center = (i: number) => (bx(i) ?? 0) + bx.bandwidth() / 2;
  const path = line<Num>()
    .defined((v) => v != null)
    .x((_, i) => center(i))
    .y((v) => y(v ?? 0));
  return (
    <Frame
      title={title}
      label={label}
      note={note}
      legend={[
        ...series.map((s) => ({ name: s.name, tone: s.tone, mark: 'bar' as const })),
        ...(overlay ? [{ name: overlay.name, tone: overlay.tone, mark: 'line' as const }] : []),
        ...(dots ? [{ name: dots.name, tone: dots.tone, mark: 'dot' as const }] : []),
        ...(band ? [{ name: band.name, tone: 'muted' as const, mark: 'band' as const }] : []),
        ...(flagged.length ? [{ name: t('charts.flagged'), tone: 'danger' as const, mark: 'bar' as const }] : []),
      ]}
      columns={[
        '',
        ...series.map((s) => (unit ? `${s.name} (${unit})` : s.name)),
        ...(overlay ? [overlay.name] : []),
        ...(dots ? [dots.name] : []),
        ...bandColumns(band),
      ]}
      rows={categories.map((c, i) => [
        flagged.includes(i) ? `${c} (${t('charts.flagged').toLowerCase()})` : c,
        ...series.map((s) => fmt(s.values[i])),
        ...(overlay ? [fmt(overlay.values[i])] : []),
        ...(dots ? [fmt(dots.values[i])] : []),
        ...bandCells(band),
      ])}
    >
      <YAxis y={y} />
      {band && (
        <rect
          className="band"
          x={M.left}
          width={W - M.left - M.right}
          y={y(band.high)}
          height={Math.max(0, y(band.low) - y(band.high))}
        />
      )}
      {categories.map((_, i) => {
        let base = 0;
        return (
          <g key={i}>
            {series.map((s, si) => {
              const v = s.values[i] ?? 0;
              const x0 = stacked ? (bx(i) ?? 0) : (bx(i) ?? 0) + si * inner;
              const top = stacked ? y(base + v) : y(v);
              const bottom = stacked ? y(base) : y(0);
              if (stacked) base += v;
              const tone = flagged.includes(i) ? 'danger' : s.tone;
              return v ? (
                <rect
                  key={s.name}
                  className={`bar tone-${tone}`}
                  x={x0}
                  width={Math.max(1, inner - 1)}
                  y={top}
                  height={Math.max(0, bottom - top)}
                />
              ) : null;
            })}
          </g>
        );
      })}
      {overlay && (
        <g className={`tone-${overlay.tone}`}>
          <path d={path(overlay.values) ?? ''} className="line" />
        </g>
      )}
      {dots && dy && (
        <g className={`tone-${dots.tone}`}>
          {dots.values.map((v, i) =>
            v == null ? null : <circle key={i} cx={center(i)} cy={dy(v)} r={4} className="dot" />,
          )}
        </g>
      )}
      <XLabels labels={categories} at={center} />
    </Frame>
  );
}

export interface TimelinePoint {
  /** An ISO date. */
  on: string;
  value: number;
  /** Marks are told apart by shape as well as color. */
  shape: 'circle' | 'square' | 'diamond';
  group: string;
  label: string;
  flagged?: boolean;
}

function Mark({ shape, x, y, className }: { shape: TimelinePoint['shape']; x: number; y: number; className: string }) {
  if (shape === 'square') return <rect x={x - 4} y={y - 4} width={8} height={8} className={className} />;
  if (shape === 'diamond')
    return <path d={`M ${x} ${y - 5} L ${x + 5} ${y} L ${x} ${y + 5} L ${x - 5} ${y} Z`} className={className} />;
  return <circle cx={x} cy={y} r={4} className={className} />;
}

/** Dots over time (C1 grades), with an optional trend line and a shaded normal band. */
export function DotTimeline({
  title,
  label,
  points,
  trend,
  band,
  tone,
  yMax = 100,
  unit,
  note,
}: {
  title: string;
  label?: string;
  points: TimelinePoint[];
  trend?: { name: string; values: number[] };
  band?: { low: number; high: number; name: string };
  tone: Tone;
  yMax?: number;
  unit?: string;
  note?: ReactNode;
}) {
  const times = points.map((p) => Date.parse(p.on));
  const [t0, t1] = [Math.min(...times), Math.max(...times)];
  const x = scaleLinear()
    .domain(t0 === t1 ? [t0 - 1, t1 + 1] : [t0, t1])
    .range([M.left + 8, W - M.right - 8]);
  const y = yScale([], yMax);
  const groups = [...new Map(points.map((p) => [p.group, p.shape])).entries()];
  const path = line<number>()
    .x((_, i) => x(times[i]))
    .y((v) => y(v));
  return (
    <Frame
      title={title}
      label={label}
      note={note}
      legend={[
        ...groups.map(([g, shape]) => ({ name: g, tone, mark: 'dot' as const, shape })),
        ...(trend ? [{ name: trend.name, tone, mark: 'line' as const }] : []),
        ...(band ? [{ name: band.name, tone: 'muted' as const, mark: 'band' as const }] : []),
      ]}
      columns={[
        '',
        t('charts.kind'),
        unit ? `${t('charts.value')} (${unit})` : t('charts.value'),
        ...(trend ? [trend.name] : []),
        ...bandColumns(band),
      ]}
      rows={points.map((p, i) => [
        `${p.on} · ${p.label}${p.flagged ? ` (${t('charts.flagged').toLowerCase()})` : ''}`,
        p.group,
        fmt(p.value),
        ...(trend ? [fmt(trend.values[i] ?? null)] : []),
        ...bandCells(band),
      ])}
    >
      <YAxis y={y} />
      {band && (
        <rect
          className="band"
          x={M.left}
          width={W - M.left - M.right}
          y={y(band.high)}
          height={Math.max(0, y(band.low) - y(band.high))}
        />
      )}
      {trend && points.length > 1 && (
        <g className={`tone-${tone}`}>
          <path d={path(trend.values) ?? ''} className="line" />
        </g>
      )}
      <g>
        {points.map((p, i) => (
          <Mark
            key={i}
            shape={p.shape}
            x={x(times[i])}
            y={y(p.value)}
            className={`dot tone-${p.flagged ? 'danger' : tone}`}
          />
        ))}
      </g>
    </Frame>
  );
}

export interface HeatCell {
  label: string;
  /** 0–100, or null for no data (drawn gray). */
  value: number | null;
  /** strong, solid, shaky, weak or none. */
  band: string;
}

/** A grid of labelled cells in bands (B3 mastery map). */
export function Heatmap({
  title,
  label,
  cells,
  columns = 6,
  note,
}: {
  title: string;
  label?: string;
  cells: HeatCell[];
  columns?: number;
  note?: ReactNode;
}) {
  const rows = Math.max(1, Math.ceil(cells.length / columns));
  const cw = (W - M.left - M.right) / columns;
  const ch = Math.min(40, (H - M.top - 8) / rows);
  return (
    <Frame
      title={title}
      label={label}
      note={note}
      legend={['strong', 'solid', 'shaky', 'weak', 'none'].map((b) => ({
        name: t(`charts.band_${b}`),
        tone: 'muted' as const,
        mark: 'bar' as const,
      }))}
      columns={['', t('charts.firstTry'), t('charts.band')]}
      rows={cells.map((c) => [c.label, c.value == null ? null : `${Math.round(c.value)}%`, t(`charts.band_${c.band}`)])}
    >
      {cells.map((c, i) => {
        const cx = M.left + (i % columns) * cw;
        const cy = M.top + Math.floor(i / columns) * ch;
        return (
          <g key={i}>
            <rect className={`cell band-${c.band}`} x={cx + 2} y={cy + 2} width={cw - 4} height={ch - 4} rx={4} />
            <text x={cx + cw / 2} y={cy + ch / 2 + 4} textAnchor="middle" className="cell-label">
              {c.label}
            </text>
          </g>
        );
      })}
    </Frame>
  );
}

/** Planned vs done, cumulative, with a projected finish interval (B2). */
export function BurnUp({
  title,
  label,
  weeks,
  planned,
  done,
  total,
  tone,
  projection,
  note,
}: {
  title: string;
  label?: string;
  weeks: string[];
  planned: number[];
  done: number[];
  total: number;
  tone: Tone;
  projection?: { likely: string; early: string; late: string | null };
  note?: ReactNode;
}) {
  const px = scalePoint<number>()
    .domain(weeks.map((_, i) => i))
    .range([M.left + 8, W - M.right - 8]);
  const at = (i: number) => px(i) ?? 0;
  const y = yScale([total, ...planned, ...done]);
  const pathOf = line<number>()
    .x((_, i) => at(i))
    .y((v) => y(v));
  const doneArea = area<number>()
    .x((_, i) => at(i))
    .y0(y(0))
    .y1((v) => y(v));
  return (
    <Frame
      title={title}
      label={label}
      note={
        <>
          {projection &&
            (projection.late
              ? t('charts.projected', { likely: projection.likely, early: projection.early, late: projection.late })
              : t('charts.projectedOpen', { likely: projection.likely, early: projection.early }))}
          {projection && note ? ' ' : null}
          {note}
        </>
      }
      legend={[
        { name: t('charts.planned'), tone: 'muted', mark: 'dash' },
        { name: t('charts.done'), tone, mark: 'line' },
      ]}
      columns={['', t('charts.planned'), t('charts.done'), t('charts.total')]}
      rows={[
        ...weeks.map((w, i) => [w, planned[i] ?? null, done[i] ?? null, total]),
        ...(projection
          ? [
              [t('charts.finishLikely'), projection.likely, null, null],
              [t('charts.finishEarly'), projection.early, null, null],
              ...(projection.late ? [[t('charts.finishLate'), projection.late, null, null]] : []),
            ]
          : []),
      ]}
    >
      <YAxis y={y} />
      <line x1={M.left} x2={W - M.right} y1={y(total)} y2={y(total)} className="total" />
      <g className={`tone-${tone}`}>
        <path d={doneArea(done) ?? ''} className="area" />
        <path d={pathOf(done) ?? ''} className="line" />
        {done.length > 0 && <circle cx={at(done.length - 1)} cy={y(done[done.length - 1])} r={5} className="dot" />}
      </g>
      <g className="tone-muted">
        <path d={pathOf(planned) ?? ''} className="line" strokeDasharray="6 4" />
      </g>
      <XLabels labels={weeks} at={at} />
    </Frame>
  );
}
