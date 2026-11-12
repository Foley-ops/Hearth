import { fireEvent, screen, waitFor } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { axeViolations } from '../../test/axe';
import { mockApi, renderAt } from '../../test/render';
import { downscale, fitWithin, PhotoButton, Thumbs } from './Uploads';

afterEach(() => vi.unstubAllGlobals());

// Same bytes as fixtures/uploads/tiny.png.
const png = Uint8Array.from(
  atob('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg=='),
  (c) => c.charCodeAt(0),
);

test('long edge is capped at 2400px', () => {
  expect(fitWithin(4000, 3000)).toEqual({ w: 2400, h: 1800 });
  expect(fitWithin(3000, 4000)).toEqual({ w: 1800, h: 2400 });
  expect(fitWithin(800, 600)).toEqual({ w: 800, h: 600 });
});

test('downscale passes small images and non-images through', async () => {
  const file = new File([png], 'tiny.png', { type: 'image/png' });
  vi.stubGlobal('createImageBitmap', async () => ({ width: 1, height: 1 }));
  expect(await downscale(file)).toBe(file);
  const pdf = new File(['%PDF'], 'a.pdf', { type: 'application/pdf' });
  expect(await downscale(pdf)).toBe(pdf);
});

test('adding a photo uploads it; thumbnails can be removed before turn-in', async () => {
  const calls = mockApi({ 'attachment.delete': { ok: true } });
  const fetchMock = vi
    .fn()
    .mockResolvedValue(
      new Response(JSON.stringify({ id: 'f1', mime: 'image/png', originalName: '4.3.1 · tiny.png' }), { status: 200 }),
    );
  vi.stubGlobal('fetch', fetchMock);
  const onDone = vi.fn();
  renderAt(<PhotoButton ownerId="s1" label="4.3.1" count={0} onDone={onDone} />);
  const input = screen.getByLabelText(/Add photo/) as HTMLInputElement;
  expect(input).toHaveAttribute('accept', 'image/*,application/pdf');
  fireEvent.change(input, { target: { files: [new File([png], 'tiny.png', { type: 'image/png' })] } });
  await waitFor(() => expect(onDone).toHaveBeenCalled());
  const form = fetchMock.mock.calls[0][1].body as FormData;
  expect(form.get('ownerType')).toBe('submission');
  expect((form.get('file') as File).name).toBe('4.3.1 · tiny.png');

  const onChange = vi.fn();
  const { container } = renderAt(
    <Thumbs files={[{ id: 'f1', mime: 'image/png', originalName: '4.3.1 · tiny.png' }]} editable onChange={onChange} />,
  );
  expect(screen.getByRole('img', { name: '4.3.1 · tiny.png' })).toHaveAttribute('src', '/api/attachment/f1');
  fireEvent.click(screen.getByRole('button', { name: 'Remove 4.3.1 · tiny.png' }));
  await waitFor(() => expect(onChange).toHaveBeenCalled());
  expect(calls.find((c) => c.command === 'attachment.delete')?.payload).toEqual({ id: 'f1' });
  expect(await axeViolations(container)).toEqual([]);
});
