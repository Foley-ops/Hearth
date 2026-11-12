import { useState, type FormEvent } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Dialog, Field, Pill, studentColors } from '../../components';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import type { Check, ReadingEntry } from './types';

type Entry = ReadingEntry & { checks?: Check[] };

export function checkStatus(e: Entry): { label: string; tone: 'warn' | 'success' } | null {
  const checks = e.checks ?? [];
  if (checks.length === 0) return null;
  if (checks.some((c) => c.status !== 'checked')) return { label: t('reading.checkWaiting'), tone: 'warn' };
  const narrated = checks.every((c) => c.kind.startsWith('narration'));
  return { label: narrated ? t('reading.narrated') : t('reading.checked'), tone: 'success' };
}

function LogDialog({ entry, onClose }: { entry: Entry; onClose: () => void }) {
  const log = useMutationCommand('reading.logSession', ['reading.', 'today.']);
  const [minutes, setMinutes] = useState('20');
  const [pages, setPages] = useState('');
  const [chapters, setChapters] = useState('');
  const [onDate, setOnDate] = useState(new Date().toISOString().slice(0, 10));
  const num = (s: string) => (s === '' ? null : Number(s));
  const submit = (e: FormEvent) => {
    e.preventDefault();
    log.mutate(
      { entryId: entry.id, onDate, minutes: num(minutes), pages: num(pages), chapters: num(chapters) },
      { onSuccess: onClose },
    );
  };
  return (
    <Dialog open title={t('reading.logTitle', { title: entry.book.title })} onClose={onClose}>
      <form className="auth-form" onSubmit={submit}>
        <div className="form-grid">
          <Field label={t('reading.date')} type="date" value={onDate} onChange={(e) => setOnDate(e.target.value)} />
          <Field
            label={t('reading.minutes')}
            type="number"
            min={0}
            value={minutes}
            onChange={(e) => setMinutes(e.target.value)}
          />
          <Field
            label={t('reading.pages')}
            type="number"
            min={0}
            value={pages}
            onChange={(e) => setPages(e.target.value)}
          />
          <Field
            label={t('reading.chapters')}
            type="number"
            min={0}
            value={chapters}
            onChange={(e) => setChapters(e.target.value)}
          />
        </div>
        {log.error && (
          <p className="error" role="alert">
            {log.error.message}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary">
            {t('reading.log')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function FinishDialog({ entry, onClose }: { entry: Entry; onClose: () => void }) {
  const finish = useMutationCommand('reading.finish', ['reading.', 'today.']);
  const [on, setOn] = useState(new Date().toISOString().slice(0, 10));
  const [rating, setRating] = useState('');
  return (
    <Dialog open title={t('reading.finishTitle', { title: entry.book.title })} onClose={onClose}>
      <form
        className="auth-form"
        onSubmit={(e) => {
          e.preventDefault();
          finish.mutate({ id: entry.id, on, rating: rating ? Number(rating) : null }, { onSuccess: onClose });
        }}
      >
        <div className="form-grid">
          <Field label={t('reading.finishedOn')} type="date" value={on} onChange={(e) => setOn(e.target.value)} />
          <Field
            label={t('reading.rating')}
            type="number"
            min={1}
            max={5}
            value={rating}
            onChange={(e) => setRating(e.target.value)}
          />
        </div>
        {finish.error && (
          <p className="error" role="alert">
            {finish.error.message}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary">
            {t('reading.finish')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function StudentReading({ student }: { student: Student }) {
  const log = useCommand<Entry[]>('reading.list', { studentId: student.id });
  const stats = useCommand<{ booksFinished: number }>('reading.stats', { studentId: student.id });
  const [logging, setLogging] = useState<Entry | null>(null);
  const [finishing, setFinishing] = useState<Entry | null>(null);
  const c = studentColors(student.color);
  const entries = log.data ?? [];
  const now = entries.filter((e) => e.status === 'reading');
  const finished = entries.filter((e) => e.status === 'finished');
  const titleId = `reading-${student.id}`;
  return (
    <section className="card" aria-labelledby={titleId}>
      <div className="card-head">
        <h2 id={titleId}>{student.displayName}</h2>
        <span className="muted small">{t('reading.thisTerm', { n: stats.data?.booksFinished ?? 0 })}</span>
      </div>
      {now.map((e) => (
        <div key={e.id} className="reading-now" style={{ background: c.tint, color: c.ink }}>
          <span className="overline" style={{ color: c.ink }}>
            {t('reading.readingNow')}
          </span>
          <span style={{ fontWeight: 600, fontSize: 15 }}>{e.book.title}</span>
          <span className="small">
            {[
              e.book.pages
                ? t('reading.pageOf', { n: e.pagesRead, total: e.book.pages })
                : e.pagesRead
                  ? t('reading.pagesRead', { n: e.pagesRead })
                  : null,
              t('reading.startedOn', { date: shortDate(e.startedOn) }),
              e.readTogether ? t('reading.together') : null,
            ]
              .filter(Boolean)
              .join(' · ')}
          </span>
          <div className="row">
            <Button size="small" onClick={() => setLogging(e)}>
              {t('reading.logSession')}
            </Button>
            <Button size="small" onClick={() => setFinishing(e)}>
              {t('reading.finish')}
            </Button>
          </div>
        </div>
      ))}
      {now.length === 0 && <p className="muted small">{t('reading.nothingNow')}</p>}
      {finished.map((e) => {
        const st = checkStatus(e);
        return (
          <div key={e.id} className="finished-row">
            <div className="who">
              <span style={{ fontWeight: 600 }}>{e.book.title}</span>
              <span className="muted small">
                {shortDate(e.startedOn)} – {e.finishedOn ? shortDate(e.finishedOn) : ''}
                {e.daysToFinish ? ` · ${t('reading.days', { n: e.daysToFinish })}` : ''}
              </span>
            </div>
            {st && <Pill tone={st.tone}>{st.label}</Pill>}
          </div>
        );
      })}
      {logging && <LogDialog entry={logging} onClose={() => setLogging(null)} />}
      {finishing && <FinishDialog entry={finishing} onClose={() => setFinishing(null)} />}
    </section>
  );
}

export function ReadingTab() {
  const students = useCommand<Student[]>('student.list', {});
  return (
    <div className="readers">
      {(students.data ?? []).map((s) => (
        <StudentReading key={s.id} student={s} />
      ))}
    </div>
  );
}
