import { useQueryClient } from '@tanstack/react-query';
import { call } from '../../api/call';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Card, Checkbox, SegmentedControl, SelectField } from '../../components';
import { t } from '../../i18n';
import { useA11y, type A11yPrefs } from './A11yProvider';

/**
 * Settings → Accessibility (S355, every adult): this person's own display, Read aloud button,
 * voice typing and the language guardian pages are translated into.
 */
export function AccessibilitySettings() {
  const { info, prefs, set } = useA11y();
  const voice = info?.voiceTyping;
  const voiceNote = !voice?.featureOn ? t('a11y.voiceTypingOff') : !voice.speechReady ? t('a11y.speechNotReady') : null;
  return (
    <Card title={t('a11y.title')}>
      <div className="stack">
        <div className="field">
          <span className="label" id="a11y-display">
            {t('a11y.display')}
          </span>
          <SegmentedControl<A11yPrefs['display']>
            label={t('a11y.display')}
            value={prefs.display}
            options={[
              { value: 'standard', label: t('a11y.display_standard') },
              { value: 'easier', label: t('a11y.display_easier') },
            ]}
            onChange={(d) => void set({ display: d })}
          />
          <span className="hint">{t('a11y.displayHint')}</span>
        </div>
        <Checkbox
          label={t('a11y.showReadAloud')}
          checked={prefs.showReadAloud}
          onChange={(e) => void set({ showReadAloud: e.target.checked })}
        />
        <div className="stack">
          <Checkbox
            label={t('a11y.voiceTyping')}
            checked={prefs.voiceTyping && !voiceNote}
            disabled={!!voiceNote}
            aria-describedby="a11y-voice-hint"
            onChange={(e) => void set({ voiceTyping: e.target.checked })}
          />
          <span className="hint small muted" id="a11y-voice-hint">
            {voiceNote ?? t('a11y.voiceTypingHint')}
          </span>
        </div>
        <SelectField
          label={t('a11y.translateTo')}
          hint={t('a11y.translateHint')}
          value={prefs.translateTo ?? ''}
          onChange={(e) => void set({ translateTo: e.target.value || null })}
        >
          <option value="">{t('a11y.translateNone')}</option>
          {(info?.languages ?? []).map((l) => (
            <option key={l.code} value={l.code} lang={l.code}>
              {l.name}
            </option>
          ))}
        </SelectField>
      </div>
    </Card>
  );
}

function StudentRow({ s }: { s: Student }) {
  const qc = useQueryClient();
  const q = useCommand<{ prefs: A11yPrefs }>('a11y.getStudent', { studentId: s.id });
  const p = q.data?.prefs;
  if (!p) return null;
  const save = async (patch: Partial<A11yPrefs>) => {
    const r = await call<{ prefs: A11yPrefs }>('a11y.setStudent', { studentId: s.id, ...patch });
    qc.setQueryData(['a11y.getStudent', { studentId: s.id }], r);
  };
  return (
    <fieldset className="stack">
      <legend>{s.displayName}</legend>
      <SegmentedControl<A11yPrefs['display']>
        label={t('a11y.studentDisplay', { name: s.displayName })}
        value={p.display}
        options={[
          { value: 'standard', label: t('a11y.display_standard') },
          { value: 'easier', label: t('a11y.display_easier') },
        ]}
        onChange={(d) => void save({ display: d })}
      />
      <Checkbox
        label={t('a11y.studentHearIt', { name: s.displayName })}
        checked={p.showReadAloud}
        onChange={(e) => void save({ showReadAloud: e.target.checked })}
      />
    </fieldset>
  );
}

/** Settings → Students: each child's display and Hear it button (`a11y.setStudent`). */
export function StudentReadingOptions() {
  const list = useCommand<Student[]>('student.list', {});
  const students = (list.data ?? []).filter((s) => !s.archived);
  if (students.length === 0) return null;
  return (
    <Card title={t('a11y.studentsTitle')}>
      <p className="small muted">{t('a11y.studentsBody')}</p>
      {students.map((s) => (
        <StudentRow key={s.id} s={s} />
      ))}
    </Card>
  );
}
