import { useState } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { useNavigate } from 'react-router';
import { call, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import { useSession } from '../../app/session';
import { Button, Card, EmptyState, Field } from '../../components';
import { t } from '../../i18n';
import { shortDate } from '../../lib/time';
import { saveFile, type FilePayload } from '../../lib/download';

interface Consent {
  id: string;
  kind: string;
  version: string;
  subjectId: string | null;
  grantedBy: string | null;
  grantedAt: string;
  detailJson: string;
}

/** `/settings/privacy`: what you agreed to, download everything, delete everything. */
export function PrivacySettings() {
  const consents = useCommand<Consent[]>('privacy.consents', {});
  const name = useSession().data?.me?.household.name ?? '';
  const qc = useQueryClient();
  const navigate = useNavigate();
  const [confirm, setConfirm] = useState('');
  const [error, setError] = useState<string | null>(null);
  const download = async () => {
    try {
      saveFile(await call<FilePayload>('export.json', {}));
    } catch (err) {
      setError((err as ApiError).message);
    }
  };
  const remove = async () => {
    try {
      await call('privacy.deleteHousehold', { confirm });
      await qc.invalidateQueries();
      navigate('/login', { replace: true });
    } catch (err) {
      setError((err as ApiError).message);
    }
  };
  return (
    <>
      <Card title={t('privacy.consentsTitle')}>
        <p className="small muted">{t('privacy.consentsBody')}</p>
        {consents.data && consents.data.length === 0 && <EmptyState>{t('privacy.none')}</EmptyState>}
        <ul className="plain-list">
          {(consents.data ?? []).map((c) => (
            <li key={c.id}>
              <span className="strong">{t(`privacy.kind_${c.kind}`)}</span>{' '}
              <span className="small muted">
                {t('privacy.when', { date: shortDate(c.grantedAt.slice(0, 10)), version: c.version })}
              </span>
            </li>
          ))}
        </ul>
      </Card>
      <Card title={t('privacy.downloadTitle')}>
        <p className="small muted">{t('privacy.downloadBody')}</p>
        <Button onClick={() => void download()}>{t('privacy.download')}</Button>
      </Card>
      <Card title={t('privacy.deleteTitle')}>
        <p className="small">{t('privacy.deleteBody')}</p>
        <Field
          label={t('privacy.typeName', { name })}
          value={confirm}
          onChange={(e) => setConfirm(e.target.value)}
          autoComplete="off"
        />
        <Button
          variant="danger"
          disabled={confirm.trim() === '' || confirm.trim() !== name.trim()}
          onClick={() => void remove()}
        >
          {t('privacy.delete')}
        </Button>
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
      </Card>
    </>
  );
}
