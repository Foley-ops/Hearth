import { t } from '../i18n';
import { useReadAloud } from '../lib/speech/readAloud';
import { useToast } from './index';

/**
 * "Hear it" (S352): reads `text()` aloud with Kokoro on this Hearth when it is on for this person,
 * else the device's own on-device voice (never a cloud voice); works with every AI feature off.
 * Always shown: on a device that can't read aloud, pressing it says so. While reading it stops.
 * Used by the student helper bar, the younger layout and (S355) the guardian sidebar.
 */
export function ReadAloudButton({
  text,
  label,
  ariaLabel,
  className = 'btn',
}: {
  /** What to read, asked for at the click (so it is read as it is now). */
  text: () => string;
  label?: string;
  ariaLabel?: string;
  className?: string;
}) {
  const reader = useReadAloud();
  const toast = useToast();
  const hear = () => {
    if (reader.speaking) {
      reader.stop();
      return;
    }
    if (!reader.supported) {
      toast.show(t('young.noSpeech'), { tone: 'error' });
      return;
    }
    // Straight from the click: iPad plays sound only inside the user's gesture.
    void reader.speak(text());
  };
  return (
    <button
      type="button"
      className={className}
      aria-label={reader.speaking ? t('readAloud.stop') : ariaLabel}
      data-no-read
      onClick={hear}
    >
      <svg
        width="24"
        height="24"
        viewBox="0 0 24 24"
        fill="none"
        stroke="currentColor"
        strokeWidth="2"
        aria-hidden="true"
      >
        <path d="M11 5 6 9H2v6h4l5 4V5z" />
        <path d="M15.5 8.5a5 5 0 0 1 0 7" />
        <path d="M19 5a10 10 0 0 1 0 14" />
      </svg>
      {reader.speaking ? t('readAloud.stop') : (label ?? t('young.hear'))}
    </button>
  );
}
