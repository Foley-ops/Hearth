import { useEffect, useState } from 'react';
import { Link } from 'react-router';
import type { ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, TextAreaField } from '../../components';
import { t } from '../../i18n';
import { useStudent } from './StudentShell';

/** `goals.mine` / `goals.setMine` (COLLEGE_PREP §5): the child's own goals, in her own words. */
export interface Goal {
  studentId: string;
  colleges: string;
  afterSchool: string;
  updatedAt: string;
}

/** Each text holds at most this many characters. */
export const MAX_GOAL_CHARS = 1000;

/** Characters (Unicode code points), as `goals::set_mine` counts them. */
const chars = (s: string) => Array.from(s).length;

const count = (n: number) => t('aboutMe.count', { n: n.toLocaleString('en-US') });

/** "Saved just now" / "Saved 2 minutes ago" / "Saved Nov 28". */
export function savedText(iso: string, now = Date.now()): string {
  const mins = Math.floor((now - Date.parse(iso)) / 60000);
  if (mins < 1) return t('aboutMe.savedJustNow');
  if (mins === 1) return t('aboutMe.savedMinute');
  if (mins < 60) return t('aboutMe.savedMinutes', { n: mins });
  return t('aboutMe.savedOn', {
    date: new Date(iso).toLocaleDateString('en-US', { month: 'short', day: 'numeric' }),
  });
}

/** Re-render every half minute, so "Saved 2 minutes ago" stays true. */
function useNow(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const id = window.setInterval(() => setNow(Date.now()), 30_000);
    return () => window.clearInterval(id);
  }, []);
  return now;
}

function GoalsForm({ initial }: { initial: Goal | null }) {
  const [colleges, setColleges] = useState(initial?.colleges ?? '');
  const [after, setAfter] = useState(initial?.afterSchool ?? '');
  // When the shown texts were last saved; cleared as soon as either is changed.
  const [saved, setSaved] = useState<string | null>(initial?.updatedAt ?? null);
  const [error, setError] = useState<string | null>(null);
  const save = useMutationCommand<{ goal: Goal }, { colleges: string; afterSchool: string }>('goals.setMine', [
    'goals.',
  ]);
  const now = useNow();
  const edit = (set: (v: string) => void) => (e: React.ChangeEvent<HTMLTextAreaElement>) => {
    // Counted in characters, as the server counts them: an emoji is one, never cut in half.
    set(Array.from(e.target.value).slice(0, MAX_GOAL_CHARS).join(''));
    setSaved(null);
  };
  return (
    <section className="card about-goals" aria-labelledby="goals-h">
      <div className="about-goals-head">
        <h2 id="goals-h">{t('aboutMe.goals')}</h2>
        <p>{t('aboutMe.intro')}</p>
      </div>
      <TextAreaField
        label={t('aboutMe.colleges')}
        rows={3}
        placeholder={t('aboutMe.collegesPlaceholder')}
        value={colleges}
        onChange={edit(setColleges)}
        hint={count(chars(colleges))}
      />
      <TextAreaField
        label={t('aboutMe.after')}
        rows={4}
        placeholder={t('aboutMe.afterPlaceholder')}
        value={after}
        onChange={edit(setAfter)}
        hint={count(chars(after))}
      />
      <div className="about-goals-save">
        <Button
          variant="primary"
          disabled={save.isPending}
          onClick={() => {
            setError(null);
            save.mutate(
              { colleges, afterSchool: after },
              {
                onSuccess: (r) => setSaved(r.goal.updatedAt),
                onError: (e: ApiError) => setError(e.message),
              },
            );
          }}
        >
          {t('aboutMe.save')}
        </Button>
        <span role="status" className="about-goals-saved">
          {saved ? savedText(saved, now) : ''}
        </span>
      </div>
      {error && (
        <p className="error" role="alert">
          {error}
        </p>
      )}
      <p className="about-goals-foot">{t('aboutMe.footer')}</p>
    </section>
  );
}

/**
 * `/student/me` (UI_SPEC_ADDENDUM_2 §6, `StudentGoals.dc.html`): the child's goals, both optional,
 * saved only when she presses Save. No list of colleges, no suggestions, no AI, no grades.
 */
export function AboutMe() {
  const { layout } = useStudent();
  const mine = useCommand<{ goal: Goal | null }>('goals.mine', {});
  const body = (
    <div className="about-me">
      <h1>{t('aboutMe.title')}</h1>
      {mine.isPending ? (
        <p className="muted">{t('common.loading')}</p>
      ) : mine.isError ? (
        <p className="error" role="alert">
          {mine.error.message}
        </p>
      ) : (
        <GoalsForm initial={mine.data?.goal ?? null} />
      )}
    </div>
  );
  // The younger layout has no portal bar: the page brings its own way back to the day.
  if (layout === 'young') {
    return (
      <div className="young-page">
        <header className="young-head">
          <Link to="/student/today" className="young-btn quiet">
            {t('aboutMe.back')}
          </Link>
        </header>
        <div className="young-body">{body}</div>
      </div>
    );
  }
  return body;
}
