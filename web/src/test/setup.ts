import '@testing-library/jest-dom/vitest';
import { cleanup } from '@testing-library/react';
import { afterEach } from 'vitest';

afterEach(() => {
  cleanup();
  // Clear the API test handler (see api/call.ts setTestHandler) without importing call.ts here,
  // so per-file module mocks still apply.
  (globalThis as Record<string, unknown>).__hearthTestHandler = null;
});
