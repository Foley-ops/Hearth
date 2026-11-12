import { useState } from 'react';
import { useSearchParams } from 'react-router';
import { Button, TabPanel, Tabs } from '../../components';
import { t } from '../../i18n';
import { AddBookDialog } from './AddBookDialog';
import { ReadingTab } from './ReadingTab';
import { TextbooksTab } from './TextbooksTab';
import './books.css';

type Tab = 'textbooks' | 'reading';

export function BooksPage() {
  const [params, setParams] = useSearchParams();
  const tab: Tab = params.get('tab') === 'reading' ? 'reading' : 'textbooks';
  const [adding, setAdding] = useState<{ kind: 'reading' | 'textbook'; courseId?: string } | null>(null);
  return (
    <main className="page">
      <header className="page-header">
        <div className="titles">
          <span className="eyebrow">{t('books.eyebrow')}</span>
          <h1>{t('books.title')}</h1>
        </div>
        <div className="row">
          <Tabs
            label={t('books.sections')}
            idPrefix="books"
            value={tab}
            onChange={(v) => setParams({ tab: v })}
            tabs={[
              { value: 'textbooks', label: t('books.textbooks') },
              { value: 'reading', label: t('books.readingLog') },
            ]}
          />
          <Button variant="primary" onClick={() => setAdding({ kind: tab === 'reading' ? 'reading' : 'textbook' })}>
            {t('books.addBook')}
          </Button>
        </div>
      </header>
      <TabPanel idPrefix="books" value={tab}>
        {tab === 'textbooks' ? (
          <TextbooksTab onAddTextbook={(courseId) => setAdding({ kind: 'textbook', courseId })} />
        ) : (
          <ReadingTab />
        )}
      </TabPanel>
      {adding && <AddBookDialog kind={adding.kind} courseId={adding.courseId} onClose={() => setAdding(null)} />}
    </main>
  );
}
