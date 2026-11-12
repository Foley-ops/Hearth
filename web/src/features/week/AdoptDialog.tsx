import { useQueryClient } from '@tanstack/react-query';
import { useState } from 'react';
import { call, type ApiError } from '../../api/call';
import { Button, Dialog, SelectField, useToast } from '../../components';
import { t } from '../../i18n';
import type { Category } from '../settings/CategoriesSettings';
import type { Occurrence } from './types';

/** Make an event from another calendar a Hearth block (the ghost disappears). */
export function AdoptDialog({
  occ,
  categories,
  onClose,
}: {
  occ: Occurrence;
  categories: Category[];
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const toast = useToast();
  const lane = occ.studentIds[0];
  const preferred =
    categories.find((c) => (lane ? c.studentId === lane && c.kind === 'academic' : c.kind === 'appointment')) ??
    categories[0];
  const [categoryId, setCategoryId] = useState(preferred?.id ?? '');
  const adopt = async () => {
    try {
      await call('calendar.adoptEvent', { externalEventId: occ.blockId, categoryId });
      toast.show(t('week.adopted', { title: occ.title }));
      await qc.invalidateQueries({ predicate: (q) => String(q.queryKey[0]).startsWith('schedule.') });
      onClose();
    } catch (err) {
      toast.show((err as ApiError).message, { tone: 'error' });
    }
  };
  return (
    <Dialog
      open
      title={t('week.adoptTitle', { title: occ.title })}
      onClose={onClose}
      actions={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={!categoryId} onClick={() => void adopt()}>
            {t('week.adopt')}
          </Button>
        </>
      }
    >
      <p>{t('week.adoptBody')}</p>
      <SelectField label={t('week.category')} value={categoryId} onChange={(e) => setCategoryId(e.target.value)}>
        {categories.map((c) => (
          <option key={c.id} value={c.id}>
            {c.label}
          </option>
        ))}
      </SelectField>
    </Dialog>
  );
}
