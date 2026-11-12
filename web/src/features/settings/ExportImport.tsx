import { useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { Button, Card, useToast } from '../../components';
import { t } from '../../i18n';
import { fileToBase64, saveFile, type FilePayload } from '../../lib/download';

interface Preview {
  format: string;
  schemaVersion: number;
  exportedAt: string;
  counts: Record<string, number>;
  blobs: number;
  conflicts: string[];
  canApply: boolean;
}

/** Pick an export, preview what it holds, then restore it (fresh installs only). */
export function ImportPanel({ onRestored }: { onRestored?: () => void }) {
  const toast = useToast();
  const [data, setData] = useState<string | null>(null);
  const [preview, setPreview] = useState<Preview | null>(null);
  const [busy, setBusy] = useState(false);
  const pick = async (file: File) => {
    try {
      const b64 = await fileToBase64(file);
      setData(b64);
      setPreview(await call<Preview>('import.preview', { dataBase64: b64 }));
    } catch (err) {
      setPreview(null);
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  const apply = async () => {
    if (!data) return;
    setBusy(true);
    try {
      await call('import.apply', { dataBase64: data });
      toast.show(t('export.restored'));
      onRestored?.();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(false);
    }
  };
  const rows = Object.entries(preview?.counts ?? {}).filter(([, n]) => n > 0);
  return (
    <div className="import-panel">
      <label className="btn">
        {t('export.pick')}
        <input
          className="visually-hidden"
          type="file"
          accept=".zip,application/zip"
          onChange={(e) => {
            const f = e.target.files?.[0];
            if (f) void pick(f);
          }}
        />
      </label>
      {preview && (
        <div className="import-preview" role="region" aria-label={t('export.previewTitle')}>
          <p className="small">
            {t('export.previewLine', { format: preview.format, schema: preview.schemaVersion, files: preview.blobs })}
          </p>
          <table className="simple-table">
            <thead>
              <tr>
                <th scope="col">{t('export.table')}</th>
                <th scope="col">{t('export.rows')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map(([name, n]) => (
                <tr key={name}>
                  <td>{name}</td>
                  <td>{n}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {preview.conflicts.map((c) => (
            <p key={c} className="error small">
              {c}
            </p>
          ))}
          <Button variant="primary" disabled={!preview.canApply || busy} onClick={() => void apply()}>
            {t('export.restore')}
          </Button>
        </div>
      )}
    </div>
  );
}

/** Settings → Export / Import. */
export function ExportImport() {
  const toast = useToast();
  const [busy, setBusy] = useState<string | null>(null);
  const download = async (command: string) => {
    setBusy(command);
    try {
      saveFile(await call<FilePayload>(command, {}));
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(null);
    }
  };
  return (
    <>
      <Card title={t('export.exportTitle')}>
        <p className="small muted">{t('export.exportBody')}</p>
        <div className="row wrap">
          <Button variant="primary" disabled={!!busy} onClick={() => void download('export.json')}>
            {busy === 'export.json' ? t('export.preparing') : t('export.full')}
          </Button>
          <Button disabled={!!busy} onClick={() => void download('export.csv')}>
            {busy === 'export.csv' ? t('export.preparing') : t('export.csv')}
          </Button>
        </div>
      </Card>
      <Card title={t('export.importTitle')}>
        <p className="small muted">{t('export.importBody')}</p>
        <ImportPanel />
      </Card>
    </>
  );
}
