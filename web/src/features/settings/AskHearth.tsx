import { useState } from 'react';
import { useAiFeatures } from '../../api/ai';
import { AiAction } from '../../components/ai/AiAction';
import { AiAnswer } from '../../components/ai/AiAnswer';
import { Card, Field } from '../../components';
import { t } from '../../i18n';

/** The server's limits. */
const MIN_QUESTION = 3;
const MAX_QUESTION = 500;

/** "Ask Hearth" at the top of the drafts inbox (S340): a question about the family's own records.
 * AI looks things up with Hearth's read tools and answers with the records it used; the answer
 * shows here and waits in the inbox below like any draft. Nothing changes. Renders nothing unless
 * Ask Hearth is on. */
export function AskHearth() {
  const { isOn } = useAiFeatures();
  const [question, setQuestion] = useState('');
  const [draftId, setDraftId] = useState<string | null>(null);
  if (!isOn('ask_hearth')) return null;
  const q = question.trim();
  return (
    <Card title={t('ai.askTitle')} style={{ marginBottom: 16 }}>
      <div className="stack">
        <Field
          label={t('ai.askLabel')}
          hint={t('ai.askHint')}
          placeholder={t('ai.askPlaceholder')}
          value={question}
          maxLength={MAX_QUESTION}
          onChange={(e) => setQuestion(e.target.value)}
        />
        <AiAction
          feature="ask_hearth"
          input={{ question: q }}
          label={t('ai.ask')}
          variant="primary"
          size="normal"
          disabled={q.length < MIN_QUESTION}
          onDone={(r) => setDraftId(r.draftIds[0] ?? null)}
        />
        {draftId && <AiAnswer draftId={draftId} />}
      </div>
    </Card>
  );
}
