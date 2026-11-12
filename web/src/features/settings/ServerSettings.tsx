import { useEffect, useState } from 'react';
import { isTauri } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Field } from '../../components';
import { t } from '../../i18n';

interface Status {
  enabled: boolean;
  port: number;
  urls: string[];
}

/** Settings → Household server: lets tablets and other computers at home open Hearth. */
export function ServerSettings() {
  const desktop = isTauri();
  const status = useCommand<Status>('server.status', {}, { enabled: desktop });
  const enable = useMutationCommand('server.enableHousehold', ['server.']);
  const disable = useMutationCommand('server.disableHousehold', ['server.']);
  const [port, setPort] = useState('8737');
  useEffect(() => {
    if (status.data) setPort(String(status.data.port));
  }, [status.data]);
  if (!desktop) {
    return (
      <Card title={t('server.title')}>
        <p>{t('server.alreadyServer', { origin: window.location.origin })}</p>
      </Card>
    );
  }
  const s = status.data;
  const error = enable.error ?? disable.error;
  return (
    <Card title={t('server.title')}>
      <p className="small muted">{t('server.body')}</p>
      <p role="status">
        <strong>{s?.enabled ? t('server.on') : t('server.off')}</strong>
      </p>
      {s?.enabled && s.urls.length > 0 && (
        <>
          <p className="small">{t('server.openAt')}</p>
          <ul className="plain-list">
            {s.urls.map((u) => (
              <li key={u}>
                <code>{u}</code>
              </li>
            ))}
          </ul>
        </>
      )}
      <div className="row wrap">
        <Field
          label={t('server.port')}
          type="number"
          min={1024}
          max={65535}
          value={port}
          disabled={s?.enabled}
          onChange={(e) => setPort(e.target.value)}
        />
        {s?.enabled ? (
          <Button onClick={() => disable.mutate({})}>{t('server.turnOff')}</Button>
        ) : (
          <Button variant="primary" onClick={() => enable.mutate({ port: Number(port) })}>
            {t('server.turnOn')}
          </Button>
        )}
      </div>
      {error && <p className="error">{error.message}</p>}
      <p className="small muted">{t('server.note')}</p>
    </Card>
  );
}
