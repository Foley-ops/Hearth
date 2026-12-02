import { useId, useState } from 'react';
import { Button, Field, useToast } from '../../components';
import { t } from '../../i18n';

/** The search texts the two links send, after the college name the guardian typed. */
const ADMISSION = 'homeschool admission requirements';
const CDS = 'common data set';

/**
 * "Find a college's requirements" (COLLEGE_PREP §4.1, UI_SPEC_ADDENDUM_2 §4, `CollegeTargets.dc.html`).
 * It explains where to look and never says what any college requires. The two search links are
 * plain external links the guardian opens in the web browser; Hearth itself fetches nothing
 * (ADR-189). `searchUrl` is config `college.search_url`; empty hides both links.
 */
export function FindRequirements({ searchUrl, defaultOpen }: { searchUrl: string; defaultOpen: boolean }) {
  const toast = useToast();
  const [open, setOpen] = useState(defaultOpen);
  const [name, setName] = useState('');
  const headingId = useId();
  const bodyId = useId();
  const college = name.trim();
  const search = (what: string) => `${searchUrl}${encodeURIComponent(`${college} ${what}`)}`;
  const copy = async () => {
    try {
      await navigator.clipboard.writeText(`${college} ${ADMISSION}`);
      toast.show(t('college.copied'));
    } catch {
      toast.show(t('college.copyFailed'), { tone: 'error' });
    }
  };
  return (
    <section className="card find-reqs" aria-labelledby={headingId}>
      <div className="card-head">
        <h2 id={headingId}>{t('college.findTitle')}</h2>
        <Button size="small" aria-expanded={open} aria-controls={bodyId} onClick={() => setOpen(!open)}>
          {open ? t('college.hide') : t('college.show')}
        </Button>
      </div>
      {open && (
        <div id={bodyId} className="find-body">
          <div className="find-name">
            <Field label={t('college.collegeName')} value={name} onChange={(ev) => setName(ev.target.value)} />
          </div>
          <ol className="find-steps">
            {[1, 2, 3].map((n) => (
              <li key={n}>
                <strong>{t(`college.step${n}Lead`)}</strong> {t(`college.step${n}Rest`)}
              </li>
            ))}
          </ol>
          <div className="row wrap">
            {college && searchUrl && (
              <>
                <a className="btn" href={search(ADMISSION)} target="_blank" rel="noreferrer">
                  {t('college.searchWeb')}
                  <span aria-hidden="true"> ↗</span>
                </a>
                <a className="btn" href={search(CDS)} target="_blank" rel="noreferrer">
                  {t('college.findCds')}
                  <span aria-hidden="true"> ↗</span>
                </a>
              </>
            )}
            <Button disabled={!college} onClick={() => void copy()}>
              {t('college.copySearch')}
            </Button>
          </div>
          <p className="small muted find-footer">{t('college.findFooter')}</p>
        </div>
      )}
    </section>
  );
}
