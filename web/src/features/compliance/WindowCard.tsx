import { useMutationCommand } from '../../api/hooks';
import { t } from '../../i18n';
import type { FeedStatus, ProgramWindow } from './types';

/** "2 hours ago" / "just now" / "Nov 12". */
export function ago(iso: string | null, now = Date.now()): string {
  if (!iso) return t('compliance.never');
  const mins = Math.round((now - Date.parse(iso)) / 60000);
  if (mins < 1) return t('compliance.justNow');
  if (mins < 60) return t('compliance.minutesAgo', { n: mins });
  const hours = Math.round(mins / 60);
  if (hours < 48) return t(hours === 1 ? 'compliance.hourAgo' : 'compliance.hoursAgo', { n: hours });
  return new Date(iso).toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
}

/** "2026-03" → "Mar 2026"; "2026-02-04" → "Feb 4, 2026". */
export function historyDate(d: string): string {
  const [y, m, day] = d.split('-').map(Number);
  if (!m) return d;
  const date = new Date(y, m - 1, day || 1);
  return day
    ? date.toLocaleDateString('en-US', { month: 'short', day: 'numeric', year: 'numeric' })
    : date.toLocaleDateString('en-US', { month: 'short', year: 'numeric' });
}

/** "2027-28 application" → "2027–28 application". */
const cycleText = (c: string) => c.replace(/(\d{4})-(\d{2})/, '$1–$2');

const PILL: Record<ProgramWindow['status'], string> = {
  projected: 'pill-gray',
  announced: 'pill-blue',
  open: 'pill-green',
  closed: 'pill-dark',
};

export function WindowCard({ w, feed, feedId }: { w: ProgramWindow; feed: FeedStatus; feedId: string | null }) {
  const sync = useMutationCommand('program.syncNow', ['program.']);
  const follow = useMutationCommand('program.follow', ['program.', 'schedule.']);
  const unfollow = useMutationCommand('program.unfollow', ['program.', 'schedule.']);
  const band = w.timeline.band;
  const headingId = `win-${w.id.replace(/\W/g, '-')}`;
  const calNote = w.official ? t('compliance.calNoteOfficial') : t('compliance.calNoteProjected');
  return (
    <section className="card window-card" aria-labelledby={headingId} data-state={w.status}>
      <div className="window-top">
        <span className="chip-level">{t('compliance.optional')}</span>
        <span className="small muted">{t('compliance.windowEyebrow')}</span>
        <span className={`window-pill ${PILL[w.status]}`}>{w.pill}</span>
      </div>
      <div className="window-text">
        <h2 id={headingId}>
          {w.program} · {cycleText(w.cycle)}
        </h2>
        <p className="window-headline">{w.headline}</p>
        <p className="small muted">{w.sub}</p>
      </div>
      <div>
        <div className="track" aria-hidden="true">
          {w.timeline.months.map((m) => (
            <div key={m.label + m.left} className="tick" style={{ left: `${m.left}%` }} />
          ))}
          {band && (
            <div
              className={band.official ? 'band official' : 'band projected'}
              data-testid="window-band"
              style={{ left: `${band.left}%`, width: `${band.width}%` }}
            />
          )}
          {w.timeline.today !== null && <div className="today" style={{ left: `${w.timeline.today}%` }} />}
        </div>
        <div className="track-labels" aria-hidden="true">
          {w.timeline.months.map((m) => (
            <span key={m.label + m.left} style={{ left: `${m.left}%` }}>
              {m.label}
            </span>
          ))}
        </div>
        <div className="legend small">
          <span>
            <span className="swatch projected" aria-hidden="true" />
            {t('compliance.legendProjected')}
          </span>
          <span>
            <span className="swatch official" aria-hidden="true" />
            {t('compliance.legendOfficial')}
          </span>
          <span>
            <span className="swatch today" aria-hidden="true" />
            {t('compliance.legendToday')}
          </span>
        </div>
      </div>
      <div className="window-cols">
        <div className="window-sources">
          <span className="overline">{t('compliance.whereFrom')}</span>
          {w.sources.map((s) => (
            <div key={s.url + s.name} className="source-row">
              <div className="who">
                <a href={s.url} target="_blank" rel="noreferrer">
                  {s.name}
                </a>
                <span className="small muted">{s.kind}</span>
              </div>
              <div className="when">
                <span
                  className={`small strong ${s.role === 'watch' ? 'watch' : s.result.startsWith('No') ? '' : 'ok'}`}
                >
                  {s.result}
                </span>
                <span className="small muted">
                  {t('compliance.checked', { when: ago(feed.lastCheckedAt ?? w.lastCheckedAt) })}
                </span>
              </div>
            </div>
          ))}
          {feed.lastError && (
            <p className="error small" role="status">
              {t('compliance.feedError', { error: feed.lastError })}
            </p>
          )}
          {!feed.enabled && feed.disabledReason && <p className="small muted">{feed.disabledReason}</p>}
          <div className="row wrap">
            <button type="button" className="btn" disabled={sync.isPending} onClick={() => sync.mutate({})}>
              {sync.isPending ? t('compliance.checking') : t('compliance.checkNow')}
            </button>
            <button
              type="button"
              className={w.following ? 'btn btn-on' : 'btn btn-primary'}
              aria-pressed={w.following}
              onClick={() => (w.following ? unfollow : follow).mutate({ windowId: w.id })}
            >
              {w.following ? t('compliance.onCalendar') : t('compliance.addToCalendar')}
            </button>
            {w.link && (
              <a className="btn" href={w.link[1]} target="_blank" rel="noreferrer">
                {w.link[0]}
              </a>
            )}
          </div>
          {w.following && <p className="small ok-text">{calNote}</p>}
        </div>
        <div className="window-history">
          <span className="overline">{t('compliance.history')}</span>
          {w.history.map((h) => (
            <div key={h.date + h.change} className="history-row">
              <span className="small strong">{historyDate(h.date)}</span>
              <span className="small">{h.change}</span>
            </div>
          ))}
          <span className="small muted">
            {feed.signatureVerified
              ? t('compliance.feedVerified', { feed: feedId ?? w.id })
              : t('compliance.feedNotVerified', { feed: feedId ?? w.id })}
          </span>
        </div>
      </div>
    </section>
  );
}
