import { useState } from 'react';
import { call } from '../../api/call';
import { t } from '../../i18n';

/** Typed work (rich-text editing arrives with the typed-work editor step). */
export function TypedEditor({
  submissionId,
  initial,
  disabled,
}: {
  submissionId: string;
  initial: string;
  disabled?: boolean;
}) {
  const [text, setText] = useState(initial);
  return (
    <div className="field">
      <label htmlFor="typed">{t('student.typedLabel')}</label>
      <textarea
        id="typed"
        className="input"
        rows={7}
        value={text}
        disabled={disabled}
        onChange={(e) => setText(e.target.value)}
        onBlur={() => void call('submission.saveDraft', { id: submissionId, textBody: text })}
      />
    </div>
  );
}
