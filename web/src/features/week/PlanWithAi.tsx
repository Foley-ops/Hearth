import { useState } from 'react';
import { useAiFeatures } from '../../api/ai';
import type { Student } from '../../api/types';
import { AiAction } from '../../components/ai/AiAction';
import { Button, Card } from '../../components';
import { t } from '../../i18n';
import { addDays, mondayOf, weekTitle } from '../../lib/time';
import { PlanDialog, type PlanKind } from './PlanDialog';
import { WeekPlanDiff } from './WeekPlanDiff';

/** The week a plan is drafted for: the week on screen when it is still ahead, else next week. */
export function planTarget(monday: string, today: string): string {
  const thisWeek = mondayOf(today);
  return monday > thisWeek ? monday : addDays(thisWeek, 7);
}

/** "Plan with AI" in the week planner's side column: drafts next week's blocks as a diff the
 * guardian accepts or discards here (S322), and opens the planning forms (a project, S324; a unit
 * study, S325; an outing, S326; a day rhythm, S345).
 * Renders nothing unless one of these features is on for this person, so the planner is unchanged
 * when AI is off. */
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
  const [form, setForm] = useState<PlanKind | null>(null);
  const weekPlan = isOn('week_plan');
  const project = isOn('project_plan');
  const unit = isOn('unit_study');
  const outing = isOn('outing_plan');
  const rhythm = isOn('rhythm_helper');
  if (!weekPlan && !project && !unit && !outing && !rhythm) return null;
  const target = planTarget(monday, today);
  return (
    <Card title={t('week.planWithAi')}>
      <div className="stack">
        {weekPlan && (
          <AiAction
            feature="week_plan"
            input={{ weekStart: target }}
            label={t('week.weekPlanAI', { week: weekTitle(target) })}
          />
        )}
        {project && (
          <div>
            <Button size="small" onClick={() => setForm('project')}>
              {t('week.projectAI')}
            </Button>
          </div>
        )}
        {unit && (
          <div>
            <Button size="small" onClick={() => setForm('unit')}>
              {t('week.unitStudyAI')}
            </Button>
          </div>
        )}
        {outing && (
          <div>
            <Button size="small" onClick={() => setForm('outing')}>
              {t('week.outingAI')}
            </Button>
          </div>
        )}
        {rhythm && (
          <div>
            <Button size="small" onClick={() => setForm('rhythm')}>
              {t('week.rhythmAI')}
            </Button>
          </div>
        )}
        {weekPlan && <WeekPlanDiff monday={target} tz={tz} students={students} inbox={inbox} />}
      </div>
      {form && (
        <PlanDialog kind={form} monday={target} today={today} students={students} onClose={() => setForm(null)} />
      )}
    </Card>
  );
}
