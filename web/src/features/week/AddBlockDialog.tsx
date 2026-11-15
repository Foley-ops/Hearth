import { useQueryClient } from '@tanstack/react-query';
import { useState, type FormEvent } from 'react';
import { useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Checkbox, Dialog, Field, SelectField, useToast } from '../../components';
import { t } from '../../i18n';
import { clock, parseHm, zonedToUtc } from '../../lib/time';
import type { Category } from '../settings/CategoriesSettings';
import { undoCreated } from './undoCreate';

export type RepeatKind = 'none' | 'weekdays' | 'weekly' | 'custom';
const DAYS: [string, string][] = [
  ['MO', 'Mon'],
  ['TU', 'Tue'],
  ['WE', 'Wed'],
  ['TH', 'Thu'],
  ['FR', 'Fri'],
  ['SA', 'Sat'],
  ['SU', 'Sun'],
];

export function buildRrule(kind: RepeatKind, days: string[], custom: string): string | null {
  switch (kind) {
    case 'none':
      return null;
    case 'weekdays':
      return 'FREQ=WEEKLY;BYDAY=MO,TU,WE,TH,FR';
    case 'weekly': {
      const ordered = DAYS.map(([c]) => c).filter((c) => days.includes(c));
      return ordered.length ? `FREQ=WEEKLY;BYDAY=${ordered.join(',')}` : null;
    }
    case 'custom':
      return custom.trim().replace(/^RRULE:/i, '') || null;
  }
}

export function AddBlockDialog({
  open,
  onClose,
  students,
  categories,
  defaultDate,
  dayStart,
  tz,
}: {
  open: boolean;
  onClose: () => void;
  students: Student[];
  categories: Category[];
  defaultDate: string;
  dayStart: string;
  tz: string;
}) {
  const create = useMutationCommand<{ id?: string }>('schedule.createBlock', ['schedule.', 'today.']);
  const qc = useQueryClient();
  const toast = useToast();
  const [title, setTitle] = useState('');
  const [categoryId, setCategoryId] = useState('');
  const [lanes, setLanes] = useState<string[]>([]);
  const [together, setTogether] = useState(false);
  const [date, setDate] = useState(defaultDate);
  const [start, setStart] = useState(dayStart);
  const [duration, setDuration] = useState(30);
  const [repeat, setRepeat] = useState<RepeatKind>('none');
  const [days, setDays] = useState<string[]>([]);
  const [custom, setCustom] = useState('');

  const toggleLane = (id: string) => {
    setTogether(false);
    setLanes((ls) => (ls.includes(id) ? ls.filter((x) => x !== id) : [...ls, id]));
    if (!categoryId) {
      const own = categories.find((c) => c.studentId === id);
      if (own) setCategoryId(own.id);
    }
  };

  const submit = (e: FormEvent) => {
    e.preventDefault();
    create.mutate(
      {
        title,
        categoryId,
        startAt: zonedToUtc(date, parseHm(start), tz),
        durationMin: duration,
        rrule: buildRrule(repeat, days, custom),
        studentIds: together ? [] : lanes,
        together,
      },
      {
        // Like every other way the planner adds blocks, the toast offers Undo (ADR-158).
        onSuccess: (b) => {
          toast.show(t('week.placed', { title }), {
            ...(b?.id ? { action: undoCreated([b.id], qc, toast) } : {}),
          });
          onClose();
        },
      },
    );
  };

  return (
    <Dialog open={open} title={t('addBlock.title')} onClose={onClose}>
      <form className="auth-form" onSubmit={submit}>
        <Field
          label={t('addBlock.name')}
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          placeholder="Piano practice"
        />
        <SelectField label={t('addBlock.category')} value={categoryId} onChange={(e) => setCategoryId(e.target.value)}>
          <option value="">{t('addBlock.pick')}</option>
          {categories.map((c) => (
            <option key={c.id} value={c.id}>
              {c.label}
            </option>
          ))}
        </SelectField>
        <fieldset className="fieldset">
          <legend>{t('addBlock.lanes')}</legend>
          <div className="row">
            {students.map((s) => (
              <Checkbox
                key={s.id}
                label={s.displayName}
                checked={lanes.includes(s.id)}
                onChange={() => toggleLane(s.id)}
              />
            ))}
            <Checkbox
              label={t('week.legendTogether')}
              checked={together}
              onChange={(e) => {
                setTogether(e.target.checked);
                if (e.target.checked) {
                  setLanes([]);
                  const tog = categories.find((c) => c.key === 'together');
                  if (tog && !categoryId) setCategoryId(tog.id);
                }
              }}
            />
          </div>
        </fieldset>
        <div className="form-grid">
          <Field label={t('addBlock.date')} type="date" value={date} onChange={(e) => setDate(e.target.value)} />
          <Field
            label={t('addBlock.start')}
            type="time"
            value={start}
            onChange={(e) => setStart(e.target.value)}
            hint={clock(parseHm(start || '00:00'))}
          />
          <Field
            label={t('addBlock.duration')}
            type="number"
            min={5}
            step={5}
            value={duration}
            onChange={(e) => setDuration(Number(e.target.value))}
          />
        </div>
        <SelectField
          label={t('addBlock.repeat')}
          value={repeat}
          onChange={(e) => setRepeat(e.target.value as RepeatKind)}
        >
          <option value="none">{t('addBlock.repeatNone')}</option>
          <option value="weekdays">{t('addBlock.repeatWeekdays')}</option>
          <option value="weekly">{t('addBlock.repeatWeekly')}</option>
          <option value="custom">{t('addBlock.repeatCustom')}</option>
        </SelectField>
        {repeat === 'weekly' && (
          <div className="row" role="group" aria-label={t('addBlock.repeatOn')}>
            {DAYS.map(([code, label]) => (
              <Button
                key={code}
                size="small"
                aria-pressed={days.includes(code)}
                variant={days.includes(code) ? 'primary' : 'secondary'}
                onClick={() => setDays((ds) => (ds.includes(code) ? ds.filter((d) => d !== code) : [...ds, code]))}
              >
                {label}
              </Button>
            ))}
          </div>
        )}
        {repeat === 'custom' && (
          <Field
            label={t('addBlock.rrule')}
            value={custom}
            onChange={(e) => setCustom(e.target.value)}
            placeholder="FREQ=WEEKLY;INTERVAL=2;BYDAY=FR"
            hint={t('addBlock.rruleHint')}
          />
        )}
        {create.error && (
          <p className="error" role="alert">
            {create.error.message}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={create.isPending}>
            {t('week.addBlock')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
