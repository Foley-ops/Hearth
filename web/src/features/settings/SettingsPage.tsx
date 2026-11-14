import { AISettings } from './AISettings';
import { AccessibilitySettings } from '../a11y/AccessibilitySettings';
import { PluginSettings } from './PluginSettings';
import { NavLink, Navigate, Route, Routes } from 'react-router';
import { Card } from '../../components';
import { t } from '../../i18n';
import { BackupSettings } from './BackupSettings';
import { CalendarSettings } from './CalendarSettings';
import { CategoriesSettings } from './CategoriesSettings';
import { CoursesSettings } from './CoursesSettings';
import { HelperConversations } from './HelperConversations';
import { ExportImport } from './ExportImport';
import { RhythmsSettings } from './RhythmsSettings';
import { ServerSettings } from './ServerSettings';
import { PrivacySettings } from './PrivacySettings';
import { StudentsSettings } from './StudentsSettings';
import { TermsSettings } from './TermsSettings';
import './settings.css';

export const SECTIONS: { path: string; key: string }[] = [
  { path: 'students', key: 'settings.students' },
  { path: 'terms', key: 'settings.terms' },
  { path: 'courses', key: 'settings.courses' },
  { path: 'categories', key: 'settings.categories' },
  { path: 'rhythms', key: 'settings.rhythms' },
  { path: 'calendars', key: 'settings.calendars' },
  { path: 'server', key: 'settings.server' },
  { path: 'backup', key: 'settings.backup' },
  { path: 'export', key: 'settings.export' },
  { path: 'privacy', key: 'settings.privacy' },
  { path: 'plugins', key: 'settings.plugins' },
  { path: 'ai', key: 'settings.ai' },
  { path: 'accessibility', key: 'settings.accessibility' },
];

export function SettingsPage() {
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{t('settings.eyebrow')}</span>
          <h1>{t('settings.title')}</h1>
        </div>
      </header>
      <nav aria-label={t('settings.title')} className="settings-nav">
        {SECTIONS.map((s) => (
          <NavLink key={s.path} to={`/settings/${s.path}`} className={({ isActive }) => (isActive ? 'active' : '')}>
            {t(s.key)}
          </NavLink>
        ))}
      </nav>
      <Routes>
        <Route index element={<Navigate to="students" replace />} />
        <Route path="students" element={<StudentsSettings />} />
        <Route path="terms" element={<TermsSettings />} />
        <Route path="categories" element={<CategoriesSettings />} />
        <Route path="courses" element={<CoursesSettings />} />
        <Route path="rhythms" element={<RhythmsSettings />} />
        <Route path="export" element={<ExportImport />} />
        <Route path="backup" element={<BackupSettings />} />
        <Route path="server" element={<ServerSettings />} />
        <Route path="calendars" element={<CalendarSettings />} />
        <Route path="privacy" element={<PrivacySettings />} />
        <Route path="plugins" element={<PluginSettings />} />
        <Route path="ai" element={<AISettings />} />
        <Route path="ai/conversations" element={<HelperConversations />} />
        <Route path="accessibility" element={<AccessibilitySettings />} />
        {SECTIONS.filter(
          (s) =>
            ![
              'students',
              'terms',
              'courses',
              'categories',
              'rhythms',
              'privacy',
              'export',
              'backup',
              'server',
              'calendars',
              'plugins',
              'ai',
              'accessibility',
            ].includes(s.path),
        ).map((s) => (
          <Route key={s.path} path={s.path} element={<Card title={t(s.key)}>{t('settings.comingSoon')}</Card>} />
        ))}
      </Routes>
    </main>
  );
}
