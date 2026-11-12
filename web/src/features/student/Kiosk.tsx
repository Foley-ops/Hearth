import { listen } from '@tauri-apps/api/event';
import { useEffect, useState, type FormEvent } from 'react';
import { call, isTauri, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Avatar, Button, Dialog, Field, useToast } from '../../components';
import { t } from '../../i18n';

/** True inside a desktop student window (kiosk mode). */
export function isKiosk(): boolean {
  return typeof window !== 'undefined' && (window as { __HEARTH_KIOSK__?: boolean }).__HEARTH_KIOSK__ === true;
}

/** Listen to a desktop event; does nothing in a browser. */
export function useDesktopEvent(name: string, on: () => void) {
  useEffect(() => {
    if (!isTauri()) return;
    let stop: (() => void) | undefined;
    let gone = false;
    void listen(name, () => on()).then((un) => (gone ? un() : (stop = un)));
    return () => {
      gone = true;
      stop?.();
    };
  }, [name, on]);
}

/** In a kiosk window, closing asks for a guardian password. */
export function KioskUnlock() {
  const [open, setOpen] = useState(false);
  const [password, setPassword] = useState('');
  const [error, setError] = useState<string | null>(null);
  useDesktopEvent('kiosk-unlock', () => setOpen(true));
  const cancel = () => {
    setOpen(false);
    setPassword('');
    setError(null);
    void call('kiosk.cancel', {}).catch(() => undefined);
  };
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    try {
      await call('kiosk.leave', { password });
    } catch (err) {
      setError((err as ApiError).message);
      setPassword('');
    }
  };
  return (
    <Dialog open={open} title={t('kiosk.title')} onClose={cancel}>
      <form className="auth-form" onSubmit={(e) => void submit(e)}>
        <p>{t('kiosk.body')}</p>
        <Field
          label={t('kiosk.password')}
          type="password"
          autoComplete="current-password"
          value={password}
          onChange={(e) => setPassword(e.target.value)}
          error={error ?? undefined}
          autoFocus
        />
        <div className="dialog-actions">
          <Button onClick={cancel}>{t('kiosk.stay')}</Button>
          <Button type="submit" variant="primary" disabled={!password}>
            {t('kiosk.leave')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** Guardian: menu "Open student window…" → pick a student → a locked window opens. */
export function OpenStudentWindow() {
  const [open, setOpen] = useState(false);
  const toast = useToast();
  useDesktopEvent('menu-open-student-window', () => setOpen(true));
  const students = useCommand<Student[]>('student.list', {}, { enabled: open });
  const pick = async (s: Student) => {
    try {
      await call('kiosk.open', { studentId: s.id });
      setOpen(false);
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <Dialog open={open} title={t('kiosk.openTitle')} onClose={() => setOpen(false)}>
      <p>{t('kiosk.openBody')}</p>
      <div className="kiosk-pick">
        {(students.data ?? [])
          .filter((s) => !s.archived)
          .map((s) => (
            <Button key={s.id} onClick={() => void pick(s)}>
              <Avatar name={s.displayName} color={s.color} size={28} /> {s.displayName}
            </Button>
          ))}
      </div>
    </Dialog>
  );
}
