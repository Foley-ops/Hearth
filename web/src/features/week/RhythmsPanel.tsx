import { useQueryClient } from '@tanstack/react-query';
import { call, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { Button, Card, EmptyState, useToast } from '../../components';
import { t } from '../../i18n';
import { addDays, clock, parseHm } from '../../lib/time';
import type { Term } from '../settings/TermsSettings';
import type { Rhythm } from './types';
import { undoCreated } from './undoCreate';

const DAY_NAMES = ['monday', 'tuesday', 'wednesday', 'thursday', 'friday', 'saturday', 'sunday'];
const CODES = ['MO', 'TU', 'WE', 'TH', 'FR', 'SA', 'SU'];

export function rhythmSummary(r: Rhythm): string {
  const span = r.span ? `${clock(parseHm(r.span[0]))}–${clock(parseHm(r.span[1]))}` : '';
  return [t('week.blocksCount', { n: r.blocks.length }), span].filter(Boolean).join(' · ');
}

/** Days of the visible week a rhythm applies to: the weekday in its name ("Co-op Wednesday"),
 * otherwise every school day; breaks and non-school days are skipped. */
export function applyDates(r: Rhythm, monday: string, terms: Term[]): string[] {
  const lower = r.name.toLowerCase();
  const named = DAY_NAMES.map((d, i) => (lower.includes(d) ? i : -1)).filter((i) => i >= 0);
  const candidates = (named.length ? named : [0, 1, 2, 3, 4]).map((i) => ({ i, date: addDays(monday, i) }));
  return candidates
    .filter(({ i, date }) => {
      const term = terms.find((x) => x.startDate <= date && date <= x.endDate);
      if (!term) return terms.length === 0;
      if (!term.schoolDays.split(',').includes(CODES[i])) return false;
      return !term.breaks.some((b) => b.startDate <= date && date <= b.endDate);
    })
    .map((c) => c.date);
}

export function RhythmsPanel({ monday }: { monday: string }) {
  const rhythms = useCommand<Rhythm[]>('rhythm.list', {});
  const terms = useCommand<Term[]>('term.list', {});
  const qc = useQueryClient();
  const toast = useToast();
  const apply = async (r: Rhythm) => {
    try {
      const dates = applyDates(r, monday, terms.data ?? []);
      const res = await call<{ created: number; blockIds?: string[] }>('rhythm.apply', { rhythmId: r.id, dates });
      const ids = res.blockIds ?? [];
      toast.show(t('week.rhythmApplied', { name: r.name, n: res.created }), {
        ...(ids.length > 0 ? { action: undoCreated(ids, qc, toast) } : {}),
      });
      await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <Card title={t('week.rhythms')}>
      {(rhythms.data ?? []).map((r) => (
        <div key={r.id} className="rhythm-row">
          <div className="who">
            <span style={{ fontSize: 14, fontWeight: 600 }}>{r.name}</span>
            <span className="muted small">{rhythmSummary(r)}</span>
          </div>
          <Button size="small" onClick={() => void apply(r)} aria-label={t('week.applyRhythm', { name: r.name })}>
            {t('week.apply')}
          </Button>
        </div>
      ))}
      {rhythms.data?.length === 0 && <EmptyState>{t('week.noRhythms')}</EmptyState>}
    </Card>
  );
}
