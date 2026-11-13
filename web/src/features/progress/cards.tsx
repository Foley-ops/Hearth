import { useState, type ReactNode } from 'react';
import { Button } from '../../components';
import { t } from '../../i18n';

/** A titled section of the page (Reading, Textbooks, Grades, Habits). */
export function ProgressSection({ id, title, children }: { id: string; title: string; children: ReactNode }) {
  return (
    <section className="progress-section" aria-labelledby={`${id}-h`} id={id}>
      <h2 id={`${id}-h`}>{title}</h2>
      {children}
    </section>
  );
}

/** A chart card with its "What am I looking at?" sentence. `id` lets a flag's "Show chart" find it. */
export function ChartCard({ id, explain, children }: { id?: string; explain: string; children: ReactNode }) {
  const [open, setOpen] = useState(false);
  return (
    <div className="card chart-card" id={id}>
      {children}
      <Button variant="link" size="small" aria-expanded={open} onClick={() => setOpen(!open)}>
        {t('progress.whatIsThis')}
      </Button>
      {open && <p className="small muted">{explain}</p>}
    </div>
  );
}
