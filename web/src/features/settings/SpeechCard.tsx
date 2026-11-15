import { useState, type FormEvent } from 'react';
import type { ApiError } from '../../api/call';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, Dialog, Field, Pill, SelectField, useToast } from '../../components';
import { t } from '../../i18n';
import { spokenBlob, type Spoken } from '../../lib/speech/readAloud';

export interface InstalledModel {
  file: string;
  bytes: number;
  sha256: string | null;
  label: string;
}

export interface CatalogModel {
  id: string;
  kind: 'stt';
  label: string;
  file: string;
  approxBytes: number;
  host: string;
  pinned: boolean;
  installed: boolean;
}

export interface Progress {
  id: string;
  bytes: number;
  total: number | null;
  error: string | null;
}

export interface Voice {
  id: string;
  label: string;
  lang: string;
}

export interface EngineStatus {
  engine: string;
  program: boolean;
  /** Model files (speech-to-text) or folders (Kokoro). */
  models: InstalledModel[];
  chosen: string | null;
  ready: boolean;
  /** Kokoro: the chosen folder's voices, and the one read-aloud uses. */
  voices?: Voice[];
  voice?: string | null;
}

export interface SpeechStatus {
  stt: EngineStatus;
  tts: EngineStatus;
  catalog: CatalogModel[];
  downloading: Progress[];
  canDownload: boolean;
  canImport: boolean;
}

const INVALIDATE = ['speech.'];

/** "148 MB". */
const size = (bytes: number) =>
  bytes >= 1e9 ? `${(bytes / 1e9).toFixed(1)} GB` : `${Math.max(1, Math.round(bytes / 1e6))} MB`;

/** A catalog label without its note: "English · base (recommended)" → "English · base". */
const short = (label: string) => label.replace(/\s*\([^)]*\)\s*$/, '');

/** Speech on this Hearth (ADR-146, ADR-147; AISettings.dc.html "Speech: whisper.cpp" and "Voice:
 * Kokoro"): whisper.cpp turns recordings into text and Kokoro reads text aloud, where Hearth runs.
 * Getting a model is the guardian's action: a download from Hearth's list or a file on this
 * computer (whisper.cpp), a folder on this computer (Kokoro). A hosted server's speech is the
 * operator's. */
export function SpeechCard({ hosted }: { hosted: boolean }) {
  const toast = useToast();
  const status = useCommand<SpeechStatus>(
    'speech.status',
    {},
    { refetchInterval: (q) => (q.state.data?.downloading.some((p) => !p.error) ? 1000 : false) },
  );
  const configure = useMutationCommand('speech.configure', INVALIDATE);
  const remove = useMutationCommand('speech.model.remove', INVALIDATE);
  const [downloading, setDownloading] = useState(false);
  const [importing, setImporting] = useState(false);
  const [importingFolder, setImportingFolder] = useState(false);
  const fail = (e: unknown) => toast.show((e as ApiError).message, { tone: 'error' });
  const s = status.data;
  if (!s) return null;
  if (hosted || (!s.canDownload && !s.canImport)) {
    return (
      <Card title={t('aiSettings.speech.title')}>
        <p className="small muted">{t('aiSettings.speech.managed')}</p>
      </Card>
    );
  }
  const labelOf = (file: string | null) => s.stt.models.find((m) => m.file === file)?.label ?? file ?? '';
  const catalogLabel = (id: string) => s.catalog.find((c) => c.id === id)?.label ?? id;
  return (
    <Card title={t('aiSettings.speech.title')}>
      <p className="small muted">{t('aiSettings.speech.body')}</p>
      <ul className="plain-list stack" aria-label={t('aiSettings.speech.title')}>
        <li className="ai-model">
          <div className="row wrap">
            <strong>{t('aiSettings.speech.stt')}</strong>
            <span className="small muted">{t('aiSettings.speech.sttRole')}</span>
            <Pill tone="success">{`✓ ${t('aiSettings.speech.offline')}`}</Pill>
            <span>
              {s.stt.ready
                ? t('aiSettings.speech.ready', { model: short(labelOf(s.stt.chosen)) })
                : t('aiSettings.speech.notSetUp')}
            </span>
          </div>
          {!s.stt.program && (
            <>
              <p className="small">{t('aiSettings.speech.noProgram')}</p>
              <p className="small muted">{t('aiSettings.speech.noProgramHelp')}</p>
            </>
          )}
          {s.stt.models.length === 0 && <p className="small muted">{t('aiSettings.speech.noModel')}</p>}
          {s.stt.models.length > 1 && (
            <SelectField
              label={t('aiSettings.speech.model')}
              value={s.stt.chosen ?? ''}
              onChange={(e) => configure.mutate({ sttModel: e.target.value || null }, { onError: fail })}
            >
              {s.stt.models.map((m) => (
                <option key={m.file} value={m.file}>
                  {m.label}
                </option>
              ))}
            </SelectField>
          )}
          {s.stt.models.length > 0 && (
            <ul className="plain-list stack">
              {s.stt.models.map((m) => (
                <li key={m.file} className="row wrap">
                  <span>{`${m.label} · ${size(m.bytes)}`}</span>
                  <Button size="small" onClick={() => remove.mutate({ file: m.file }, { onError: fail })}>
                    {t('aiSettings.speech.remove')}
                    <span className="visually-hidden">{`: ${m.label}`}</span>
                  </Button>
                </li>
              ))}
            </ul>
          )}
          {s.downloading.map((p) =>
            p.error ? (
              <p key={p.id} role="alert" className="small">
                {t('aiSettings.speech.downloadFailed', { error: p.error })}
              </p>
            ) : (
              <DownloadProgress key={p.id} p={p} label={catalogLabel(p.id)} />
            ),
          )}
          <div className="row wrap">
            {s.canDownload && s.catalog.some((c) => !c.installed) && (
              <Button size="small" onClick={() => setDownloading(true)}>
                {t('aiSettings.speech.download')}
              </Button>
            )}
            {s.canImport && (
              <Button size="small" aria-expanded={importing} onClick={() => setImporting(!importing)}>
                {t('aiSettings.speech.useFile')}
              </Button>
            )}
          </div>
          {importing && <ImportModel onDone={() => setImporting(false)} />}
        </li>
        <KokoroRow tts={s.tts} canImport={s.canImport} importing={importingFolder} setImporting={setImportingFolder} />
      </ul>
      {downloading && <DownloadDialog catalog={s.catalog} onClose={() => setDownloading(false)} />}
    </Card>
  );
}

function DownloadProgress({ p, label }: { p: Progress; label: string }) {
  const total = p.total && p.total > 0 ? p.total : null;
  const percent = total ? Math.min(100, Math.round((p.bytes / total) * 100)) : 0;
  const text = t('aiSettings.speech.downloading', { model: short(label), percent });
  return (
    <div className="stack">
      <progress value={percent} max={100} aria-label={text} />
      <p className="small" aria-live="polite">
        {text}
      </p>
    </div>
  );
}

function DownloadDialog({ catalog, onClose }: { catalog: CatalogModel[]; onClose: () => void }) {
  const choices = catalog.filter((c) => !c.installed);
  const [id, setId] = useState((choices.find((c) => c.id === 'whisper-base.en') ?? choices[0])?.id ?? '');
  const download = useMutationCommand('speech.model.download', INVALIDATE);
  const m = choices.find((c) => c.id === id);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    download.mutate({ id }, { onSuccess: onClose });
  };
  return (
    <Dialog open title={t('aiSettings.speech.downloadTitle')} onClose={onClose}>
      <form onSubmit={submit} className="stack">
        <SelectField label={t('aiSettings.speech.model')} value={id} onChange={(e) => setId(e.target.value)}>
          {choices.map((c) => (
            <option key={c.id} value={c.id}>
              {c.label}
            </option>
          ))}
        </SelectField>
        {m && (
          <p className="small">
            {t('aiSettings.speech.downloadBody', { file: m.file, size: size(m.approxBytes), host: m.host })}
          </p>
        )}
        {m && (
          <p className="small muted">{t(m.pinned ? 'aiSettings.speech.checked' : 'aiSettings.speech.unchecked')}</p>
        )}
        {download.error && <p role="alert">{(download.error as ApiError).message}</p>}
        <div className="dialog-actions">
          <Button type="button" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="primary" disabled={!m || download.isPending}>
            {t('aiSettings.speech.downloadGo')}
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

function ImportModel({ onDone }: { onDone: () => void }) {
  const toast = useToast();
  const [path, setPath] = useState('');
  const imp = useMutationCommand<InstalledModel>('speech.model.import', INVALIDATE);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    imp.mutate(
      { path: path.trim() },
      {
        onSuccess: (m) => {
          toast.show(t('aiSettings.speech.downloaded', { model: m.label }));
          onDone();
        },
      },
    );
  };
  return (
    <form onSubmit={submit} className="row wrap">
      <Field
        label={t('aiSettings.speech.filePath')}
        value={path}
        onChange={(e) => setPath(e.target.value)}
        error={imp.error ? (imp.error as ApiError).message : null}
        required
      />
      <Button type="submit" size="small" disabled={imp.isPending || path.trim() === ''}>
        {t('aiSettings.speech.import')}
      </Button>
    </form>
  );
}

/** The Kokoro row: Ready or Not set up, a folder on this computer, the voice and "Try it". */
function KokoroRow({
  tts,
  canImport,
  importing,
  setImporting,
}: {
  tts: EngineStatus;
  canImport: boolean;
  importing: boolean;
  setImporting: (v: boolean) => void;
}) {
  const toast = useToast();
  const configure = useMutationCommand('speech.configure', INVALIDATE);
  const tryVoice = useMutationCommand<Spoken, { voice: string | null }>('speech.voice.try');
  const fail = (e: unknown) => toast.show((e as ApiError).message, { tone: 'error' });
  const voices = tts.voices ?? [];
  const tryIt = () =>
    tryVoice.mutate(
      { voice: tts.voice ?? null },
      {
        onSuccess: (spoken) => {
          const url = URL.createObjectURL(spokenBlob(spoken));
          const audio = new Audio(url);
          audio.onended = () => URL.revokeObjectURL(url);
          void audio.play()?.catch(() => undefined);
        },
        onError: fail,
      },
    );
  return (
    <li className="ai-model">
      <div className="row wrap">
        <strong>{t('aiSettings.speech.tts')}</strong>
        <span className="small muted">{t('aiSettings.speech.ttsRole')}</span>
        <Pill tone="success">{`✓ ${t('aiSettings.speech.offline')}`}</Pill>
        <span>
          {tts.ready && tts.chosen
            ? t('aiSettings.speech.ready', { model: tts.chosen })
            : t('aiSettings.speech.notSetUp')}
        </span>
      </div>
      {!tts.program && (
        <>
          <p className="small">{t('aiSettings.speech.noVoiceProgram')}</p>
          <p className="small muted">{t('aiSettings.speech.noVoiceProgramHelp')}</p>
        </>
      )}
      {tts.models.length === 0 && <p className="small muted">{t('aiSettings.speech.noVoice')}</p>}
      {tts.models.length > 1 && (
        <SelectField
          label={t('aiSettings.speech.voiceModel')}
          value={tts.chosen ?? ''}
          onChange={(e) => configure.mutate({ ttsModel: e.target.value || null }, { onError: fail })}
        >
          {tts.models.map((m) => (
            <option key={m.file} value={m.file}>
              {m.label}
            </option>
          ))}
        </SelectField>
      )}
      {tts.models.length > 0 && voices.length > 0 && (
        <div className="row wrap">
          <SelectField
            label={t('aiSettings.speech.voice')}
            value={tts.voice ?? ''}
            onChange={(e) => configure.mutate({ ttsVoice: e.target.value || null }, { onError: fail })}
          >
            {voices.map((v) => (
              <option key={v.id} value={v.id}>
                {v.label}
              </option>
            ))}
          </SelectField>
          {tts.ready && (
            <Button size="small" onClick={tryIt} disabled={tryVoice.isPending}>
              {t('aiSettings.speech.tryIt')}
            </Button>
          )}
        </div>
      )}
      {canImport && (
        <div className="row wrap">
          <Button size="small" aria-expanded={importing} onClick={() => setImporting(!importing)}>
            {t('aiSettings.speech.useFolder')}
          </Button>
        </div>
      )}
      {importing && <ImportFolder onDone={() => setImporting(false)} />}
    </li>
  );
}

function ImportFolder({ onDone }: { onDone: () => void }) {
  const toast = useToast();
  const [dir, setDir] = useState('');
  const imp = useMutationCommand<InstalledModel>('speech.voice.import', INVALIDATE);
  const submit = (e: FormEvent) => {
    e.preventDefault();
    imp.mutate(
      { dir: dir.trim() },
      {
        onSuccess: (m) => {
          toast.show(t('aiSettings.speech.folderReady', { model: m.label }));
          onDone();
        },
      },
    );
  };
  return (
    <form onSubmit={submit} className="row wrap">
      <Field
        label={t('aiSettings.speech.folderPath')}
        value={dir}
        onChange={(e) => setDir(e.target.value)}
        error={imp.error ? (imp.error as ApiError).message : null}
        required
      />
      <Button type="submit" size="small" disabled={imp.isPending || dir.trim() === ''}>
        {t('aiSettings.speech.import')}
      </Button>
    </form>
  );
}
