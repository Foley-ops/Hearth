// One way to talk to the core: Tauri IPC on desktop, POST /api/{command} in a browser.
import { convertFileSrc, invoke } from '@tauri-apps/api/core';

export type ErrorCode = 'not_found' | 'forbidden' | 'invalid' | 'conflict' | 'unavailable' | 'internal';

export class ApiError extends Error {
  readonly code: ErrorCode;
  readonly status: number;
  readonly details: Record<string, unknown>;

  constructor(code: ErrorCode, message: string, status = 0, details: Record<string, unknown> = {}) {
    super(message);
    this.name = 'ApiError';
    this.code = code;
    this.status = status;
    this.details = details;
  }

  /** The server could not be reached (household mode offline). */
  get offline(): boolean {
    return this.code === 'unavailable' && this.status === 0;
  }
}

const STATUS_CODE: Record<number, ErrorCode> = {
  403: 'forbidden',
  404: 'not_found',
  409: 'conflict',
  422: 'invalid',
  503: 'unavailable',
};

let csrfToken: string | null = null;

export function setCsrfToken(token: string | null): void {
  csrfToken = token;
}

export function getCsrfToken(): string | null {
  return csrfToken;
}

export function isTauri(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

type ErrorBody = {
  error?: { code?: ErrorCode; message?: string; details?: Record<string, unknown> };
};

function toApiError(body: unknown, status: number): ApiError {
  const e = (body as ErrorBody | null)?.error;
  const code = e?.code ?? STATUS_CODE[status] ?? 'internal';
  return new ApiError(code, e?.message ?? 'Something went wrong', status, e?.details ?? {});
}

/** Learn the CSRF token from login responses and from `auth.status` (`me.csrfToken`). */
function remember(result: unknown): void {
  if (!result || typeof result !== 'object') return;
  const r = result as { csrfToken?: unknown; me?: { csrfToken?: unknown } | null };
  const token = typeof r.csrfToken === 'string' ? r.csrfToken : r.me?.csrfToken;
  if (typeof token === 'string') setCsrfToken(token);
}

type Handler = (command: string, payload: unknown) => Promise<unknown>;
const TEST_KEY = '__hearthTestHandler';
type WithHandler = { [TEST_KEY]?: Handler | null };

/** Tests only: answer every call with `handler` instead of a real transport. */
export function setTestHandler(handler: Handler | null): void {
  (globalThis as WithHandler)[TEST_KEY] = handler;
}

/** Call a core command. Resolves with the JSON result or rejects with ApiError. */
export async function call<T = unknown>(command: string, payload: unknown = {}): Promise<T> {
  const testHandler = (globalThis as WithHandler)[TEST_KEY];
  if (testHandler) return (await testHandler(command, payload)) as T;
  if (isTauri()) {
    try {
      const result = await invoke<T>('invoke_api', { command, payload });
      remember(result);
      return result;
    } catch (err) {
      throw toApiError(err, 0);
    }
  }
  const headers: Record<string, string> = { 'Content-Type': 'application/json' };
  if (csrfToken) headers['X-CSRF-Token'] = csrfToken;
  let res: Response;
  try {
    res = await fetch(`/api/${command}`, {
      method: 'POST',
      credentials: 'same-origin',
      headers,
      body: JSON.stringify(payload ?? {}),
    });
  } catch {
    throw new ApiError('unavailable', 'Hearth is not reachable right now', 0);
  }
  const body: unknown = await res.json().catch(() => null);
  if (!res.ok) throw toApiError(body, res.status);
  remember(body);
  return body as T;
}

/** Upload a file to an owner row (multipart on the server). */
export async function upload<T = unknown>(ownerType: string, ownerId: string, file: Blob, name = 'upload'): Promise<T> {
  if (isTauri()) {
    // No HTTP server inside the desktop window: send the bytes over IPC.
    const bytes = new Uint8Array(await file.arrayBuffer());
    let bin = '';
    for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    return call<T>('attachment.upload', { ownerType, ownerId, name, mime: file.type || null, dataBase64: btoa(bin) });
  }
  const form = new FormData();
  form.append('ownerType', ownerType);
  form.append('ownerId', ownerId);
  form.append('file', file, name);
  const headers: Record<string, string> = {};
  if (csrfToken) headers['X-CSRF-Token'] = csrfToken;
  let res: Response;
  try {
    res = await fetch('/api/upload', {
      method: 'POST',
      credentials: 'same-origin',
      headers,
      body: form,
    });
  } catch {
    throw new ApiError('unavailable', 'Hearth is not reachable right now', 0);
  }
  const body: unknown = await res.json().catch(() => null);
  if (!res.ok) throw toApiError(body, res.status);
  return body as T;
}

/**
 * URL that serves an attachment's bytes to the signed-in user. The desktop app has no HTTP server:
 * there the app's own file protocol answers (S387), and opening it shows the file in a Hearth window.
 */
export function attachmentUrl(id: string): string {
  if (isTauri()) return convertFileSrc(id, 'hearth-file');
  return `/api/attachment/${encodeURIComponent(id)}`;
}
