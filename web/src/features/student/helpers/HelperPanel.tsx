import { useEffect, useId, useRef, useState } from 'react';
import { Button, Pill, TextAreaField } from '../../../components';
import { t } from '../../../i18n';
import {
  useTutorAsk,
  type HelperFeature,
  type HelperOffer,
  type HelperSession,
  type HelperWhy,
  type HintItem,
} from './useTutor';

const WHY: Record<Exclude<HelperWhy, null>, string> = {
  test: 'helper.offTest',
  assessment: 'helper.offAssessment',
  turnedIn: 'helper.offTurnedIn',
  offHere: 'helper.offHere',
  limit: 'helper.outOfTime',
};

/** The words for a helper that is off for this work. */
export function whyText(why: HelperWhy): string {
  return why ? t(WHY[why]) : '';
}

/**
 * The one panel every student helper opens in (AI_INTEGRATION §5.7): the visible "AI helper" label,
 * the conversation as the student saw it, and one box to ask in. S350 builds it for the hint tutor
 * (one problem at a time); S351 adds the writing coach (questions about the last saved draft; the
 * message is optional); S352 reuses the frame.
 */
export function HelperPanel({
  assignmentId,
  feature,
  offer,
  session,
  item,
  onClose,
}: {
  assignmentId: string;
  feature: HelperFeature;
  offer: HelperOffer;
  session?: HelperSession;
  item?: HintItem;
  onClose(): void;
}) {
  const titleId = useId();
  const boxId = useId();
  const panel = useRef<HTMLElement>(null);
  const [message, setMessage] = useState('');
  const tutor = useTutorAsk(assignmentId);
  const coach = feature === 'writing_coach';
  const current = tutor.latest && tutor.latest.feature === feature && !tutor.latest.ended ? tutor.latest : session;
  useEffect(() => {
    panel.current?.scrollIntoView?.({ block: 'nearest' });
    document.getElementById(boxId)?.focus();
  }, [item?.itemId, boxId]);
  const turns = (current?.turns ?? []).filter((x) => !item || x.itemId === item.itemId || x.itemLabel === item.label);
  const hintsLeft = item ? (current?.hintsLeft[item.itemId] ?? item.hintsLeft) : 0;
  const minutesLeft = current?.minutesLeft ?? offer.minutesLeft;
  const noHints = !!item && hintsLeft <= 0;
  const status = [
    item &&
      (noHints
        ? t('helper.noHintsLeft', { label: item.label })
        : hintsLeft === 1
          ? t('helper.hintsLeftOne', { label: item.label })
          : t('helper.hintsLeft', { n: hintsLeft, label: item.label })),
    t('helper.minutesLeft', { n: minutesLeft }),
  ]
    .filter(Boolean)
    .join(' · ');
  const send = async () => {
    const text = message.trim();
    // The coach reads the draft, so a message is optional; a hint needs what she tried.
    if ((!text && !coach) || tutor.pending) return;
    // A refusal keeps the student's words in the box (nothing else stores them).
    if (await tutor.ask(feature, text, item?.itemId)) setMessage('');
  };
  const title = item
    ? t('helper.titleHint', { label: item.label })
    : coach
      ? t('helper.titleCoach')
      : t('helper.label');

  return (
    <section className="card helper-panel" aria-labelledby={titleId} ref={panel}>
      <div className="card-head">
        <div className="helper-title">
          <Pill tone="primary">{t('helper.label')}</Pill>
          <h2 id={titleId}>{title}</h2>
        </div>
        <Button onClick={onClose}>{t('helper.close')}</Button>
      </div>
      <p className="small muted">{coach ? t('helper.coachIntro') : t('helper.intro')}</p>
      {turns.length > 0 && (
        <div role="log" aria-live="polite" aria-label={t('helper.conversation')}>
          <ol className="helper-log">
            {turns.map((x) => (
              <li key={x.n} className={x.who === 'student' ? 'mine' : 'helper'}>
                <span className="who">{x.who === 'student' ? t('helper.you') : t('helper.label')}</span>
                <span className="text">{x.text}</span>
              </li>
            ))}
          </ol>
        </div>
      )}
      {!offer.on ? (
        <p className="muted">{whyText(offer.why)}</p>
      ) : (
        <>
          <TextAreaField
            id={boxId}
            label={coach ? t('helper.messageCoach') : t('helper.messageHint')}
            value={message}
            rows={3}
            maxLength={1000}
            disabled={noHints}
            onChange={(e) => {
              setMessage(e.target.value);
              tutor.clearError();
            }}
          />
          <div className="row">
            <Button
              variant="primary"
              onClick={() => void send()}
              disabled={tutor.pending || noHints || (!coach && !message.trim())}
            >
              {coach ? t('helper.askCoach') : t('helper.askHint')}
            </Button>
            {current && !current.ended && (
              <Button
                onClick={async () => {
                  await tutor.end(current.id);
                  onClose();
                }}
              >
                {t('helper.done')}
              </Button>
            )}
          </div>
        </>
      )}
      <p className="small muted" role="status">
        {tutor.pending ? t('helper.thinking') : (tutor.error ?? status)}
      </p>
    </section>
  );
}
