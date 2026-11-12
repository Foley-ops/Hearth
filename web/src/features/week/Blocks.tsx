import type { CSSProperties, ReactNode } from 'react';
import { t } from '../../i18n';
import { minutesOfDay, timeRange, zoned } from '../../lib/time';
import type { Category } from '../settings/CategoriesSettings';
import { colIndex, placeStyle, ROW_H, SLOT_MIN, type GridGeometry } from './WeekGrid';
import { occKey, type Conflict, type Occurrence } from './types';

export const STATUS_LABEL: Record<string, string> = { planned: 'Plan', now: 'Now', done: 'Done', skipped: 'Skipped' };
export const NEXT_STATUS: Record<string, Occurrence['status']> = {
  planned: 'now',
  now: 'done',
  done: 'planned',
  skipped: 'planned',
};

export interface Placement {
  key: string;
  occ: Occurrence;
  dayIdx: number;
  col: number;
  span: number;
  top: number;
  height: number;
  laneStudentId: string | null;
}

/** Where each occurrence sits: one tile per student lane, together blocks span the day. */
export function place(g: GridGeometry, occ: Occurrence[], tz: string): Placement[] {
  const out: Placement[] = [];
  const lanes = Math.max(1, g.students.length);
  for (const o of occ) {
    const dayIdx = g.days.indexOf(zoned(o.start, tz).date);
    if (dayIdx < 0) continue;
    const startMin = minutesOfDay(o.start, tz) - g.dayStartMin;
    const top = (startMin / SLOT_MIN) * ROW_H;
    const height = (o.durationMin / SLOT_MIN) * ROW_H;
    if (top + height <= 0 || startMin >= g.dayEndMin - g.dayStartMin) continue;
    const base = { occ: o, dayIdx, top: Math.max(0, top), height: height + Math.min(0, top) };
    if (o.together) {
      out.push({ ...base, key: occKey(o), col: colIndex(g, dayIdx, 0), span: lanes, laneStudentId: null });
      continue;
    }
    for (const sid of o.studentIds) {
      const lane = g.students.findIndex((s) => s.id === sid);
      if (lane < 0) continue;
      out.push({ ...base, key: `${occKey(o)}#${sid}`, col: colIndex(g, dayIdx, lane), span: 1, laneStudentId: sid });
    }
  }
  return out;
}

export function blockColors(o: Occurrence, categories: Map<string, Category>) {
  if (o.source === 'external') {
    return { bg: 'var(--block-external-bg)', fg: 'var(--block-external-fg)', border: 'var(--block-external-border)' };
  }
  const c = o.categoryId ? categories.get(o.categoryId) : undefined;
  return { bg: c?.colorBg ?? 'var(--block-together-bg)', fg: c?.colorFg ?? 'var(--block-together-fg)', border: 'none' };
}

export function conflictKeys(conflicts: Conflict[]): Set<string> {
  const s = new Set<string>();
  for (const c of conflicts) {
    s.add(occKey(c.a));
    s.add(occKey(c.b));
  }
  return s;
}

export interface BlockViewProps {
  p: Placement;
  g: GridGeometry;
  tz: string;
  colors: { bg: string; fg: string; border: string };
  overlap: boolean;
  onCycle?: (o: Occurrence) => void;
  /** Ghost events from another calendar can be adopted into Hearth. */
  onAdopt?: (o: Occurrence) => void;
  /** Extra props (drag handlers, keyboard) supplied by the interactive layer. */
  wrap?: (content: ReactNode, style: CSSProperties) => ReactNode;
}

export function BlockView({ p, g, tz, colors, overlap, onCycle, onAdopt, wrap }: BlockViewProps) {
  const o = p.occ;
  const external = o.source === 'external';
  const style: CSSProperties = {
    ...placeStyle(g, p.col, p.span, p.top, p.height),
    background: colors.bg,
    color: colors.fg,
    border: colors.border,
    // Overlaps are allowed: lane blocks sit above together blocks, external events on top.
    zIndex: external ? 3 : o.together ? 1 : 2,
  };
  const status = o.status;
  const content = (
    <>
      <div className="block-top">
        <span className="block-title">{o.title}</span>
        {!external && (
          <button
            type="button"
            className="status-pill"
            aria-label={t('week.cycleLabel', { title: o.title, status: STATUS_LABEL[status] })}
            style={{
              background: status === 'planned' ? 'transparent' : colors.fg,
              color: status === 'planned' ? colors.fg : colors.bg,
              border: `1px solid ${colors.fg}`,
            }}
            onPointerDown={(e) => e.stopPropagation()}
            onMouseDown={(e) => e.stopPropagation()}
            onTouchStart={(e) => e.stopPropagation()}
            onKeyDown={(e) => e.stopPropagation()}
            onClick={(e) => {
              e.stopPropagation();
              onCycle?.(o);
            }}
          >
            {STATUS_LABEL[status]}
          </button>
        )}
      </div>
      {o.durationMin >= 2 * SLOT_MIN && <span className="block-time">{timeRange(o.start, o.durationMin, tz)}</span>}
      {overlap && <span className="overlap-chip">{t('week.overlap')}</span>}
      {external && onAdopt && (
        <button type="button" className="adopt-btn" onClick={() => onAdopt(o)}>
          {t('week.adopt')} <span className="visually-hidden">{o.title}</span>
        </button>
      )}
    </>
  );
  if (wrap && !external) return <>{wrap(content, style)}</>;
  return (
    <div
      className={external ? 'block external' : 'block'}
      style={style}
      title={`${o.title}, ${timeRange(o.start, o.durationMin, tz)}`}
      data-block={p.key}
    >
      {content}
    </div>
  );
}

export function BlocksLayer({
  g,
  tz,
  occurrences,
  categories,
  conflicts,
  onCycle,
  onAdopt,
  wrap,
}: {
  g: GridGeometry;
  tz: string;
  occurrences: Occurrence[];
  categories: Category[];
  conflicts: Conflict[];
  onCycle?: (o: Occurrence) => void;
  onAdopt?: (o: Occurrence) => void;
  wrap?: (p: Placement, content: ReactNode, style: CSSProperties) => ReactNode;
}) {
  const cats = new Map(categories.map((c) => [c.id, c]));
  const overlaps = conflictKeys(conflicts);
  return (
    <>
      {place(g, occurrences, tz).map((p) => (
        <BlockView
          key={p.key}
          p={p}
          g={g}
          tz={tz}
          colors={blockColors(p.occ, cats)}
          overlap={overlaps.has(occKey(p.occ))}
          onCycle={onCycle}
          onAdopt={onAdopt}
          wrap={wrap ? (content, style) => wrap(p, content, style) : undefined}
        />
      ))}
    </>
  );
}
