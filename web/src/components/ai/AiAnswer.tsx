import { useCommand } from '../../api/hooks';
import { has, t } from '../../i18n';
import { Pill } from '../index';
import './ai.css';

const text = (v: unknown): string | undefined => (typeof v === 'string' ? v : undefined);

/** A record an AI answer used (`data.citations`, written by Hearth from the refs the model cited). */
interface Citation {
  type: string;
  title?: string;
  note?: string;
}

/** A published source an answer rests on (`data.sources`: a pack's or a study's own link). */
interface Source {
  title: string;
  url?: string;
}

function citationsOf(data: Record<string, unknown>): Citation[] {
  if (!Array.isArray(data.citations)) return [];
  return (data.citations as { type?: unknown; title?: unknown; note?: unknown }[])
    .map((c) => ({ type: text(c?.type) ?? '', title: text(c?.title), note: text(c?.note) }))
    .filter((c) => c.type);
}

function sourcesOf(data: Record<string, unknown>): Source[] {
  if (!Array.isArray(data.sources)) return [];
  return (data.sources as { title?: unknown; url?: unknown }[])
    .map((s) => {
      const url = text(s?.url);
      // Only web links open; anything else shows as text.
      return { title: text(s?.title) ?? url ?? '', url: url && /^https?:\/\//i.test(url) ? url : undefined };
    })
    .filter((s) => s.title);
}

/** "assignment · Section 4.3": the record's kind in words, then its title. */
function citationLine(c: Citation): string {
  const key = `drafts.kind.${c.type.replace(/ /g, '_')}`;
  const kind = has(key) ? t(key) : c.type;
  return [kind, c.title].filter(Boolean).join(' · ') + (c.note ? ` (${c.note})` : '');
}

/** The records an AI answer cites and the sources it rests on, under its text (Ask Hearth, the
 * drafts inbox). Renders nothing when the draft has neither. */
export function Citations({ data }: { data: Record<string, unknown> }) {
  const cites = citationsOf(data);
  const sources = sourcesOf(data);
  if (cites.length === 0 && sources.length === 0) return null;
  return (
    <div className="ai-citations">
      {cites.length > 0 && (
        <>
          <p className="ai-citations-label">{t('drafts.citations')}</p>
          <ul className="plain-list" aria-label={t('drafts.citations')}>
            {cites.map((c, n) => (
              <li key={n}>{citationLine(c)}</li>
            ))}
          </ul>
        </>
      )}
      {sources.length > 0 && (
        <>
          <p className="ai-citations-label">{t('drafts.sources')}</p>
          <ul className="plain-list" aria-label={t('drafts.sources')}>
            {sources.map((s, n) => (
              <li key={n}>
                {s.url ? (
                  <a href={s.url} target="_blank" rel="noreferrer">
                    {s.title}
                  </a>
                ) : (
                  s.title
                )}
              </li>
            ))}
          </ul>
        </>
      )}
    </div>
  );
}

interface AnswerDraft {
  payload?: { data?: Record<string, unknown> };
}

/** One document draft shown where it was asked for (Ask Hearth): its text, the records it cites,
 * and that it is an AI draft waiting in the inbox. Read only: Accept and Discard stay in the
 * inbox, where the same draft is listed. */
export function AiAnswer({ draftId }: { draftId: string }) {
  const d = useCommand<AnswerDraft>('draft.get', { id: draftId });
  if (!d.data) return d.isPending ? <p className="muted">{t('common.loading')}</p> : null;
  const data = d.data.payload?.data ?? {};
  return (
    <section className="ai-answer" aria-label={t('ai.answer.label')}>
      {text(data.body) && <p className="ai-answer-body">{text(data.body)}</p>}
      <Citations data={data} />
      <div>
        <Pill tone="primary">{t('ai.answer.pending')}</Pill>
      </div>
    </section>
  );
}
