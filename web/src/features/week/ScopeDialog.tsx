import { useCallback, useRef, useState } from 'react';
import { Button, Dialog } from '../../components';
import { t } from '../../i18n';
import type { Scope } from './PlannerBoard';
import type { Occurrence } from './types';

/** "Which blocks?" for recurring moves. Returns the dialog element and an async asker. */
export function useScopeDialog() {
  const [pending, setPending] = useState<Occurrence | null>(null);
  const resolver = useRef<((s: Scope | null) => void) | null>(null);
  const request = useCallback(
    (occ: Occurrence) =>
      new Promise<Scope | null>((resolve) => {
        resolver.current = resolve;
        setPending(occ);
      }),
    [],
  );
  const finish = useCallback((s: Scope | null) => {
    resolver.current?.(s);
    resolver.current = null;
    setPending(null);
  }, []);
  const cancel = useCallback(() => finish(null), [finish]);
  const dialog = (
    <Dialog
      open={pending !== null}
      title={t('week.scopeTitle')}
      onClose={cancel}
      actions={
        <>
          <Button onClick={cancel}>{t('common.cancel')}</Button>
          <Button onClick={() => finish('all')}>{t('week.scopeAll')}</Button>
          <Button onClick={() => finish('following')}>{t('week.scopeFollowing')}</Button>
          <Button variant="primary" onClick={() => finish('this')}>
            {t('week.scopeThis')}
          </Button>
        </>
      }
    >
      <p style={{ margin: 0 }}>{t('week.scopeBody', { title: pending?.title ?? '' })}</p>
    </Dialog>
  );
  return { dialog, request };
}
