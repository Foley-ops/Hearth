import { useState } from 'react';
import { Button, Checkbox, Chip, Dialog } from '../../components';
import { t } from '../../i18n';
import type { PluginAction } from './ui/usePluginAction';

/** `pack.preview`: what a package is and asks for, before anything is installed (Plugin API v1 §10). */
export interface Preview {
  id: string;
  name: string;
  version: string;
  api: string;
  kind: 'content' | 'code';
  description: string;
  authors: string[];
  license: string | null;
  provides: string[];
  requested: string[];
  events: string[];
  actions: PluginAction[];
  signature: { status?: 'verified' | 'unknown_key' | 'unsigned' | 'invalid'; publisher?: string; reason?: string };
  installedVersion: string | null;
  granted: string[];
  added: string[];
}

/** Capabilities that read children's work, shown highlighted (§6). */
export const STUDENT_DATA = ['read:submissions', 'read:grades', 'read:progress', 'read:portfolio'];

/** A capability in plain words. */
export function capabilityText(cap: string): string {
  if (cap.startsWith('net:')) return t('capabilities.net', { host: cap.slice(4) });
  if (cap.startsWith('events:')) return t(`capabilities.event_${cap.slice(7).replace(/\./g, '_')}`);
  return t(`capabilities.${cap.replace(/[:.]/g, '_')}`);
}

function SignatureLine({ s }: { s: Preview['signature'] }) {
  const publisher = s.publisher ?? '';
  switch (s.status) {
    case 'verified':
      return <p className="sig sig-ok">{t('install.sigVerified', { publisher })}</p>;
    case 'unknown_key':
      return <p className="sig sig-warn">{t('install.sigUnknown', { publisher })}</p>;
    case 'invalid':
      return <p className="sig sig-bad">{t('install.sigInvalid')}</p>;
    default:
      return <p className="sig sig-bad">{t('install.sigUnsigned')}</p>;
  }
}

/** The install screen: publisher, signature, capabilities in plain words, events. */
export function InstallDialog({
  preview: p,
  busy,
  onInstall,
  onClose,
}: {
  preview: Preview;
  busy: boolean;
  onInstall: (approved: string[], allowUnsigned: boolean) => void;
  onClose: () => void;
}) {
  const [approved, setApproved] = useState<string[]>(p.requested);
  const [ack, setAck] = useState(false);
  const status = p.signature.status ?? 'unsigned';
  const caps = p.requested.filter((c) => !c.startsWith('events:'));
  const events = p.requested.filter((c) => c.startsWith('events:'));
  const toggle = (c: string, on: boolean) => setApproved((a) => (on ? [...a, c] : a.filter((x) => x !== c)));
  const blocked = status === 'invalid' || (status === 'unsigned' && !ack);
  const row = (c: string) => (
    <li key={c} className="cap-row">
      <Checkbox
        label={
          <>
            {capabilityText(c)} <code className="small muted">{c}</code>
          </>
        }
        checked={approved.includes(c)}
        onChange={(e) => toggle(c, e.target.checked)}
      />
      {STUDENT_DATA.includes(c) && <Chip tone="warn">{t('install.studentData')}</Chip>}
      {p.added.includes(c) && <Chip tone="primary">{t('install.new')}</Chip>}
    </li>
  );
  const title = p.installedVersion
    ? t('install.updateTitle', { name: p.name, from: p.installedVersion, to: p.version })
    : t('install.title', { name: p.name });
  return (
    <Dialog open title={title} onClose={onClose}>
      <div className="install-screen stack">
        <p className="small muted">
          {[p.id, `v${p.version}`, p.license, p.authors.length ? t('install.by', { who: p.authors.join(', ') }) : null]
            .filter(Boolean)
            .join(' · ')}
        </p>
        {p.description && <p>{p.description}</p>}
        <SignatureLine s={p.signature} />
        {p.provides.length > 0 && (
          <div className="row wrap">
            <span className="small strong">{t('plugins.provides')}</span>
            {p.provides.map((x) => (
              <span key={x} className="tag-chip">
                {t(`plugins.kind_${x.replace('-', '_')}`)}
              </span>
            ))}
          </div>
        )}
        {caps.length > 0 ? (
          <section aria-labelledby="install-caps">
            <h3 id="install-caps">{t('install.asks')}</h3>
            <ul className="cap-list">{caps.map(row)}</ul>
          </section>
        ) : (
          <p className="small">{t('install.noCaps')}</p>
        )}
        {events.length > 0 && (
          <section aria-labelledby="install-events">
            <h3 id="install-events">{t('install.listens')}</h3>
            <ul className="cap-list">{events.map(row)}</ul>
          </section>
        )}
        {p.kind === 'code' && <p className="small muted">{t('install.codeNote')}</p>}
        {status === 'unsigned' && (
          <Checkbox label={t('install.unsignedAck')} checked={ack} onChange={(e) => setAck(e.target.checked)} />
        )}
        <div className="row">
          <Button
            variant={status === 'unsigned' ? 'danger' : 'primary'}
            disabled={blocked || busy}
            onClick={() => onInstall(approved, status === 'unsigned')}
          >
            {p.installedVersion ? t('install.update') : t('install.install')}
          </Button>
          <Button onClick={onClose}>{t('codeplugins.cancel')}</Button>
        </div>
      </div>
    </Dialog>
  );
}
