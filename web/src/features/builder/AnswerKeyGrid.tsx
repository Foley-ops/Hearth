import { useEffect, useState } from 'react';
import { useCommand, useMutationCommand } from '../../api/hooks';
import { Button, Card, useToast } from '../../components';
import { t } from '../../i18n';

export interface KeyEntry {
  problemLabel: string;
  answer: string;
  requireLowestTerms: boolean;
}

/** Guardian-only: type answers from your own solutions manual. Never shown to students. */
export function AnswerKeyGrid({ textbookId, labels }: { textbookId: string; labels: string[] }) {
  const keys = useCommand<KeyEntry[]>('answerKey.list', { textbookId });
  const save = useMutationCommand<KeyEntry[]>('answerKey.set', ['answerKey.']);
  const toast = useToast();
  const [rows, setRows] = useState<Record<string, KeyEntry>>({});
  const labelKey = labels.join('|');
  useEffect(() => {
    const known = new Map((keys.data ?? []).map((k) => [k.problemLabel, k]));
    setRows(
      Object.fromEntries(
        labels.map((l) => [l, known.get(l) ?? { problemLabel: l, answer: '', requireLowestTerms: false }]),
      ),
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [keys.data, labelKey]);
  if (labels.length === 0) return null;
  const set = (l: string, patch: Partial<KeyEntry>) => setRows((r) => ({ ...r, [l]: { ...r[l], ...patch } }));
  return (
    <Card title={t('answerKey.title')} actions={<span className="muted small">{t('answerKey.private')}</span>}>
      <div
        className="table-wrap"
        tabIndex={0}
        role="region"
        aria-label={t('common.tableOf', { name: t('answerKey.title') })}
      >
        <table className="table">
          <thead>
            <tr>
              <th scope="col">{t('answerKey.problem')}</th>
              <th scope="col">{t('answerKey.answer')}</th>
              <th scope="col">{t('answerKey.lowest')}</th>
            </tr>
          </thead>
          <tbody>
            {labels.map((l) => (
              <tr key={l}>
                <td style={{ fontWeight: 600 }}>{l}</td>
                <td>
                  <label className="visually-hidden" htmlFor={`key-${l}`}>
                    {t('answerKey.answerFor', { label: l })}
                  </label>
                  <input
                    id={`key-${l}`}
                    className="input"
                    value={rows[l]?.answer ?? ''}
                    onChange={(e) => set(l, { answer: e.target.value })}
                    placeholder="e.g. 7/12"
                  />
                </td>
                <td>
                  <label className="check">
                    <input
                      type="checkbox"
                      checked={rows[l]?.requireLowestTerms ?? false}
                      onChange={(e) => set(l, { requireLowestTerms: e.target.checked })}
                    />
                    <span className="visually-hidden">{t('answerKey.lowestFor', { label: l })}</span>
                  </label>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <div className="row">
        <Button
          variant="primary"
          onClick={() =>
            save.mutate(
              { textbookId, entries: labels.map((l) => rows[l]) },
              { onSuccess: () => toast.show(t('answerKey.saved')) },
            )
          }
        >
          {t('answerKey.save')}
        </Button>
        <span className="muted small">{t('answerKey.note')}</span>
      </div>
    </Card>
  );
}
