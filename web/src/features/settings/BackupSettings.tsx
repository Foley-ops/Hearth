import { useEffect, useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Dialog, EmptyState, Field, useToast } from '../../components';
import { t } from '../../i18n';

export interface BackupInfo {
  id: string;
  createdAt: string;
  reason: 'daily' | 'manual' | 'before-restore';
  schemaVersion: number;
  bytes: number;
  counts: Record<string, number>;
}

export interface BackupList {
  dir: string;
  keepDaily: number;
  last: BackupInfo | null;
  backups: BackupInfo[];
}

interface Preview {
  backup: BackupInfo;
  changes: Record<string, [number, number]>;
  canRestore: boolean;
  problem: string | null;
}

/** "6:00 AM" today, otherwise "Nov 11, 6:00 AM". */
export function backupTime(iso: string, now = new Date()): string {
  const d = new Date(iso);
  const time = d.toLocaleTimeString('en-US', { hour: 'numeric', minute: '2-digit' });
  return d.toDateString() === now.toDateString()
    ? time
    : `${d.toLocaleDateString('en-US', { month: 'short', day: 'numeric' })}, ${time}`;
}

const size = (b: number) =>
  b > 1_048_576 ? `${(b / 1_048_576).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1024))} KB`;

function RestoreDialog({ id, onClose }: { id: string; onClose: () => void }) {
  const toast = useToast();
  const preview = useCommand<Preview>('backup.restorePreview', { id });
  const [busy, setBusy] = useState(false);
  const p = preview.data;
  const restore = async () => {
    setBusy(true);
    try {
      await call('backup.restore', { id });
      toast.show(t('backup.restored'));
      window.location.reload();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
      setBusy(false);
    }
  };
  return (
    <Dialog open title={t('backup.restoreTitle')} onClose={onClose}>
      {!p ? (
        <p>{t('common.loading')}</p>
      ) : (
        <>
          <p>{t('backup.restoreBody', { when: backupTime(p.backup.createdAt) })}</p>
          <table className="simple-table">
            <thead>
              <tr>
                <th scope="col">{t('export.table')}</th>
                <th scope="col">{t('backup.now')}</th>
                <th scope="col">{t('backup.inBackup')}</th>
              </tr>
            </thead>
            <tbody>
              {Object.entries(p.changes).map(([table, [now, then]]) => (
                <tr key={table} className={now !== then ? 'changed' : undefined}>
                  <td>{table}</td>
                  <td>{now}</td>
                  <td>{then}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {p.problem && <p className="error">{p.problem}</p>}
          <div className="dialog-actions">
            <Button onClick={onClose}>{t('common.cancel')}</Button>
            <Button variant="danger" disabled={!p.canRestore || busy} onClick={() => void restore()}>
              {t('backup.restore')}
            </Button>
          </div>
        </>
      )}
    </Dialog>
  );
}

/** Settings → Backup. */
export function BackupSettings() {
  const list = useCommand<BackupList>('backup.list', {});
  const now = useMutationCommand('backup.now', ['backup.']);
  const configure = useMutationCommand('backup.configure', ['backup.']);
  const [dir, setDir] = useState('');
  const [keep, setKeep] = useState('14');
  const [restoring, setRestoring] = useState<string | null>(null);
  useEffect(() => {
    if (list.data) {
      setDir(list.data.dir);
      setKeep(String(list.data.keepDaily));
    }
  }, [list.data]);
  return (
    <>
      <Card title={t('backup.title')}>
        <p className="small muted">{t('backup.body')}</p>
        <form
          className="form-grid"
          onSubmit={(e) => {
            e.preventDefault();
            configure.mutate({ dir, keepDaily: Number(keep) });
          }}
        >
          <Field label={t('backup.dir')} value={dir} onChange={(e) => setDir(e.target.value)} />
          <Field
            label={t('backup.keep')}
            type="number"
            min={1}
            max={365}
            value={keep}
            onChange={(e) => setKeep(e.target.value)}
          />
          <div className="row">
            <Button type="submit">{t('common.save')}</Button>
            {configure.isSuccess && <span className="small ok-text">{t('backup.savedSettings')}</span>}
          </div>
        </form>
        {configure.error && <p className="error">{configure.error.message}</p>}
      </Card>
      <Card
        title={t('backup.history')}
        actions={
          <Button variant="primary" disabled={now.isPending} onClick={() => now.mutate({})}>
            {now.isPending ? t('backup.working') : t('backup.backUpNow')}
          </Button>
        }
      >
        {list.data && list.data.backups.length === 0 && <EmptyState>{t('backup.none')}</EmptyState>}
        <ul className="plain-list">
          {(list.data?.backups ?? []).map((b) => (
            <li key={b.id} className="backup-row">
              <span>
                <strong>{backupTime(b.createdAt)}</strong> · {t(`backup.reason_${b.reason.replace('-', '_')}`)} ·{' '}
                {size(b.bytes)}
              </span>
              <Button
                size="small"
                onClick={() => setRestoring(b.id)}
                aria-label={t('backup.restoreFrom', { when: backupTime(b.createdAt) })}
              >
                {t('backup.restoreEllipsis')}
              </Button>
            </li>
          ))}
        </ul>
      </Card>
      {restoring && <RestoreDialog id={restoring} onClose={() => setRestoring(null)} />}
    </>
  );
}
