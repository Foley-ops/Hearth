import { useQueryClient } from '@tanstack/react-query';
import { attachmentUrl, call, upload, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { Button, useToast } from '../../components';
import { t } from '../../i18n';
import type { Attachment } from '../student/AssignmentDetail';
import type { Task } from './types';

/** One compliance task: attach proof (e.g. a delivery receipt), then mark it done. */
export function TaskEvidence({ task, label }: { task: Task; label: string }) {
  const qc = useQueryClient();
  const toast = useToast();
  const files = useCommand<Attachment[]>('attachment.list', { ownerType: 'compliance_task', ownerId: task.id });
  const done = task.status === 'done';
  const refresh = () => qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('compliance.') });
  const markDone = async () => {
    try {
      const evidence = (files.data ?? []).map((f) => ({ attachmentId: f.id, name: f.originalName }));
      await call('compliance.completeTask', { id: task.id, evidence });
      await refresh();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <div className={done ? 'task-row done' : 'task-row'}>
      <span className="strong">{label}</span>
      <span className="small">{done ? t('compliance.taskDone') : t('compliance.taskOpen')}</span>
      {(files.data ?? []).map((f) => (
        <a key={f.id} className="file-chip" href={attachmentUrl(f.id)} target="_blank" rel="noreferrer">
          {f.originalName ?? f.mime}
        </a>
      ))}
      {!done && (
        <>
          <label className="btn btn-small">
            {t('compliance.attachProof')}
            <span className="visually-hidden"> {t('compliance.forTask', { label })}</span>
            <input
              className="visually-hidden"
              type="file"
              accept="image/*,application/pdf"
              onChange={async (e) => {
                const f = e.target.files?.[0];
                if (!f) return;
                try {
                  await upload('compliance_task', task.id, f, f.name);
                  await files.refetch();
                } catch (err) {
                  toast.show((err as ApiError).message, { tone: 'error' });
                }
              }}
            />
          </label>
          <Button
            size="small"
            variant="primary"
            onClick={() => void markDone()}
            aria-label={t('compliance.markDoneFor', { label })}
          >
            {t('compliance.markDone')}
          </Button>
        </>
      )}
    </div>
  );
}
