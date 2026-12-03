import { afterEach, describe, expect, test, vi } from 'vitest';

const invoke = vi.fn();
vi.mock('@tauri-apps/api/core', async (actual) => ({
  ...(await actual<typeof import('@tauri-apps/api/core')>()),
  invoke: (...args: unknown[]) => invoke(...args),
}));

import { ApiError, attachmentUrl, call, getCsrfToken, setCsrfToken } from './call';

afterEach(() => {
  vi.unstubAllGlobals();
  invoke.mockReset();
  setCsrfToken(null);
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

function jsonResponse(status: number, body: unknown) {
  return new Response(JSON.stringify(body), {
    status,
    headers: { 'Content-Type': 'application/json' },
  });
}

describe('fetch transport', () => {
  test('posts JSON with the CSRF header and remembers new tokens', async () => {
    const fetchMock = vi.fn().mockResolvedValue(jsonResponse(200, { csrfToken: 'abc', ok: true }));
    vi.stubGlobal('fetch', fetchMock);
    setCsrfToken('old');
    const r = await call<{ ok: boolean }>('auth.login', { login: 'x' });
    expect(r.ok).toBe(true);
    const [url, init] = fetchMock.mock.calls[0];
    expect(url).toBe('/api/auth.login');
    expect(init.method).toBe('POST');
    expect(init.headers['X-CSRF-Token']).toBe('old');
    expect(JSON.parse(init.body)).toEqual({ login: 'x' });
    expect(getCsrfToken()).toBe('abc');
  });

  test('learns the CSRF token from auth.status after a reload', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(jsonResponse(200, { signedIn: true, me: { csrfToken: 'fromStatus' } })),
    );
    await call('auth.status');
    expect(getCsrfToken()).toBe('fromStatus');
  });

  test('maps error bodies to ApiError', async () => {
    vi.stubGlobal(
      'fetch',
      vi.fn().mockResolvedValue(
        jsonResponse(422, {
          error: { code: 'invalid', message: 'Name is required', details: { field: 'name' } },
        }),
      ),
    );
    const err = await call('student.create').catch((e: unknown) => e);
    expect(err).toBeInstanceOf(ApiError);
    expect((err as ApiError).code).toBe('invalid');
    expect((err as ApiError).status).toBe(422);
    expect((err as ApiError).details.field).toBe('name');
  });

  test('network failure is offline', async () => {
    vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')));
    const err = (await call('today.summary').catch((e: unknown) => e)) as ApiError;
    expect(err.offline).toBe(true);
  });
});

describe('tauri transport', () => {
  test('uses invoke_api inside Tauri', async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invoke.mockResolvedValue({ setupNeeded: true });
    const fetchMock = vi.fn();
    vi.stubGlobal('fetch', fetchMock);
    const r = await call<{ setupNeeded: boolean }>('auth.status', {});
    expect(r.setupNeeded).toBe(true);
    expect(invoke).toHaveBeenCalledWith('invoke_api', { command: 'auth.status', payload: {} });
    expect(fetchMock).not.toHaveBeenCalled();
  });

  test('IPC errors become ApiError', async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invoke.mockRejectedValue({ error: { code: 'forbidden', message: 'guardian only' } });
    const err = (await call('household.update').catch((e: unknown) => e)) as ApiError;
    expect(err.code).toBe('forbidden');
  });
});

describe('attachment addresses', () => {
  test('a browser asks the server', () => {
    expect(attachmentUrl('01JF8ZQ3K2')).toBe('/api/attachment/01JF8ZQ3K2');
  });

  test("the desktop app asks its own file protocol (S387), in Tauri's form for each system", () => {
    // Tauri's own convertFileSrc: `http://<scheme>.localhost/<path>` on Windows and Android,
    // `<scheme>://localhost/<path>` elsewhere. The desktop shell answers `hearth-file` (files.rs).
    const internals = (form: 'windows' | 'other') => ({
      convertFileSrc: (path: string, protocol: string) =>
        form === 'windows'
          ? `http://${protocol}.localhost/${encodeURIComponent(path)}`
          : `${protocol}://localhost/${encodeURIComponent(path)}`,
    });
    const w = window as unknown as Record<string, unknown>;
    w.__TAURI_INTERNALS__ = internals('windows');
    expect(attachmentUrl('01JF8ZQ3K2')).toBe('http://hearth-file.localhost/01JF8ZQ3K2');
    w.__TAURI_INTERNALS__ = internals('other');
    expect(attachmentUrl('01JF8ZQ3K2')).toBe('hearth-file://localhost/01JF8ZQ3K2');
  });
});
