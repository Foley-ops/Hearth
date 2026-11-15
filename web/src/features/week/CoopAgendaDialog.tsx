import { useState } from 'react';
import { Button, Dialog, Field, SelectField } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { AiPrivacyHint } from '../../components/ai/AiPrivacyHint';
import { t } from '../../i18n';
import { dayName, shortDate, timeRange, zoned } from '../../lib/time';
import type { Category } from '../settings/CategoriesSettings';
import type { Occurrence } from './types';

/** The server's limits. */
const MAX_TOPIC = 200;
const MAX_AGES = 80;
const MIN_MINUTES = 15;
const MAX_MINUTES = 240;

/** "Co-op agenda (AI)" (S338): a topic, how long and for which ages, and optionally one of this
 * view's co-op sessions. The agenda waits in the guardian's drafts inbox; the model sees the
 * session's title, never its notes or students. */
export function CoopAgendaDialog({
  occurrences,
  categories,
  tz,
  onClose,
}: {
  occurrences: Occurrence[];
  categories: Category[];
  tz: string;
  onClose: () => void;
}) {
  const coopIds = new Set(categories.filter((c) => c.kind === 'coop').map((c) => c.id));
  const sessions = occurrences.filter((o) => o.categoryId && coopIds.has(o.categoryId) && o.source === 'local');
  const [picked, setPicked] = useState('');
  const [topic, setTopic] = useState('');
  const [minutes, setMinutes] = useState('');
  const [ages, setAges] = useState('');
  const key = (o: Occurrence) => `${o.blockId}|${o.occurrenceStart}`;
  const session = sessions.find((o) => key(o) === picked);
  const n = minutes.trim() === '' ? null : Number(minutes);
  const minutesError =
    n !== null && !(Number.isInteger(n) && n >= MIN_MINUTES && n <= MAX_MINUTES)
      ? t('week.coopMinutesError')
      : undefined;
  const input: Record<string, unknown> = { topic: topic.trim() };
  if (session) input.blockId = session.blockId;
  if (n !== null && !minutesError) input.minutes = n;
  if (ages.trim()) input.ages = ages.trim();
  const label = (o: Occurrence) => {
    const day = zoned(o.start, tz).date;
    return `${o.title} · ${dayName(day)} ${shortDate(day)}, ${timeRange(o.start, o.durationMin, tz)}`;
  };
  return (
    <Dialog
      open
      title={t('week.coopTitle')}
      onClose={onClose}
      actions={<Button onClick={onClose}>{t('common.close')}</Button>}
    >
      <div className="stack">
        <SelectField
          label={t('week.coopSession')}
          value={picked}
          onChange={(e) => {
            setPicked(e.target.value);
            const o = sessions.find((x) => key(x) === e.target.value);
            if (o && minutes.trim() === '') setMinutes(String(o.durationMin));
          }}
        >
          <option value="">{t('week.coopNoSession')}</option>
          {sessions.map((o) => (
            <option key={key(o)} value={key(o)}>
              {label(o)}
            </option>
          ))}
        </SelectField>
        <Field
          label={t('week.coopTopic')}
          hint={<AiPrivacyHint text={topic} />}
          value={topic}
          maxLength={MAX_TOPIC}
          onChange={(e) => setTopic(e.target.value)}
        />
        <div className="row wrap">
          <Field
            label={t('week.coopMinutes')}
            type="number"
            min={MIN_MINUTES}
            max={MAX_MINUTES}
            value={minutes}
            placeholder="60"
            error={minutesError}
            onChange={(e) => setMinutes(e.target.value)}
          />
          <Field
            label={t('week.coopAges')}
            value={ages}
            maxLength={MAX_AGES}
            placeholder={t('week.coopAgesPlaceholder')}
            onChange={(e) => setAges(e.target.value)}
          />
        </div>
        <AiAction
          feature="coop_agenda"
          input={input}
          label={t('week.coopAgendaAI')}
          variant="primary"
          size="normal"
          disabled={!topic.trim() || !!minutesError}
        />
      </div>
    </Dialog>
  );
}
