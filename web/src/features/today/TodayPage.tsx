import { PluginSlot } from '../plugins/ui/PluginSlot';
import { useState } from 'react';
import { Link, useNavigate } from 'react-router';
import { useCommand } from '../../api/hooks';
import { studentMeta } from '../../app/GuardianShell';
import { useSession } from '../../app/session';
import { Avatar, Button, EmptyState, studentColors } from '../../components';
import { t } from '../../i18n';
import { timeRange } from '../../lib/time';
import { DigestCard } from './DigestCard';
import { QuickCapture } from './QuickCapture';
import { VoiceLog } from './VoiceLog';
import './today.css';

interface Slot {
  title: string;
  start: string;
  end: string;
}

interface StudentDay {
  studentId: string;
  displayName: string;
  color: string;
  age: number;
  gradeLabel: string | null;
  done: number;
  total: number;
  now: Slot | null;
  next: Slot | null;
  dueToday: number;
  reading: string | null;
  readingChapters: number;
}

interface Need {
  kind: 'grade' | 'overlap' | 'carry' | 'compliance' | 'window' | 'plugin' | 'progress';
  title: string;
  detail: string;
  target: string;
}

interface Coming {
  title: string;
  who: string;
  when: string;
  source: 'hearth' | 'program' | 'calendar' | 'break';
}

export interface TodaySummary {
  date: string;
  term: { name: string; day: number; of: number } | null;
  students: StudentDay[];
  needsYou: Need[];
  compliance: { jurisdiction: string; compliant: boolean; openRequired: number; recommended: string | null } | null;
  comingUp: Coming[];
  reading: { studentId: string; booksFinished: number; avgDaysPerBook: number | null; lastFinished: string | null }[];
}

const minutes = (s: Slot) => Math.round((Date.parse(s.end) - Date.parse(s.start)) / 60000);

/** "Today 1:30", "Fri 10:00" or "Wed Nov 18 8:30" in the household time zone. */
export function whenText(iso: string, tz: string, today: string): string {
  const d = new Date(iso);
  const day = d.toLocaleDateString('en-CA', { timeZone: tz });
  const time = d
    .toLocaleTimeString('en-US', { timeZone: tz, hour: 'numeric', minute: '2-digit' })
    .replace(/ [AP]M$/, '');
  if (day === today) return t('today.todayAt', { time });
  const days = (Date.parse(day) - Date.parse(today)) / 86_400_000;
  const weekday = d.toLocaleDateString('en-US', { timeZone: tz, weekday: 'short' });
  if (days > 0 && days < 7) return `${weekday} ${time}`;
  return `${weekday} ${d.toLocaleDateString('en-US', { timeZone: tz, month: 'short', day: 'numeric' })} ${time}`;
}

const NEED: Record<Need['kind'], { tag: string; action: string; tone: string }> = {
  grade: { tag: 'today.tagGrade', action: 'today.actGrade', tone: 'blue' },
  overlap: { tag: 'today.tagOverlap', action: 'today.actResolve', tone: 'red' },
  carry: { tag: 'today.tagCarry', action: 'today.actSchedule', tone: 'amber' },
  compliance: { tag: 'today.tagCompliance', action: 'today.actOpen', tone: 'red' },
  window: { tag: 'today.tagProgram', action: 'today.actOpen', tone: 'amber' },
  plugin: { tag: 'today.tagPlugin', action: 'today.actOpen', tone: 'amber' },
  progress: { tag: 'today.tagProgress', action: 'today.actLook', tone: 'red' },
};

function StudentCard({ s, tz }: { s: StudentDay; tz: string }) {
  const c = studentColors(s.color);
  const pct = s.total ? Math.round((s.done / s.total) * 100) : 0;
  const tile = (label: string, slot: Slot | null, cls: string) => (
    <div className={`slot ${cls}`} style={cls === 'now' ? { background: c.tint } : undefined}>
      <span className="overline">{label}</span>
      <strong>{slot ? slot.title : t('today.nothing')}</strong>
      <span className="small muted">{slot ? timeRange(slot.start, minutes(slot), tz) : ''}</span>
    </div>
  );
  return (
    <section className="card student-card" aria-label={t('today.studentToday', { name: s.displayName })}>
      <div className="row">
        <Avatar name={s.displayName} color={s.color} size={40} />
        <div className="who">
          <h2>{s.displayName}</h2>
          <span className="small muted">{studentMeta(s)}</span>
        </div>
        <span className="done-text" style={{ color: c.ink }}>
          {t('today.doneOf', { done: s.done, total: s.total })}
        </span>
      </div>
      <div className="progress" aria-hidden="true">
        <div style={{ width: `${pct}%`, background: c.ink }} />
      </div>
      <div className="slots">
        {tile(t('portal.now'), s.now, 'now')}
        {tile(t('today.next'), s.next, 'next')}
      </div>
      <div className="small card-foot">
        <span>
          <strong>{s.dueToday}</strong> {t('today.dueToday')}
        </span>
        {s.reading && (
          <span>
            {t('today.reading')} <em>{s.reading}</em>
            {s.readingChapters > 0 ? ` · ${t('today.chapters', { n: s.readingChapters })}` : ''}
          </span>
        )}
      </div>
    </section>
  );
}

/** `/today` (Today.dc.html). */
export function TodayPage() {
  const navigate = useNavigate();
  const session = useSession();
  const tz = session.data?.me?.household.timezone ?? 'America/Chicago';
  const q = useCommand<TodaySummary>('today.summary', {});
  const students = new Map((q.data?.students ?? []).map((s) => [s.studentId, s.displayName]));
  const [capture, setCapture] = useState(false);
  const s = q.data;
  if (q.error) return <EmptyState>{q.error.message}</EmptyState>;
  if (!s) return <div className="shell-loading">{t('common.loading')}</div>;
  const [y, m, d] = s.date.split('-').map(Number);
  const heading = new Date(y, m - 1, d).toLocaleDateString('en-US', { weekday: 'long', month: 'long', day: 'numeric' });
  const act = (n: Need) => {
    if (n.kind === 'grade') navigate(`/review/${n.target}`);
    else if (n.kind === 'overlap') navigate(`/week?week=${n.target.slice(0, 10)}`);
    else if (n.kind === 'carry') navigate('/week');
    else if (n.kind === 'plugin') navigate('/plugins');
    else if (n.kind === 'progress') navigate(`/progress?student=${n.target}`);
    else navigate('/compliance');
  };
  const lastFinished = s.reading.find((r) => r.lastFinished);
  return (
    <main className="page today-page">
      <QuickCapture open={capture} onClose={() => setCapture(false)} />
      <header className="page-header">
        <div className="titles">
          {s.term && (
            <span className="eyebrow">{t('today.termDay', { name: s.term.name, day: s.term.day, of: s.term.of })}</span>
          )}
          <h1>{heading}</h1>
        </div>
        <div className="row wrap">
          <Button onClick={() => navigate('/books?tab=reading')}>{t('today.logReading')}</Button>
          <VoiceLog today={s.date} />
          <Button onClick={() => setCapture(true)}>{t('today.addNote')}</Button>
          <Link className="btn btn-primary" to="/week">
            {t('today.openWeek')}
          </Link>
        </div>
      </header>
      <div className="student-grid">
        {s.students.map((x) => (
          <StudentCard key={x.studentId} s={x} tz={tz} />
        ))}
      </div>
      <div className="today-grid">
        <section className="card" aria-labelledby="attn-h">
          <div className="card-head">
            <h2 id="attn-h">{t('today.needsYou')}</h2>
            <span className="small muted">{t('queue.count', { n: s.needsYou.length })}</span>
          </div>
          {s.needsYou.length === 0 && <p className="muted">{t('queue.empty')}</p>}
          {s.needsYou.map((n, i) => (
            <div key={n.kind + n.target + i} className="need-row">
              <span className={`tag tag-${NEED[n.kind].tone}`}>{t(NEED[n.kind].tag)}</span>
              <div className="who">
                <strong>{n.title}</strong>
                <span className="small muted">{n.detail}</span>
              </div>
              <Button size="small" onClick={() => act(n)} aria-label={`${t(NEED[n.kind].action)}: ${n.title}`}>
                {t(NEED[n.kind].action)}
              </Button>
            </div>
          ))}
        </section>
        <div className="stack">
          <PluginSlot slot="today_card" />
          <DigestCard />
          {s.compliance && (
            <section className="card" aria-labelledby="comp-h">
              <div className="card-head">
                <h2 id="comp-h">{t('today.compliance', { name: s.compliance.jurisdiction })}</h2>
                <Link to="/compliance">{t('today.details')}</Link>
              </div>
              <span className={s.compliance.compliant ? 'ok-line' : 'warn-line'}>
                {s.compliance.compliant
                  ? t('today.noFilings')
                  : t(s.compliance.openRequired === 1 ? 'today.openOne' : 'today.openMany', {
                      n: s.compliance.openRequired,
                    })}
              </span>
              {s.compliance.recommended && (
                <p className="small muted">{t('today.recommended', { text: s.compliance.recommended })}</p>
              )}
            </section>
          )}
          <section className="card" aria-labelledby="up-h">
            <h2 id="up-h">{t('today.comingUp')}</h2>
            {s.comingUp.length === 0 && <p className="small muted">{t('today.nothingComing')}</p>}
            {s.comingUp.map((c, i) => (
              <div key={c.title + c.when + i} className="coming-row">
                <span>
                  <strong>{c.title}</strong> · {c.who}
                </span>
                <span className="small muted">
                  {whenText(c.when, tz, s.date)}
                  {c.source !== 'hearth' ? ` · ${t(`today.source_${c.source}`)}` : ''}
                </span>
              </div>
            ))}
          </section>
        </div>
        <section className="card" aria-labelledby="read-h">
          <h2 id="read-h">{t('today.readingTerm')}</h2>
          <div className="reading-tiles">
            {s.reading.map((r) => (
              <div key={r.studentId} className="reading-tile">
                <span className="big">{r.booksFinished}</span>
                <span>{t('today.booksBy', { name: students.get(r.studentId) ?? '' })}</span>
                {r.avgDaysPerBook !== null && (
                  <span className="small muted">{t('today.avgDays', { n: Math.round(r.avgDaysPerBook) })}</span>
                )}
              </div>
            ))}
          </div>
          {lastFinished && (
            <p className="small">
              {t('today.lastFinished')} <em>{lastFinished.lastFinished}</em> ({students.get(lastFinished.studentId)})
            </p>
          )}
        </section>
      </div>
    </main>
  );
}
