import { useAiFeatures } from '../../api/ai';
import type { Student } from '../../api/types';
import { AiAction } from '../../components/ai/AiAction';
import { Card } from '../../components';
import { t } from '../../i18n';
import { addDays, mondayOf, weekTitle } from '../../lib/time';
import { WeekPlanDiff } from './WeekPlanDiff';

/** The week a plan is drafted for: the week on screen when it is still ahead, else next week. */
export function planTarget(monday: string, today: string): string {
  const thisWeek = mondayOf(today);
  return monday > thisWeek ? monday : addDays(thisWeek, 7);
}

/** "Plan with AI" in the week planner's side column (S322): drafts next week's blocks as a diff
 * the guardian accepts or discards here. Renders nothing unless the week plan feature is on for
 * this person, so the planner is unchanged when AI is off. */
export function PlanWithAi({
  monday,
  today,
  tz,
  students,
}: {
  monday: string;
  today: string;
  tz: string;
  students: Student[];
}) {
  const { isOn, inbox } = useAiFeatures();
  if (!isOn('week_plan')) return null;
  const target = planTarget(monday, today);
  return (
    <Card title={t('week.planWithAi')}>
      <AiAction
        feature="week_plan"
        input={{ weekStart: target }}
        label={t('week.weekPlanAI', { week: weekTitle(target) })}
      />
      <WeekPlanDiff monday={target} tz={tz} students={students} inbox={inbox} />
    </Card>
  );
}
