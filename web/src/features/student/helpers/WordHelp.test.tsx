import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { afterEach, describe, expect, test, vi } from 'vitest';
import { ApiError } from '../../../api/call';
import { axeViolations } from '../../../test/axe';
import { STEP, VIEWPORTS, WORD, deviceVoice, draft, entry, helperStatus, renderPortal, work } from './fixtures';

afterEach(() => {
  vi.unstubAllGlobals();
  window.getSelection()?.removeAllRanges();
  delete (document as { caretRangeFromPoint?: unknown }).caretRangeFromPoint;
});

const ON = { 'helper.status': helperStatus([entry('word_help')]) };

/** The text node holding `text` under `root`. */
function textNode(root: Element, text: string): Text {
  const walker = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) if (n.textContent?.includes(text)) return n as Text;
  throw new Error(`no text ${text}`);
}

/** Select `word` inside the element showing `inText`, as a mouse would. */
function select(inText: string, word: string) {
  const el = screen.getByText(inText);
  const node = textNode(el, word);
  const at = node.textContent!.indexOf(word);
  const r = document.createRange();
  r.setStart(node, at);
  r.setEnd(node, at + word.length);
  act(() => {
    const s = window.getSelection()!;
    s.removeAllRanges();
    s.addRange(r);
    document.dispatchEvent(new Event('selectionchange'));
  });
}

describe.each(VIEWPORTS)('word help on the %s layout', (layout, width, coarse) => {
  test('a selected word on the page: its meaning, an example, Hear it and This looks wrong', async () => {
    const spoken = deviceVoice();
    const { calls, container } = renderPortal(width, coarse, {
      ...ON,
      'helper.wordHelp': WORD,
      'helper.flag': { ok: true },
    });
    expect(await screen.findByText(STEP)).toBeInTheDocument();
    expect(container.querySelector(`[data-layout="${layout}"]`)).not.toBeNull();
    select(STEP, 'fraction');
    fireEvent.click(await screen.findByRole('button', { name: 'What does “fraction” mean?' }));
    const card = await screen.findByRole('region', { name: '“fraction”' });
    expect(calls.find((c) => c.command === 'helper.wordHelp')?.payload).toEqual({
      word: 'fraction',
      from: 'page',
      sentence: STEP,
      assignmentId: 'a1',
    });
    expect(within(card).getByText('AI helper')).toBeInTheDocument();
    expect(within(card).getByText(WORD.meaning!)).toBeInTheDocument();
    expect(within(card).getByText('Example: I ate a fraction of the cake.')).toBeInTheDocument();
    expect(within(card).getByText(/The helper can make mistakes/)).toBeInTheDocument();
    fireEvent.click(within(card).getByRole('button', { name: 'Hear what “fraction” means' }));
    expect(spoken.at(-1)).toBe(`${WORD.meaning} ${WORD.example}`);
    fireEvent.click(within(card).getByRole('button', { name: 'This looks wrong' }));
    await waitFor(() =>
      expect(calls.find((c) => c.command === 'helper.flag')?.payload).toEqual({ sessionId: 'w1', turn: 2 }),
    );
    expect(await within(card).findByText('Thanks. Your parent will see it.')).toBeInTheDocument();
    expect(await axeViolations(container)).toEqual([]);
  });

  test('a word in her own writing is asked about with no sentence', async () => {
    const { calls } = renderPortal(width, coarse, { ...ON, 'helper.wordHelp': { ...WORD, word: 'work' } });
    const editor = await screen.findByRole('textbox', { name: 'Your work' });
    await waitFor(() => expect(editor).toHaveTextContent('My work so far'));
    const node = textNode(editor, 'work');
    const r = document.createRange();
    r.setStart(node, 3);
    r.setEnd(node, 7);
    act(() => {
      window.getSelection()!.addRange(r);
      document.dispatchEvent(new Event('selectionchange'));
    });
    fireEvent.click(await screen.findByRole('button', { name: 'What does “work” mean?' }));
    await waitFor(() =>
      expect(calls.find((c) => c.command === 'helper.wordHelp')?.payload).toEqual({
        word: 'work',
        from: 'ownWork',
        assignmentId: 'a1',
      }),
    );
  });

  test('not a word: "Pick one word (letters only)." and nothing is sent', async () => {
    const { calls } = renderPortal(width, coarse, {
      ...ON,
      'submission.getOrCreateDraft': draft(work({ steps: [{ id: 's1', label: 'Write 3/4 as a decimal' }] })),
    });
    expect(await screen.findByText('Write 3/4 as a decimal')).toBeInTheDocument();
    select('Write 3/4 as a decimal', '3/4');
    fireEvent.click(screen.getByRole('button', { name: 'Word help' }));
    expect(await screen.findByText('Pick one word (letters only).')).toBeInTheDocument();
    expect(calls.some((c) => c.command === 'helper.wordHelp')).toBe(false);
  });

  test('word mode: tap a word (the tap does nothing else); a refusal shows the server’s words', async () => {
    let n = 0;
    const { calls, container } = renderPortal(width, coarse, {
      ...ON,
      'helper.wordHelp': () =>
        n++ === 0 ? WORD : new ApiError('unavailable', 'The helper isn’t turned on for you.', 503),
    });
    const step = await screen.findByText(STEP);
    const node = textNode(step, 'fraction');
    (document as { caretRangeFromPoint?: unknown }).caretRangeFromPoint = () => {
      const r = document.createRange();
      r.setStart(node, node.textContent!.indexOf('fraction') + 3);
      return r;
    };
    const toggle = screen.getByRole('button', { name: 'Word help' });
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByText('Word help is on. Tap a word.')).toBeInTheDocument();
    fireEvent.click(step, { clientX: 10, clientY: 10 });
    expect(await screen.findByText(WORD.meaning!)).toBeInTheDocument();
    expect(calls.find((c) => c.command === 'helper.wordHelp')?.payload).toMatchObject({
      word: 'fraction',
      from: 'page',
    });
    expect(calls.some((c) => c.command === 'submission.saveDraft')).toBe(false);
    fireEvent.click(step, { clientX: 10, clientY: 10 });
    expect(await screen.findByText('The helper isn’t turned on for you.')).toBeInTheDocument();
    fireEvent.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'false');
    expect(await axeViolations(container)).toEqual([]);
  });
});

test('word help is never offered when it is off for the student', async () => {
  renderPortal(1280, false, { 'helper.status': helperStatus([entry('dictation')]) });
  expect(await screen.findByText(STEP)).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Word help' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Hear it' })).toBeNull();
});
