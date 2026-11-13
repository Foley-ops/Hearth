import { useState, type ReactNode } from 'react';
import { call, type ApiError } from '../../../api/call';
import { Button, Dialog, useToast } from '../../../components';
import { t } from '../../../i18n';
import { saveFile, type FilePayload } from '../../../lib/download';

/** A declared plugin action (manifest `actions`). */
export interface PluginAction {
  id: string;
  label: string;
  confirm?: string | null;
}

export interface ActionResult {
  ok: boolean;
  message: string | null;
  drafts: string[];
  refused: number;
  download: FilePayload | null;
}

interface Asked {
  pluginId: string;
  action: PluginAction;
  params: Record<string, unknown>;
}

/**
 * Run plugin actions (Plugin API v1 §3, §6): ask first when the action declares `confirm`, then show
 * the result as a toast, say how many drafts now wait for approval, or save the returned file.
 */
export function usePluginAction(): {
  run: (pluginId: string, action: PluginAction, params?: Record<string, unknown>) => void;
  busy: boolean;
  dialog: ReactNode;
} {
  const toast = useToast();
  const [asked, setAsked] = useState<Asked | null>(null);
  const [busy, setBusy] = useState(false);
  const go = async ({ pluginId, action, params }: Asked) => {
    setBusy(true);
    try {
      const r = await call<ActionResult>('plugin.runAction', { pluginId, action: action.id, params });
      if (r.download) saveFile(r.download);
      const parts = [r.message ?? (r.ok ? t('pluginUi.actionDone', { label: action.label }) : null)];
      if (r.drafts.length) parts.push(t('pluginUi.draftsWaiting', { n: r.drafts.length }));
      if (r.refused) parts.push(t('pluginUi.draftsRefused', { n: r.refused }));
      const text = parts.filter(Boolean).join(' ');
      if (text) toast.show(text, r.ok ? {} : { tone: 'error' });
    } catch (e) {
      toast.show((e as ApiError).message, { tone: 'error' });
    } finally {
      setBusy(false);
    }
  };
  const run = (pluginId: string, action: PluginAction, params: Record<string, unknown> = {}) => {
    const a = { pluginId, action, params };
    if (action.confirm) setAsked(a);
    else void go(a);
  };
  const dialog = asked && (
    <Dialog open title={asked.action.label} onClose={() => setAsked(null)}>
      <p>{asked.action.confirm}</p>
      <div className="row">
        <Button
          variant="primary"
          onClick={() => {
            const a = asked;
            setAsked(null);
            void go(a);
          }}
        >
          {asked.action.label}
        </Button>
        <Button onClick={() => setAsked(null)}>{t('codeplugins.cancel')}</Button>
      </div>
    </Dialog>
  );
  return { run, busy, dialog };
}

/** The action a UI document's button or form names, from the plugin's declared actions. */
export function findAction(actions: PluginAction[] | undefined, id: string): PluginAction {
  return actions?.find((a) => a.id === id) ?? { id, label: id, confirm: null };
}
