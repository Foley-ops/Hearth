import '@testing-library/jest-dom/vitest';
import { cleanup, configure } from '@testing-library/react';
import { afterEach } from 'vitest';

// findBy*/waitFor default to 1 s; under the full suite (scripts/check.sh) a loaded machine can take
// longer to settle a mutation and its toast, so give them 3 s. Tests that pass are unaffected.
configure({ asyncUtilTimeout: 3000 });

afterEach(() => {
  cleanup();
  // Clear the API test handler (see api/call.ts setTestHandler) without importing call.ts here,
  // so per-file module mocks still apply.
  (globalThis as Record<string, unknown>).__hearthTestHandler = null;
});
