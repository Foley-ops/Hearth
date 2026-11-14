import { useEffect, useId, useRef, useState } from 'react';
import { Checkbox } from '../../components';
import { t } from '../../i18n';
import { useA11y } from './A11yProvider';

/** The popover's width (`.reading-options-pop` in `styles/a11y.css`). */
const POPOVER_WIDTH = 240;

/**
 * "Aa" in the student portal (S355): the student's own reading options, easier-to-read text and
 * the Hear it button (`a11y.set`). Nothing else: no translation in the student portal.
 */
export function ReadingOptions({ className = 'btn helper-btn' }: { className?: string }) {
  const { prefs, set } = useA11y();
  const [open, setOpen] = useState(false);
  // Open towards the side with room, so the popover never makes the page scroll sideways.
  const [toStart, setToStart] = useState(false);
  const id = useId();
  const box = useRef<HTMLDivElement>(null);
  const toggle = () => {
    const r = box.current?.getBoundingClientRect();
    setToStart(!!r && r.left + POPOVER_WIDTH + 16 > window.innerWidth && r.right >= POPOVER_WIDTH + 16);
    setOpen((o) => !o);
  };
  useEffect(() => {
    if (!open) return;
    const away = (e: MouseEvent) => {
      if (box.current && !box.current.contains(e.target as Node)) setOpen(false);
    };
    const esc = (e: KeyboardEvent) => e.key === 'Escape' && setOpen(false);
    document.addEventListener('mousedown', away);
    document.addEventListener('keydown', esc);
    return () => {
      document.removeEventListener('mousedown', away);
      document.removeEventListener('keydown', esc);
    };
  }, [open]);
  return (
    <div className="reading-options" ref={box} data-no-read>
      <button
        type="button"
        className={className}
        aria-expanded={open}
        aria-controls={id}
        aria-label={t('a11y.readingOptions')}
        onClick={toggle}
      >
        <span aria-hidden="true">Aa</span>
      </button>
      {open && (
        <div
          id={id}
          className={toStart ? 'reading-options-pop card to-start' : 'reading-options-pop card'}
          role="group"
          aria-label={t('a11y.readingOptions')}
        >
          <Checkbox
            label={t('a11y.easierText')}
            checked={prefs.display === 'easier'}
            onChange={(e) => void set({ display: e.target.checked ? 'easier' : 'standard' })}
          />
          <Checkbox
            label={t('a11y.showHearIt')}
            checked={prefs.showReadAloud}
            onChange={(e) => void set({ showReadAloud: e.target.checked })}
          />
        </div>
      )}
    </div>
  );
}
