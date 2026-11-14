import { useQueryClient } from '@tanstack/react-query';
import { VoiceTypingButton, appendWords } from '../a11y/VoiceTypingButton';
import { useState, type FormEvent } from 'react';
import { call, upload, type ApiError } from '../../api/call';
import { useCommand } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Dialog, useToast } from '../../components';
import { t } from '../../i18n';
import { downscale } from '../student/Uploads';

interface Subject {
  id: string;
  name: string;
}

/** "Add a note or photo": a dated note about a student, an optional photo, optionally starred. */
export function QuickCapture({ open, onClose }: { open: boolean; onClose: () => void }) {
  const qc = useQueryClient();
  const toast = useToast();
  const students = useCommand<Student[]>('student.list', {}, { enabled: open });
  const subjects = useCommand<Subject[]>('subject.list', {}, { enabled: open });
  const [studentId, setStudentId] = useState('');
  const [subjectId, setSubjectId] = useState('');
  const [body, setBody] = useState('');
  const [photo, setPhoto] = useState<File | null>(null);
  const [star, setStar] = useState(true);
  const [busy, setBusy] = useState(false);
  const who = studentId || students.data?.[0]?.id || '';
  const reset = () => {
    setBody('');
    setPhoto(null);
    setSubjectId('');
  };
  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (!body.trim() && !photo) {
      toast.show(t('capture.empty'), { tone: 'error' });
      return;
    }
    setBusy(true);
    try {
      const note = await call<{ id: string }>('note.create', {
        studentId: who,
        body,
        ...(subjectId ? { subjectId } : {}),
      });
      let attachmentId: string | null = null;
      if (photo) {
        const blob = await downscale(photo);
        const a = await upload<{ id: string }>('note', note.id, blob, photo.name);
        attachmentId = a.id;
      }
      if (star) {
        await call('portfolio.star', {
          studentId: who,
          ...(attachmentId
            ? { sourceType: 'attachment', sourceId: attachmentId }
            : { sourceType: 'note', sourceId: note.id }),
          ...(subjectId ? { subjectId } : {}),
          caption: body.trim() || undefined,
        });
      }
      await qc.invalidateQueries({ predicate: (q) => /^(portfolio|note|today)\./.test(String(q.queryKey[0])) });
      toast.show(star ? t('capture.savedStarred') : t('capture.saved'));
      reset();
      onClose();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(false);
    }
  };
  return (
    <Dialog open={open} title={t('capture.title')} onClose={onClose}>
      <form className="auth-form" onSubmit={(e) => void submit(e)}>
        <fieldset className="pill-set">
          <legend>{t('capture.student')}</legend>
          {(students.data ?? []).map((s) => (
            <label key={s.id} className={s.id === who ? 'pill-radio on' : 'pill-radio'}>
              <input type="radio" name="capture-student" checked={s.id === who} onChange={() => setStudentId(s.id)} />
              {s.displayName}
            </label>
          ))}
        </fieldset>
        <label className="field">
          <span>{t('capture.subject')}</span>
          <select className="input" value={subjectId} onChange={(e) => setSubjectId(e.target.value)}>
            <option value="">{t('capture.noSubject')}</option>
            {(subjects.data ?? []).map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </select>
        </label>
        <label className="field">
          <span>{t('capture.note')}</span>
          <textarea className="input" rows={3} value={body} onChange={(e) => setBody(e.target.value)} />
        </label>
        <VoiceTypingButton field="note" onText={(w) => setBody((b) => appendWords(b, w))} />
        <label className="btn">
          {photo ? t('capture.photoChosen', { name: photo.name }) : t('capture.addPhoto')}
          <input
            className="visually-hidden"
            type="file"
            accept="image/*"
            onChange={(e) => setPhoto(e.target.files?.[0] ?? null)}
          />
        </label>
        <label className="row">
          <input type="checkbox" checked={star} onChange={(e) => setStar(e.target.checked)} />
          {t('capture.star')}
        </label>
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={busy || !who}>
            {t('capture.save')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
