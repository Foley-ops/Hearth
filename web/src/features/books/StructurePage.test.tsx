import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderRoutes, signedInGuardian } from '../../test/render';
import { prealgebra, tree } from './BooksPage.test';
import { StructurePage } from './StructurePage';

test('quick entry form and editable tree', async () => {
  const calls = signedInGuardian({
    'textbook.list': [prealgebra],
    'structure.get': tree,
    'structure.quickEntry': tree,
    'structure.upsertNode': {},
    'structure.deleteNode': {},
  });
  const { container } = renderRoutes(
    [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }],
    '/books/textbooks/tb1/structure',
  );
  expect(await screen.findByRole('heading', { name: 'Structure · Prealgebra' })).toBeInTheDocument();
  const quick = screen.getByRole('region', { name: 'Quick entry' });
  fireEvent.change(within(quick).getByLabelText('Chapters'), { target: { value: '15' } });
  fireEvent.change(within(quick).getByLabelText('Sections per chapter'), { target: { value: '7, 5' } });
  fireEvent.change(within(quick).getByLabelText('Exercises per section'), { target: { value: '6' } });
  fireEvent.click(within(quick).getByRole('button', { name: 'Build structure' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'structure.quickEntry')).toBe(true));
  expect(calls.find((c) => c.command === 'structure.quickEntry')?.payload).toMatchObject({
    textbookId: 'tb1',
    chapters: 15,
    sectionsPerChapter: [7, 5],
    exercisesPerSection: [6],
    chapterEndSets: ['Review Problems', 'Challenge Problems'],
  });
  const title = screen.getByLabelText('Title of Chapter 2');
  expect(title).toHaveValue('Exponents');
  fireEvent.change(title, { target: { value: 'Exponents and roots' } });
  fireEvent.blur(title);
  await waitFor(() => expect(calls.some((c) => c.command === 'structure.upsertNode')).toBe(true));
  expect(calls.find((c) => c.command === 'structure.upsertNode')?.payload).toMatchObject({
    id: 'c2',
    title: 'Exponents and roots',
    kind: 'chapter',
  });
  fireEvent.change(screen.getByLabelText('Status of Section 2.2'), { target: { value: 'done' } });
  fireEvent.click(screen.getByRole('button', { name: 'Delete Chapter 3' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'structure.deleteNode')).toBe(true));
  expect(await axeViolations(container)).toEqual([]);
});

test('share as a self-checked .hpack, and imported packs show their review status', async () => {
  const calls = signedInGuardian({
    'textbook.list': [{ ...prealgebra, structurePackId: 'review:unreviewed' }],
    'structure.get': tree,
    'structure.exportPack': { fileName: 'prealgebra.structure.hpack', mime: 'application/zip', dataBase64: 'UEs=' },
  });
  const created = vi.spyOn(URL, 'createObjectURL').mockReturnValue('blob:x');
  vi.spyOn(URL, 'revokeObjectURL').mockImplementation(() => {});
  vi.spyOn(HTMLAnchorElement.prototype, 'click').mockImplementation(() => {});
  const { container } = renderRoutes(
    [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }],
    '/books/textbooks/tb1/structure',
  );
  expect(await screen.findByText('Shared structure · unreviewed')).toBeInTheDocument();
  fireEvent.click(screen.getByLabelText('I checked it against my copy'));
  fireEvent.click(screen.getByRole('button', { name: 'Share as pack (.hpack)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'structure.exportPack',
      payload: { textbookId: 'tb1', reviewStatus: 'self_checked', format: 'hpack' },
    }),
  );
  await waitFor(() => expect(created).toHaveBeenCalled());
  expect(await axeViolations(container)).toEqual([]);
  vi.restoreAllMocks();
});

test('practice like this (AI): hidden when off; with practice_set on, each chapter and section asks with its difficulty', async () => {
  const handlers = (on: boolean) => ({
    'textbook.list': [prealgebra],
    'structure.get': tree,
    'ai.features': { features: on ? [{ key: 'practice_set', label: 'Practice sets' }] : [], inbox: true },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1', 'd2'], summary: 'Extra practice: exponents', status: 'pending' },
      error: null,
    },
  });
  const route = [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }];

  signedInGuardian(handlers(false));
  const off = renderRoutes(route, '/books/textbooks/tb1/structure');
  expect(await screen.findByLabelText('Status of Section 2.2')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Practice like this (AI)' })).toBeNull();
  expect(screen.queryByLabelText('Difficulty for practice on Section 2.2')).toBeNull();
  off.unmount();

  const calls = signedInGuardian(handlers(true));
  const { container } = renderRoutes(route, '/books/textbooks/tb1/structure');
  await screen.findByLabelText('Difficulty for practice on Section 2.2');
  // Three chapters and five sections: one button each.
  expect(screen.getAllByRole('button', { name: 'Practice like this (AI)' })).toHaveLength(8);
  const row = (label: string) => screen.getByLabelText(`Status of ${label}`).closest('.structure-row') as HTMLElement;
  fireEvent.click(within(row('Section 1.1')).getByRole('button', { name: 'Practice like this (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'practice_set', input: { nodeId: 's11', difficulty: 'same' } },
    }),
  );
  expect(await within(row('Section 1.1')).findByRole('status')).toHaveTextContent('Extra practice: exponents');
  fireEvent.change(screen.getByLabelText('Difficulty for practice on Chapter 2'), { target: { value: 'harder' } });
  fireEvent.click(within(row('Chapter 2')).getByRole('button', { name: 'Practice like this (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'practice_set', input: { nodeId: 'c2', difficulty: 'harder' } },
    }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('spaced review quiz (AI): hidden when off; with spaced_review on, the header asks for the textbook', async () => {
  const handlers = (on: boolean) => ({
    'textbook.list': [prealgebra],
    'structure.get': tree,
    'ai.features': { features: on ? [{ key: 'spaced_review', label: 'Spaced review quizzes' }] : [], inbox: true },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1', 'd2'], summary: 'Review quiz: exponents', status: 'pending' },
      error: null,
    },
  });
  const route = [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }];

  signedInGuardian(handlers(false));
  const off = renderRoutes(route, '/books/textbooks/tb1/structure');
  expect(await screen.findByLabelText('Status of Section 2.2')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Spaced review quiz (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian(handlers(true));
  const { container } = renderRoutes(route, '/books/textbooks/tb1/structure');
  const button = await screen.findByRole('button', { name: 'Spaced review quiz (AI)' });
  // One for the book, in the header; the rows keep only what practice_set adds (off here).
  expect(screen.getAllByRole('button', { name: 'Spaced review quiz (AI)' })).toHaveLength(1);
  expect(screen.queryByRole('button', { name: 'Practice like this (AI)' })).toBeNull();
  fireEvent.click(button);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'spaced_review', input: { textbookId: 'tb1' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Review quiz: exponents/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('decodable story (AI): hidden when off; with decodable_text on, the header asks for the textbook', async () => {
  const handlers = (on: boolean) => ({
    'textbook.list': [prealgebra],
    'structure.get': tree,
    'ai.features': { features: on ? [{ key: 'decodable_text', label: 'Decodable text' }] : [], inbox: true },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1'], summary: 'Decodable story: Sam and the Cap (Eli)', status: 'pending' },
      error: null,
    },
  });
  const route = [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }];

  signedInGuardian(handlers(false));
  const off = renderRoutes(route, '/books/textbooks/tb1/structure');
  expect(await screen.findByLabelText('Status of Section 2.2')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Decodable story (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian(handlers(true));
  const { container } = renderRoutes(route, '/books/textbooks/tb1/structure');
  const button = await screen.findByRole('button', { name: 'Decodable story (AI)' });
  expect(screen.getAllByRole('button', { name: 'Decodable story (AI)' })).toHaveLength(1);
  fireEvent.click(button);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'decodable_text', input: { textbookId: 'tb1' } },
    }),
  );
  expect(await screen.findByText(/Draft ready: Decodable story: Sam and the Cap/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('vocabulary and flashcards (AI): hidden when off; with vocabulary on, each chapter and section asks for itself', async () => {
  const handlers = (on: boolean) => ({
    'textbook.list': [prealgebra],
    'structure.get': tree,
    'ai.features': { features: on ? [{ key: 'vocabulary', label: 'Vocabulary' }] : [], inbox: true },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1', 'd2'], summary: 'Words for exponents', status: 'pending' },
      error: null,
    },
  });
  const route = [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }];

  signedInGuardian(handlers(false));
  const off = renderRoutes(route, '/books/textbooks/tb1/structure');
  expect(await screen.findByLabelText('Status of Section 2.2')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Vocabulary and flashcards (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian(handlers(true));
  const { container } = renderRoutes(route, '/books/textbooks/tb1/structure');
  await screen.findAllByRole('button', { name: 'Vocabulary and flashcards (AI)' });
  // Three chapters and five sections: one button each; practice_set is off, so no difficulty.
  expect(screen.getAllByRole('button', { name: 'Vocabulary and flashcards (AI)' })).toHaveLength(8);
  expect(screen.queryByLabelText('Difficulty for practice on Section 2.2')).toBeNull();
  expect(screen.queryByRole('button', { name: 'Practice like this (AI)' })).toBeNull();
  const row = (label: string) => screen.getByLabelText(`Status of ${label}`).closest('.structure-row') as HTMLElement;
  fireEvent.click(within(row('Section 1.1')).getByRole('button', { name: 'Vocabulary and flashcards (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({ command: 'ai.run', payload: { feature: 'vocabulary', input: { nodeId: 's11' } } }),
  );
  expect(await within(row('Section 1.1')).findByRole('status')).toHaveTextContent('Words for exponents');
  expect(await axeViolations(container)).toEqual([]);
});

test('word problems (AI): hidden when off; with word_problems on, each chapter and section asks for itself', async () => {
  const handlers = (on: boolean) => ({
    'textbook.list': [prealgebra],
    'structure.get': tree,
    'ai.features': { features: on ? [{ key: 'word_problems', label: 'Word problems' }] : [], inbox: true },
    'ai.run': { runId: 'r1' },
    'ai.run.poll': {
      seq: 1,
      done: true,
      result: { draftIds: ['d1', 'd2'], summary: 'Horse and baking exponents', status: 'pending' },
      error: null,
    },
  });
  const route = [{ path: '/books/textbooks/:id/structure', element: <StructurePage /> }];

  signedInGuardian(handlers(false));
  const off = renderRoutes(route, '/books/textbooks/tb1/structure');
  expect(await screen.findByLabelText('Status of Section 2.2')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Word problems (AI)' })).toBeNull();
  off.unmount();

  const calls = signedInGuardian(handlers(true));
  const { container } = renderRoutes(route, '/books/textbooks/tb1/structure');
  await screen.findAllByRole('button', { name: 'Word problems (AI)' });
  expect(screen.getAllByRole('button', { name: 'Word problems (AI)' })).toHaveLength(8);
  expect(screen.queryByRole('button', { name: 'Vocabulary and flashcards (AI)' })).toBeNull();
  const row = (label: string) => screen.getByLabelText(`Status of ${label}`).closest('.structure-row') as HTMLElement;
  fireEvent.click(within(row('Section 2.2')).getByRole('button', { name: 'Word problems (AI)' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.run',
      payload: { feature: 'word_problems', input: { nodeId: 's22' } },
    }),
  );
  expect(await within(row('Section 2.2')).findByRole('status')).toHaveTextContent('Horse and baking exponents');
  expect(await axeViolations(container)).toEqual([]);
});
