import { useState } from 'react';
import { useCommand } from '../../api/hooks';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';

export interface Study {
  id: string;
  title: string;
  authors: string;
  venue: string | null;
  year: number | null;
  evidenceLabel: 'Peer-reviewed journal' | 'Government report' | 'Advocacy organization';
  design: string | null;
  categories: string[];
  summary: string;
  url: string | null;
  doi: string | null;
}

const EVIDENCE: Record<Study['evidenceLabel'], string> = {
  'Peer-reviewed journal': 'ev-peer',
  'Government report': 'ev-gov',
  'Advocacy organization': 'ev-advocacy',
};

/** Library → Research: studies by category, with an honest evidence label on every one. "Explain (AI)"
 * (S341, only when on) drafts a plain-language explanation of one study into the drafts inbox. */
export function ResearchTab() {
  const q = useCommand<{ categories: string[]; studies: Study[] }>('library.studies', {});
  const [peerOnly, setPeerOnly] = useState(false);
  const [picked, setPicked] = useState<string | null>(null);
  const cats = q.data?.categories ?? [];
  const category = picked ?? cats[0] ?? '';
  const visible = (q.data?.studies ?? []).filter((s) => !peerOnly || s.evidenceLabel === 'Peer-reviewed journal');
  const inCat = visible.filter((s) => s.categories.includes(category));
  return (
    <>
      <div className="row wrap library-tools">
        <button type="button" className="toggle" aria-pressed={peerOnly} onClick={() => setPeerOnly(!peerOnly)}>
          {t('library.peerOnly')}
        </button>
      </div>
      <div className="research">
        <aside aria-label={t('library.categories')} className="card research-cats">
          {cats.map((c) => (
            <button key={c} type="button" aria-pressed={c === category} className="cat" onClick={() => setPicked(c)}>
              <span>{c}</span> <span className="count">{visible.filter((s) => s.categories.includes(c)).length}</span>
            </button>
          ))}
        </aside>
        <section aria-label={category} className="research-list">
          {inCat.length === 0 && q.data && <div className="empty-cat">{t('library.noStudies')}</div>}
          {inCat.map((s) => (
            <article key={s.id} className="card study" aria-labelledby={`s-${s.id}`}>
              <div className="row wrap">
                <span className={`ev ${EVIDENCE[s.evidenceLabel]}`}>{s.evidenceLabel}</span>
                {s.design && <span className="tag-chip">{s.design}</span>}
              </div>
              <h2 id={`s-${s.id}`}>
                {s.url ? (
                  <a href={s.url} target="_blank" rel="noreferrer">
                    {s.title}
                  </a>
                ) : (
                  s.title
                )}
              </h2>
              <span className="small muted">
                {[s.authors, [s.venue, s.year].filter(Boolean).join(', ')].filter(Boolean).join(' · ')}
              </span>
              <p className="small">{s.summary}</p>
              <AiAction feature="research_explainer" input={{ studyId: s.id }} label={t('library.explainAI')} />
            </article>
          ))}
        </section>
      </div>
    </>
  );
}
