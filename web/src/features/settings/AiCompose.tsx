import { useState } from 'react';
import { VoiceTypingButton, appendWords } from '../a11y/VoiceTypingButton';
import { useAiFeatures } from '../../api/ai';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { AiAction } from '../../components/ai/AiAction';
import { AiPrivacyHint } from '../../components/ai/AiPrivacyHint';
import { Card, Checkbox, Field, SelectField, TextAreaField } from '../../components';
import { t } from '../../i18n';

/** Who a message is for (the server's list too). */
const TO = ['tutor', 'coop', 'school', 'relative', 'other'] as const;
type To = (typeof TO)[number];
/** The server's limits. */
const MAX_ABOUT = 500;
const MAX_NAME = 80;

/** "Write with AI" at the top of the drafts inbox (S338): a message to a tutor, the co-op, a school
 * or a relative, optionally about a student and how their term is going. The draft waits in the
 * inbox below; Hearth sends nothing. The recipient's name stays on this computer: code puts it into
 * the greeting. Renders nothing unless message drafts are on. */
export function AiCompose() {
  const { isOn } = useAiFeatures();
  const on = isOn('message_draft');
  const students = useCommand<Student[]>('student.list', {}, { enabled: on });
  const [to, setTo] = useState<To>('tutor');
  const [toLabel, setToLabel] = useState('');
  const [about, setAbout] = useState('');
  const [studentId, setStudentId] = useState('');
  const [includeProgress, setIncludeProgress] = useState(false);
  if (!on) return null;
  const active = (students.data ?? []).filter((s) => !s.archived);
  const input: Record<string, unknown> = { to, about: about.trim(), includeProgress: !!studentId && includeProgress };
  if (toLabel.trim()) input.toLabel = toLabel.trim();
  if (studentId) input.studentId = studentId;
  return (
    <Card title={t('ai.compose.title')} style={{ marginBottom: 16 }}>
      <div className="stack">
        <div className="row wrap">
          <SelectField label={t('ai.compose.to')} value={to} onChange={(e) => setTo(e.target.value as To)}>
            {TO.map((x) => (
              <option key={x} value={x}>
                {t(`ai.compose.to_${x}`)}
              </option>
            ))}
          </SelectField>
          <Field
            label={t('ai.compose.name')}
            value={toLabel}
            maxLength={MAX_NAME}
            onChange={(e) => setToLabel(e.target.value)}
          />
        </div>
        <TextAreaField
          label={t('ai.compose.about')}
          hint={<AiPrivacyHint text={about} />}
          value={about}
          maxLength={MAX_ABOUT}
          rows={3}
          onChange={(e) => setAbout(e.target.value)}
        />
        <VoiceTypingButton field="message" onText={(w) => setAbout((a) => appendWords(a, w).slice(0, MAX_ABOUT))} />
        <div className="row wrap">
          <SelectField
            label={t('ai.compose.student')}
            value={studentId}
            onChange={(e) => {
              setStudentId(e.target.value);
              if (!e.target.value) setIncludeProgress(false);
            }}
          >
            <option value="">{t('ai.compose.noStudent')}</option>
            {active.map((s) => (
              <option key={s.id} value={s.id}>
                {s.displayName}
              </option>
            ))}
          </SelectField>
          <div className="field">
            <Checkbox
              label={t('ai.compose.includeProgress')}
              checked={includeProgress}
              disabled={!studentId}
              aria-describedby="ai-compose-progress-hint"
              onChange={(e) => setIncludeProgress(e.target.checked)}
            />
            <span id="ai-compose-progress-hint" className="hint">
              {t('ai.compose.includeProgressHint')}
            </span>
          </div>
        </div>
        <AiAction
          feature="message_draft"
          input={input}
          label={t('ai.draftMessage')}
          variant="primary"
          size="normal"
          disabled={!about.trim()}
        />
      </div>
    </Card>
  );
}
