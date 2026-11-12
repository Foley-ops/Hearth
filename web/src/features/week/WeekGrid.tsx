import type { ReactNode } from 'react';
import type { Student } from '../../api/types';
import { studentColors } from '../../components';
import { t } from '../../i18n';
import { clock, dayName, shortDate } from '../../lib/time';
import './week.css';

export const ROW_H = 34;
export const SLOT_MIN = 30;
export const TIME_COL = 56;

export interface GridGeometry {
  days: string[];
  students: Pick<Student, 'id' | 'displayName' | 'color'>[];
  dayStartMin: number;
  dayEndMin: number;
}

export function rowCount(g: GridGeometry): number {
  return Math.max(1, Math.ceil((g.dayEndMin - g.dayStartMin) / SLOT_MIN));
}

/** Grid column (0-based, excluding the time column) for a day and lane. */
export function colIndex(g: GridGeometry, dayIdx: number, laneIdx: number): number {
  return dayIdx * Math.max(1, g.students.length) + laneIdx;
}

export function totalCols(g: GridGeometry): number {
  return g.days.length * Math.max(1, g.students.length);
}

/** CSS position for something spanning `span` columns from `col`, rows [top, top+height). */
export function placeStyle(
  g: GridGeometry,
  col: number,
  span: number,
  topPx: number,
  heightPx: number,
) {
  const n = totalCols(g);
  return {
    left: `calc(${TIME_COL}px + (100% - ${TIME_COL}px) * ${col} / ${n} + 2px)`,
    width: `calc((100% - ${TIME_COL}px) * ${span} / ${n} - 4px)`,
    top: topPx + 2,
    height: Math.max(heightPx - 4, 14),
  };
}

export function WeekGrid({
  geometry,
  today,
  renderCell,
  children,
}: {
  geometry: GridGeometry;
  today: string;
  /** Optional wrapper for each drop cell (drag-and-drop targets). */
  renderCell?: (
    day: string,
    lane: number,
    row: number,
    style: React.CSSProperties,
    key: string,
  ) => ReactNode;
  children?: ReactNode;
}) {
  const g = geometry;
  const rows = rowCount(g);
  const lanes = Math.max(1, g.students.length);
  const cols = totalCols(g);
  const template = `${TIME_COL}px repeat(${cols}, minmax(0, 1fr))`;
  const cells: ReactNode[] = [];
  g.days.forEach((day, d) => {
    for (let l = 0; l < lanes; l++) {
      for (let r = 0; r < rows; r++) {
        const onHour = (g.dayStartMin + r * SLOT_MIN) % 60 === 0;
        const style: React.CSSProperties = {
          gridColumn: 2 + colIndex(g, d, l),
          gridRow: r + 1,
          background: day === today ? 'var(--block-today-column)' : undefined,
          borderTop: `1px solid ${onHour ? 'var(--color-border)' : 'var(--color-divider)'}`,
          borderLeft: `1px solid ${l === 0 ? 'var(--color-border-input)' : 'var(--color-divider)'}`,
        };
        const key = `${day}:${l}:${r}`;
        cells.push(
          renderCell ? (
            renderCell(day, l, r, style, key)
          ) : (
            <div key={key} style={style} data-cell={key} />
          ),
        );
      }
    }
  });
  return (
    <section aria-label={t('week.gridLabel')} className="week-grid card-flat">
      <div className="week-grid-inner" style={{ minWidth: Math.max(600, cols * 100) }}>
        <div className="week-heads" style={{ gridTemplateColumns: template }}>
          <div />
          {g.days.map((day) => (
            <div key={day} className="day-head" style={{ gridColumn: `span ${lanes}` }}>
              <span className="day-name">{dayName(day)}</span>
              <span className="day-date">{shortDate(day)}</span>
              {day === today && <span className="today-pill">{t('week.today')}</span>}
            </div>
          ))}
          <div />
          {g.days.flatMap((day) =>
            g.students.map((s) => (
              <div
                key={`${day}-${s.id}`}
                className="lane-head"
                style={{ color: studentColors(s.color).ink }}
              >
                {s.displayName}
              </div>
            )),
          )}
        </div>
        <div
          className="week-body"
          style={{ gridTemplateColumns: template, gridTemplateRows: `repeat(${rows}, ${ROW_H}px)` }}
        >
          {Array.from({ length: rows }, (_, r) => {
            const m = g.dayStartMin + r * SLOT_MIN;
            return m % 60 === 0 ? (
              <div key={`t${r}`} className="time-label" style={{ gridColumn: 1, gridRow: r + 1 }}>
                {clock(m)}
              </div>
            ) : null;
          })}
          {cells}
          {children}
        </div>
      </div>
    </section>
  );
}
