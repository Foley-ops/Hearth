import { fireEvent, screen, waitFor } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { sanitize, TypedEditor, wordCount } from './TypedEditor';

test('sanitizer strips scripts, attributes and unknown tags', () => {
  expect(sanitize('<b onclick="x()">Jim</b><script>alert(1)</script>')).toBe('<b>Jim</b>');
  expect(sanitize('<ol><li>Intro</li></ol><img src=x onerror=alert(1)><a href="j">link</a>')).toBe(
    '<ol><li>Intro</li></ol>link',
  );
  expect(wordCount('<p>Jim hides in the <b>apple</b> barrel</p>')).toBe(6);
});

test('saves sanitized text on blur and shows the word count', async () => {
  const calls = mockApi({ 'submission.saveDraft': {} });
  const { container } = renderAt(<TypedEditor submissionId="s1" initial="<p>Treasure</p>" />);
  const box = screen.getByRole('textbox', { name: 'Your work' });
  box.innerHTML = '<p>Treasure Island outline</p><script>alert(1)</script>';
  fireEvent.input(box);
  expect(screen.getByText('3 words · your parent can comment right on the text')).toBeInTheDocument();
  fireEvent.blur(box);
  await waitFor(() => expect(calls.length).toBe(1));
  expect(calls[0].payload).toEqual({ id: 's1', textBody: '<p>Treasure Island outline</p>' });
  expect(await screen.findByText('Saved just now')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});
