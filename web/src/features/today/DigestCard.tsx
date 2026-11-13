import { Link } from 'react-router';
import { useAiFeatures } from '../../api/ai';
import { useCommand } from '../../api/hooks';
import { AiAction } from '../../components/ai/AiAction';
import { t } from '../../i18n';
import type { DraftView } from '../settings/DraftsInbox';

/** Today's link to the weekly progress digest (S317): the pending digest's title and opening
 * lines with a link to the drafts inbox, or a button to write one now. Guardians only, and only
 * while the digest is on; otherwise Today shows nothing here. */
export function DigestCard() {
  const ai = useAiFeatures();
  const on = ai.isOn('weekly_digest') && ai.inbox;
  const drafts = useCommand<DraftView[]>('draft.list', { status: 'pending' }, { enabled: on });
  if (!on) return null;
  // Newest first, as the inbox lists them.
  const digest = (drafts.data ?? []).find((d) => d.featureKey === 'weekly_digest');
  const data = digest?.payload?.data ?? {};
  const title = typeof data.title === 'string' ? data.title : '';
  const body = typeof data.body === 'string' ? data.body : '';
  return (
    <section className="card digest-card" aria-labelledby="digest-h">
      <div className="card-head">
        <h2 id="digest-h">{t('today.digest')}</h2>
      </div>
      {digest ? (
        <>
          <strong>{title}</strong>
          {body && <p className="small">{body}</p>}
          <Link to="/settings/ai?tab=inbox">{t('today.digestRead')}</Link>
        </>
      ) : (
        !drafts.isPending && <AiAction feature="weekly_digest" input={{}} label={t('today.digestAI')} />
      )}
    </section>
  );
}
