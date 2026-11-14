import { useState } from 'react';
import { useAiFeatures } from '../../api/ai';
import { useCommand } from '../../api/hooks';
import { SelectField } from '../../components';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import type { Rubric } from '../gradebook/types';
import type { SubmissionDetail } from '../student/AssignmentDetail';

/** "Suggest feedback (AI)" on turned-in typed work (S334): rubric-aligned comments with quotes and a
 * suggested score, sent to the drafts inbox. Renders nothing unless `writing_feedback` is on and
 * there is typed work. The grade form is never touched: the guardian sets the grade. */
export function WritingFeedbackAction({ sub }: { sub: SubmissionDetail }) {
  const { isOn } = useAiFeatures();
  if (!isOn('writing_feedback') || !sub.textBody?.trim() || sub.status === 'draft') return null;
  return <Picker sub={sub} />;
}

/** The household's rubrics (`rubric.list`), defaulting to the one attached to the assignment. */
function Picker({ sub }: { sub: SubmissionDetail }) {
  const rubrics = useCommand<Rubric[]>('rubric.list', {});
  const [picked, setPicked] = useState<string | null>(null);
  const list = rubrics.data ?? [];
  if (!rubrics.data) return null;
  if (list.length === 0) return <p className="small muted">{t('review.needRubric')}</p>;
  const attached = list.find((r) => r.id === sub.assignment.rubricId)?.id;
  const rubricId = picked ?? attached ?? list[0].id;
  return (
    <div className="row wrap">
      <SelectField label={t('review.rubric')} value={rubricId} onChange={(e) => setPicked(e.target.value)}>
        {list.map((r) => (
          <option key={r.id} value={r.id}>
            {r.title}
          </option>
        ))}
      </SelectField>
      <AiAction feature="writing_feedback" input={{ submissionId: sub.id, rubricId }} label={t('review.feedbackAI')} />
    </div>
  );
}
