import { useQueryClient, type QueryClient } from '@tanstack/react-query';
import { call, type ApiError } from '../../api/call';
import { useToast } from '../../components';
import { t } from '../../i18n';
import { zonedToUtc } from '../../lib/time';
import type { Category } from '../settings/CategoriesSettings';
import type { TrayItem } from './Tray';

type Toast = ReturnType<typeof useToast>;

/** Refetch everything the planner and Today show after blocks were added or removed. */
export const refreshPlanner = (qc: QueryClient) =>
  qc.invalidateQueries({
    predicate: (q) => ['schedule.', 'today.'].some((p) => String(q.queryKey[0]).startsWith(p)),
  });

/** The toast's Undo for blocks just created (a tray placement, Add block, a rhythm's Apply, an
 * accepted `log` or `create` schedule draft): each is deleted with `schedule.deleteBlock {undo: true}`,
 * which removes it outright even when it is marked done (a logged block is), so nothing of it stays
 * on Progress (ADR-170). A lesson or assignment whose block is deleted goes back to the Unscheduled
 * tray. */
export function undoCreated(ids: string[], qc: QueryClient, toast: Toast) {
  return {
    label: t('common.undo'),
    onClick: () =>
      void (async () => {
        try {
          for (const id of ids) await call('schedule.deleteBlock', { id, undo: true });
        } catch (err) {
          toast.show((err as ApiError).message, { tone: 'error' });
        }
        await refreshPlanner(qc);
      })(),
  };
}

/** One step that takes back a change of an accepted plan (`draft.accept`'s batch `result.undo`). */
export interface UndoStep {
  command: string;
  data: unknown;
}

/** The commands a plan's undo may run: deleting a block it added, moving a block it moved back. */
const UNDO_COMMANDS = ['schedule.deleteBlock', 'schedule.moveOccurrence'];

/** The undo steps of an accepted batch draft's result, when there are any (anything else: none). */
export function batchUndo(result: unknown): UndoStep[] {
  const undo = (result as { undo?: unknown } | null | undefined)?.undo;
  if (!Array.isArray(undo)) return [];
  return undo.filter(
    (s): s is UndoStep => typeof s === 'object' && s !== null && UNDO_COMMANDS.includes((s as UndoStep).command),
  );
}

/** The toast's Undo for an accepted week plan: the server's steps, newest first, so each block it
 * added is deleted and each block it moved goes back (ADR-158). */
export function undoBatch(steps: UndoStep[], qc: QueryClient, toast: Toast) {
  return {
    label: t('common.undo'),
    onClick: () =>
      void (async () => {
        try {
          for (const s of steps) await call(s.command, s.data);
        } catch (err) {
          toast.show((err as ApiError).message, { tone: 'error' });
        }
        await refreshPlanner(qc);
      })(),
  };
}

/** Put a tray item on the planner at `startMin` on `day` (a drop or the keyboard's Schedule…):
 * a block linked to it in its student's lane, with Undo. */
export function usePlaceTrayItem(categories: Category[], tz: string) {
  const qc = useQueryClient();
  const toast = useToast();
  return async (item: TrayItem, day: string, startMin: number) => {
    const category = categories.find((c) => c.studentId === item.studentId && c.kind === 'academic');
    if (!category) return;
    try {
      const b = await call<{ id: string }>('schedule.createBlock', {
        title: item.title,
        categoryId: category.id,
        startAt: zonedToUtc(day, startMin, tz),
        durationMin: item.minutes,
        studentIds: [item.studentId],
        ...(item.kind === 'lesson' ? { lessonId: item.id } : { assignmentId: item.id }),
      });
      toast.show(t('week.placed', { title: item.title }), {
        ...(b?.id ? { action: undoCreated([b.id], qc, toast) } : {}),
      });
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
    }
  };
}
