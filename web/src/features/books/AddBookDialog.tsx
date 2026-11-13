import { useQueryClient } from '@tanstack/react-query';
import { useEffect, useRef, useState, type FormEvent } from 'react';
import { call, type ApiError } from '../../api/call';
import { useCommand, useHouseholdToday } from '../../api/hooks';
import type { Student } from '../../api/types';
import { Button, Dialog, Field, SegmentedControl, SelectField } from '../../components';
import { t } from '../../i18n';
import type { Course } from '../gradebook/types';
import type { Book } from './types';

type Kind = 'reading' | 'textbook';

interface Draft {
  isbn: string;
  title: string;
  authors: string;
  publisher: string;
  pages: string;
  studentId: string;
  courseId: string;
  series: string;
  seriesPosition: string;
  status: 'in_use' | 'queued' | 'finished';
  companions: string;
  startedOn: string;
}

interface BarcodeDetectorLike {
  detect(source: CanvasImageSource): Promise<{ rawValue: string }[]>;
}
type BarcodeDetectorCtor = new (opts: { formats: string[] }) => BarcodeDetectorLike;

function barcodeDetector(): BarcodeDetectorCtor | null {
  const w = window as unknown as { BarcodeDetector?: BarcodeDetectorCtor };
  return typeof w.BarcodeDetector === 'function' ? w.BarcodeDetector : null;
}

/** Webcam / tablet camera ISBN scan with the browser's BarcodeDetector. */
function Scanner({ onIsbn, onClose }: { onIsbn: (isbn: string) => void; onClose: () => void }) {
  const video = useRef<HTMLVideoElement>(null);
  useEffect(() => {
    const Ctor = barcodeDetector();
    if (!Ctor || !navigator.mediaDevices?.getUserMedia) return;
    let stream: MediaStream | null = null;
    let stopped = false;
    const detector = new Ctor({ formats: ['ean_13', 'isbn_13', 'isbn_10'] });
    void navigator.mediaDevices.getUserMedia({ video: { facingMode: 'environment' } }).then((s) => {
      stream = s;
      if (video.current) {
        video.current.srcObject = s;
        void video.current.play();
      }
      const tick = async () => {
        if (stopped || !video.current) return;
        const found = await detector.detect(video.current).catch(() => []);
        if (found[0]?.rawValue) return onIsbn(found[0].rawValue);
        setTimeout(tick, 300);
      };
      void tick();
    });
    return () => {
      stopped = true;
      stream?.getTracks().forEach((tr) => tr.stop());
    };
  }, [onIsbn]);
  return (
    <div className="auth-form">
      <video
        ref={video}
        muted
        playsInline
        style={{ width: '100%', borderRadius: 10, background: 'var(--color-ink)' }}
        aria-label={t('addBook.cameraView')}
      />
      <Button onClick={onClose}>{t('addBook.stopScan')}</Button>
    </div>
  );
}

export function AddBookDialog({
  kind: initialKind,
  courseId,
  onClose,
}: {
  kind: Kind;
  courseId?: string;
  onClose: () => void;
}) {
  const students = useCommand<Student[]>('student.list', {});
  const courses = useCommand<Course[]>('course.list', {});
  const qc = useQueryClient();
  const [kind, setKind] = useState<Kind>(initialKind);
  const [scan, setScan] = useState(false);
  const [lookupMsg, setLookupMsg] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const today = useHouseholdToday();
  const course = courses.data?.find((c) => c.id === courseId);
  const [d, setD] = useState<Draft>({
    isbn: '',
    title: '',
    authors: '',
    publisher: '',
    pages: '',
    studentId: course?.studentIds[0] ?? '',
    courseId: courseId ?? '',
    series: '',
    seriesPosition: '',
    status: 'in_use',
    companions: '',
    startedOn: today,
  });
  const set = (k: keyof Draft) => (e: { target: { value: string } }) => setD((x) => ({ ...x, [k]: e.target.value }));
  const studentId = d.studentId || students.data?.[0]?.id || '';

  const lookup = async (isbn = d.isbn) => {
    setLookupMsg(null);
    try {
      const r = await call<{ found: boolean; book: Partial<Book> | null }>('book.lookupIsbn', { isbn });
      if (r.found && r.book) {
        setD((x) => ({
          ...x,
          isbn,
          title: r.book?.title ?? x.title,
          authors: r.book?.authors ?? x.authors,
          publisher: r.book?.publisher ?? x.publisher,
          pages: r.book?.pages ? String(r.book.pages) : x.pages,
        }));
        setLookupMsg(t('addBook.found'));
      } else {
        setD((x) => ({ ...x, isbn }));
        setLookupMsg(t('addBook.notFound'));
      }
    } catch (err) {
      setLookupMsg((err as ApiError).message);
    }
  };

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    setBusy(true);
    setError(null);
    const book = {
      title: d.title,
      isbn: d.isbn || null,
      authors: d.authors || null,
      publisher: d.publisher || null,
      pages: d.pages ? Number(d.pages) : null,
      kind,
    };
    try {
      if (kind === 'textbook') {
        await call('textbook.add', {
          book,
          studentId,
          courseId: d.courseId || null,
          series: d.series || null,
          seriesPosition: d.seriesPosition ? Number(d.seriesPosition) : null,
          status: d.status,
          startedOn: d.status === 'in_use' ? d.startedOn : null,
          companions: d.companions
            .split(',')
            .map((s) => s.trim())
            .filter(Boolean),
        });
      } else {
        const created = await call<Book>('book.create', book);
        await call('reading.start', { studentId, bookId: created.id, startedOn: d.startedOn });
      }
      await qc.invalidateQueries({ predicate: (q) => /^(book|textbook|reading|course)\./.test(String(q.queryKey[0])) });
      onClose();
    } catch (err) {
      setError((err as ApiError).message);
    } finally {
      setBusy(false);
    }
  };

  return (
    <Dialog open title={t('addBook.title')} onClose={onClose}>
      <form className="auth-form" onSubmit={submit}>
        <SegmentedControl
          label={t('addBook.kind')}
          value={kind}
          onChange={setKind}
          options={[
            { value: 'textbook', label: t('addBook.textbook') },
            { value: 'reading', label: t('addBook.reading') },
          ]}
        />
        <div className="form-grid">
          <Field
            label={t('addBook.isbn')}
            value={d.isbn}
            onChange={set('isbn')}
            inputMode="numeric"
            hint={lookupMsg ?? t('addBook.isbnHint')}
          />
          <div className="row" style={{ alignSelf: 'end' }}>
            <Button onClick={() => void lookup()} disabled={!d.isbn}>
              {t('addBook.lookup')}
            </Button>
            {barcodeDetector() && !scan && <Button onClick={() => setScan(true)}>{t('addBook.scan')}</Button>}
          </div>
        </div>
        {scan && (
          <Scanner
            onIsbn={(isbn) => {
              setScan(false);
              void lookup(isbn);
            }}
            onClose={() => setScan(false)}
          />
        )}
        <Field label={t('addBook.bookTitle')} value={d.title} onChange={set('title')} required />
        <div className="form-grid">
          <Field label={t('addBook.authors')} value={d.authors} onChange={set('authors')} />
          <Field label={t('addBook.publisher')} value={d.publisher} onChange={set('publisher')} />
          <Field label={t('addBook.pages')} type="number" min={1} value={d.pages} onChange={set('pages')} />
        </div>
        <div className="form-grid">
          <SelectField label={t('addBook.student')} value={studentId} onChange={set('studentId')}>
            {(students.data ?? []).map((s) => (
              <option key={s.id} value={s.id}>
                {s.displayName}
              </option>
            ))}
          </SelectField>
          {kind === 'textbook' && (
            <>
              <SelectField label={t('addBook.course')} value={d.courseId} onChange={set('courseId')}>
                <option value="">{t('addBook.noCourse')}</option>
                {(courses.data ?? []).map((c) => (
                  <option key={c.id} value={c.id}>
                    {c.title}
                  </option>
                ))}
              </SelectField>
              <SelectField label={t('addBook.status')} value={d.status} onChange={set('status')}>
                <option value="in_use">{t('books.statusInUse')}</option>
                <option value="queued">{t('books.statusQueued')}</option>
                <option value="finished">{t('books.statusFinished')}</option>
              </SelectField>
              <Field
                label={t('addBook.series')}
                value={d.series}
                onChange={set('series')}
                placeholder="Beast Academy 1"
              />
              <Field
                label={t('addBook.position')}
                type="number"
                min={1}
                value={d.seriesPosition}
                onChange={set('seriesPosition')}
              />
            </>
          )}
          {(kind === 'reading' || d.status === 'in_use') && (
            <Field label={t('addBook.started')} type="date" value={d.startedOn} onChange={set('startedOn')} />
          )}
        </div>
        {kind === 'textbook' && (
          <Field
            label={t('addBook.companions')}
            value={d.companions}
            onChange={set('companions')}
            placeholder="Solutions Manual (owned)"
            hint={t('addBook.companionsHint')}
          />
        )}
        {error && (
          <p className="error" role="alert">
            {error}
          </p>
        )}
        <div className="dialog-actions">
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button type="submit" variant="primary" disabled={busy || !d.title.trim()}>
            {kind === 'textbook' ? t('addBook.addTextbook') : t('addBook.addReading')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}
