import { Navigate, NavLink, Outlet } from 'react-router';
import { backupTime, type BackupList } from '../features/settings/BackupSettings';
import { OpenStudentWindow } from '../features/student/Kiosk';
import { A11yProvider, useA11y } from '../features/a11y/A11yProvider';
import { TranslateControl } from '../features/a11y/TranslateControl';
import { ReadAloudButton } from '../components/ReadAloudButton';
import { readableText, selectionText } from '../lib/readable';
import { pluginPagePath, usePluginPages } from '../features/plugins/ui/PluginSlot';
import { isTauri } from '../api/call';
import { useCommand } from '../api/hooks';
import type { Student } from '../api/types';
import { Avatar } from '../components';
import { t } from '../i18n';
import { useSession } from './session';
import './shell.css';

export const NAV: { to: string; key: string }[] = [
  { to: '/today', key: 'nav.today' },
  { to: '/week', key: 'nav.week' },
  { to: '/lessons', key: 'nav.lessons' },
  { to: '/gradebook', key: 'nav.gradebook' },
  { to: '/progress', key: 'nav.progress' },
  { to: '/books', key: 'nav.books' },
  { to: '/compliance', key: 'nav.compliance' },
  { to: '/library', key: 'nav.library' },
  { to: '/community', key: 'nav.community' },
  { to: '/plugins', key: 'nav.plugins' },
];

export function studentMeta(s: Pick<Student, 'age' | 'gradeLabel'>): string {
  return s.gradeLabel ? `${s.age} · ${s.gradeLabel}` : `${s.age}`;
}

function StatusFooter({ guardian }: { guardian: boolean }) {
  const mode = isTauri() ? t('shell.desktopMode') : t('shell.serverMode');
  const backups = useCommand<BackupList>('backup.list', {}, { enabled: guardian, staleTime: 60_000 });
  const last = backups.data?.last;
  return (
    <div className="shell-footer">
      {mode}
      {guardian && (
        <>
          {' '}
          · {t('shell.lastBackup')} {last ? backupTime(last.createdAt) : t('shell.noBackup')}
        </>
      )}
    </div>
  );
}

/** Read aloud (when this adult wants the button) and Translate (when it can run), above the
 * footer (S355). */
function A11yBar() {
  const { prefs } = useA11y();
  return (
    <div className="a11y-bar">
      {prefs.showReadAloud && (
        <ReadAloudButton
          className="btn btn-small"
          label={t('a11y.readAloud')}
          ariaLabel={t('a11y.readPage')}
          text={() => selectionText() ?? readableText(document.querySelector('main') ?? document.body)}
        />
      )}
      <TranslateControl />
    </div>
  );
}

export function Sidebar({ householdName }: { householdName: string }) {
  const students = useCommand<Student[]>('student.list', {});
  const role = useSession().data?.me?.role;
  // The community is hidden unless this Hearth has a homeserver configured (guardians only).
  const community = useCommand<{ configured: boolean }>(
    'community.status',
    {},
    {
      enabled: role === 'guardian',
      staleTime: 300_000,
    },
  );
  const nav = NAV.filter((n) => n.to !== '/community' || community.data?.configured);
  const pluginPages = usePluginPages();
  return (
    <nav aria-label="Main" className="sidebar">
      <div className="brand">
        <span className="wordmark">Hearth</span>
        <span className="household">{householdName}</span>
      </div>
      <div className="nav-links">
        {nav.map((n) => (
          <NavLink key={n.to} to={n.to} className={({ isActive }) => (isActive ? 'active' : '')}>
            {t(n.key)}
          </NavLink>
        ))}
        {pluginPages.map((p) => (
          <NavLink
            key={pluginPagePath(p)}
            to={pluginPagePath(p)}
            className={({ isActive }) => (isActive ? 'active' : '')}
          >
            {p.title}
          </NavLink>
        ))}
      </div>
      <div className="sidebar-students">
        <span className="overline">{t('shell.students')}</span>
        {(students.data ?? []).map((s) => (
          <NavLink
            key={s.id}
            to={`/portfolio/${s.id}`}
            className="sidebar-student"
            title={t('portfolio.title', { name: s.displayName })}
          >
            <Avatar name={s.displayName} color={s.color} size={28} />
            <div className="who">
              <span className="name">{s.displayName}</span>
              <span className="meta">{studentMeta(s)}</span>
            </div>
          </NavLink>
        ))}
        <NavLink to="/login?student=1" className="portal-link">
          {t('shell.openPortal')}
        </NavLink>
      </div>
      <A11yBar />
      <StatusFooter guardian={role === 'guardian'} />
    </nav>
  );
}

/** Guardian/co-teacher layout: sidebar + page. Redirects when not signed in. */
export function GuardianShell() {
  const session = useSession();
  if (session.isLoading) return <div className="shell-loading">{t('common.loading')}</div>;
  const s = session.data;
  if (s?.setupNeeded) return <Navigate to="/setup" replace />;
  if (!s?.signedIn || !s.me) return <Navigate to="/login" replace />;
  if (s.me.role === 'student') return <Navigate to="/student/today" replace />;
  return (
    <A11yProvider>
      <div className="shell">
        <Sidebar householdName={s.me.household.name} />
        <Outlet />
        {s.me.role === 'guardian' && <OpenStudentWindow />}
      </div>
    </A11yProvider>
  );
}
