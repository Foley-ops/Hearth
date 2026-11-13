import { useState } from 'react';
import { Link } from 'react-router';
import { useAiFeatures } from '../../api/ai';
import { useCommand, useHouseholdToday } from '../../api/hooks';
import { Button, Checkbox, Dialog, Field, SelectField } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import type { Term } from '../settings/TermsSettings';

/** The term to plan by default: the one going on today, else the next one (as the server picks
 * when no term is named). Terms that have ended can't be planned. */
export function openTerms(terms: Term[], today: string): Term[] {
  return terms.filter((x) => x.endDate > today).sort((a, b) => a.startDate.localeCompare(b.startDate));
}

/** "Draft a syllabus (AI)": a term (guardians pick; a co-teacher, who can't list terms, gets the
 * current or next one), the card's pace, and optionally weekly blocks. The answer waits in the
 * guardian's drafts inbox; nothing changes until a guardian accepts it. */
export function SyllabusDialog({
  textbookId,
  pace,
  unit,
  onClose,
}: {
  textbookId: string;
  pace: number;
  /** The pace's unit, plural ("sections"). */
  unit: string;
  onClose: () => void;
}) {
  const { inbox: guardian } = useAiFeatures();
  const today = useHouseholdToday();
  const terms = useCommand<Term[]>('term.list', {}, { enabled: guardian });
  const household = useCommand<{ dayStart?: string }>('household.get', {}, { staleTime: 300_000 });
  const open = openTerms(terms.data ?? [], today);
  const [termId, setTermId] = useState<string | null>(null);
  const chosen = termId ?? open[0]?.id ?? '';
  const [blocks, setBlocks] = useState(false);
  const [startTime, setStartTime] = useState<string | null>(null);
  const [minutes, setMinutes] = useState('45');
  const time = startTime ?? household.data?.dayStart ?? '09:00';
  const mins = Number(minutes);
  const minutesOk = Number.isInteger(mins) && mins >= 5 && mins <= 240;
  const noTerm = guardian && terms.isSuccess && open.length === 0;
  const input: Record<string, unknown> = {
    textbookId,
    ...(guardian ? { termId: chosen } : {}),
    pace,
    ...(blocks ? { block: { startTime: time, durationMin: mins } } : {}),
  };
  return (
    <Dialog
      open
      title={t('books.syllabusTitle')}
      onClose={onClose}
      actions={<Button onClick={onClose}>{t('common.close')}</Button>}
    >
      <div className="stack">
        <p className="small muted">{t('books.syllabusHint')}</p>
        {guardian ? (
          noTerm ? (
            <p role="alert">
              {t('books.syllabusNoTerm')} <Link to="/settings/terms">{t('books.syllabusTermsLink')}</Link>
            </p>
          ) : (
            <SelectField
              label={t('books.syllabusTerm')}
              value={chosen}
              onChange={(e) => setTermId(e.target.value)}
              disabled={!terms.isSuccess}
            >
              {open.map((x) => (
                <option key={x.id} value={x.id}>
                  {x.name}
                </option>
              ))}
            </SelectField>
          )
        ) : (
          <p className="small">{t('books.syllabusCurrentTerm')}</p>
        )}
        <p className="small">
          {t('books.pace')}: {t('books.perWeek', { n: pace, unit })}
        </p>
        <Checkbox label={t('books.syllabusBlocks')} checked={blocks} onChange={(e) => setBlocks(e.target.checked)} />
        {blocks && (
          <div className="row wrap">
            <Field
              label={t('books.syllabusTime')}
              type="time"
              value={time}
              onChange={(e) => setStartTime(e.target.value)}
            />
            <Field
              label={t('books.syllabusMinutes')}
              type="number"
              min={5}
              max={240}
              value={minutes}
              onChange={(e) => setMinutes(e.target.value)}
              error={minutesOk ? undefined : t('books.syllabusMinutesRange')}
            />
          </div>
        )}
        {!noTerm && (
          <AiAction
            feature="syllabus"
            input={input}
            label={t('books.syllabusGo')}
            variant="primary"
            size="normal"
            disabled={(guardian && !chosen) || (blocks && (!minutesOk || !time))}
          />
        )}
      </div>
    </Dialog>
  );
}
