import { QueryClient, QueryClientProvider } from '@tanstack/react-query';
import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, expect, test } from 'vitest';
import { ApiError } from '../../api/call';
import { ToastProvider } from '../../components';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { AISettings, type AiOverview, type Connection } from './AISettings';

const off = { enabled: false, modelId: null, allowCloud: null, monthlyBudgetCents: null };

function overview(): AiOverview {
  return {
    secrets: 'keychain',
    hosted: false,
    providers: [
      {
        id: 'p1',
        kind: 'openai_compat',
        label: 'Ollama',
        baseUrl: 'http://localhost:11434/v1',
        locality: 'local',
        hasKey: false,
        monthlyBudgetCents: null,
        spentCents: 0,
        models: [
          {
            id: 'm1',
            name: 'llama3.1:8b',
            tier: 'small',
            caps: { tools: true, jsonSchema: true, images: false, contextTokens: 32768 },
            probedAt: '2026-11-13T00:00:00Z',
            priceInCentsPerMtok: null,
            priceOutCentsPerMtok: null,
          },
        ],
      },
      {
        id: 'p2',
        kind: 'anthropic',
        label: 'Anthropic API',
        baseUrl: 'https://api.anthropic.com',
        locality: 'cloud',
        hasKey: true,
        monthlyBudgetCents: 500,
        spentCents: 42,
        models: [
          {
            id: 'm2',
            name: 'claude-haiku-5-5',
            tier: null,
            caps: null,
            probedAt: null,
            priceInCentsPerMtok: 10,
            priceOutCentsPerMtok: 50,
          },
        ],
      },
    ],
    features: [
      {
        key: 'syllabus',
        label: 'Syllabus',
        class: 'D1',
        tier: 'small',
        audience: 'adult',
        available: true,
        setting: off,
      },
      {
        key: 'weekly_digest',
        label: 'Weekly digest',
        class: 'D2',
        tier: 'small',
        audience: 'guardian',
        available: false,
        setting: off,
      },
    ],
    plugins: [{ pluginId: 'org.example.reading', name: 'Reading minutes', setting: off }],
    students: [
      {
        id: 'eli',
        name: 'Eli',
        features: [{ key: 'hint_tutor', label: 'Hint tutor', available: false, enabled: false, dailyMinutes: null }],
      },
    ],
    privateTerms: ['12 Oak Lane'],
  };
}

test('providers: models with what they can do, the budget, and where the key is', async () => {
  const calls = signedInGuardian({
    'ai.settings': overview(),
    'ai.model.probe': { tools: true },
    'ai.provider.refreshModels': { models: [] },
    'ai.model.update': { ok: true },
  });
  const { container } = renderAt(<AISettings />);
  const local = await screen.findByRole('region', { name: 'On this computer' });
  expect(screen.getByText('Nothing uses the cloud.')).toBeInTheDocument();
  const models = within(local).getByRole('list', { name: 'Models of Ollama' });
  expect(within(models).getByText('✓ Tools')).toBeInTheDocument();
  expect(within(models).getByText('✗ Images')).toBeInTheDocument();
  expect(within(models).getByText('33k context')).toBeInTheDocument();
  const cloud = screen.getByRole('region', { name: 'Cloud' });
  expect(within(cloud).getByText(/key stored in the system keychain/)).toBeInTheDocument();
  expect(within(cloud).getByText(/This month \$0\.42 of \$5\.00 budget/)).toBeInTheDocument();
  expect(within(cloud).getByText('Not checked yet')).toBeInTheDocument();
  expect(screen.queryByText(/sk-/)).toBeNull();
  // The mockup's layout: the blue summary bar, header pills, the budget bar and the dashed add card.
  const leaves = screen.getByText('What leaves this computer').parentElement;
  expect(leaves).toHaveClass('ai-leaves');
  expect(leaves).toHaveAttribute('role', 'status');
  expect(within(local).getByText('Connected')).toHaveClass('pill');
  // Nothing uses the cloud model yet, so the cloud card has no "Used by" pill.
  expect(within(cloud).queryByText(/Used by/)).toBeNull();
  // $0.42 of $5.00: the bar is filled from the numbers, not drawn.
  expect(within(cloud).getByTestId('ai-budget').firstElementChild).toHaveStyle({ width: '8.4%' });
  expect(screen.getByRole('button', { name: 'Add local' })).toHaveClass('btn-primary');
  expect(screen.getByRole('button', { name: 'Add cloud' })).not.toHaveClass('btn-primary');
  expect(container.querySelector('.ai-providers .ai-add-provider')).not.toBeNull();
  expect(await axeViolations(container)).toEqual([]);

  fireEvent.click(within(cloud).getByRole('button', { name: 'Check: claude-haiku-5-5' }));
  await waitFor(() => expect(calls.find((c) => c.command === 'ai.model.probe')?.payload).toEqual({ id: 'm2' }));
  fireEvent.click(within(local).getByRole('button', { name: 'Re-check models: Ollama' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.provider.refreshModels')).toBe(true));
  // Prices are entered in dollars and saved in cents per million tokens.
  const price = within(cloud).getByLabelText('Input price ($ per million tokens)');
  fireEvent.change(price, { target: { value: '0.25' } });
  fireEvent.blur(price);
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.model.update')?.payload).toMatchObject({
      id: 'm2',
      priceInCentsPerMtok: 25,
    }),
  );
});

test('adding a cloud provider sends the key once and never shows it', async () => {
  const calls = signedInGuardian({
    'ai.settings': { ...overview(), providers: [] },
    'ai.provider.add': { id: 'p9', models: 3, reachable: true },
  });
  renderAt(<AISettings />);
  expect(await screen.findByText(/No AI provider yet/)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Add cloud' }));
  const dialog = screen.getByRole('dialog', { name: 'Add a cloud AI service' });
  const key = within(dialog).getByLabelText('API key');
  expect(key).toHaveAttribute('type', 'password');
  fireEvent.change(key, { target: { value: 'sk-ant-test-123' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Add' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.provider.add')?.payload).toEqual({
      kind: 'anthropic',
      label: 'Anthropic API',
      baseUrl: 'https://api.anthropic.com',
      apiKey: 'sk-ant-test-123',
    }),
  );
  expect(await screen.findByText('Added, with 3 models.')).toBeInTheDocument();
});

test("a cloud card's Edit changes the key (sent once, never shown) and the budget", async () => {
  const o = overview();
  // A feature on the cloud model: the card's header says it is used.
  o.features[0] = { ...o.features[0], setting: { ...off, enabled: true, modelId: 'm2' } };
  const calls = signedInGuardian({
    'ai.settings': o,
    'ai.provider.setKey': { ok: true },
    'ai.provider.setBudget': { ok: true },
  });
  const { container } = renderAt(<AISettings />);
  const cloud = await screen.findByRole('region', { name: 'Cloud' });
  expect(within(cloud).getByText('Used by 1 feature')).toHaveClass('pill');
  fireEvent.click(within(cloud).getByRole('button', { name: 'Edit: Anthropic API' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Anthropic API' });
  const key = within(dialog).getByLabelText('New API key');
  expect(key).toHaveAttribute('type', 'password');
  expect(key).toHaveValue('');
  expect(within(dialog).getByLabelText('Budget per month ($)')).toHaveValue('5.00');
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.change(key, { target: { value: 'sk-ant-new-456' } });
  fireEvent.change(within(dialog).getByLabelText('Budget per month ($)'), { target: { value: '8' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(calls.some((c) => c.command === 'ai.provider.setBudget')).toBe(true));
  const sent = calls.filter((c) => c.command.startsWith('ai.provider.'));
  expect(sent.map((c) => c.command)).toEqual(['ai.provider.setKey', 'ai.provider.setBudget']);
  expect(sent[0].payload).toEqual({ id: 'p2', apiKey: 'sk-ant-new-456' });
  expect(sent[1].payload).toEqual({ id: 'p2', monthlyBudgetCents: 800 });
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  expect(screen.queryByText(/sk-ant-new/)).toBeNull();
});

test('a blank key in Edit keeps the current key: only the budget is sent', async () => {
  const calls = signedInGuardian({ 'ai.settings': overview(), 'ai.provider.setBudget': { ok: true } });
  renderAt(<AISettings />);
  const cloud = await screen.findByRole('region', { name: 'Cloud' });
  fireEvent.click(within(cloud).getByRole('button', { name: 'Edit: Anthropic API' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Anthropic API' });
  fireEvent.change(within(dialog).getByLabelText('Budget per month ($)'), { target: { value: '' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.provider.setBudget')?.payload).toEqual({
      id: 'p2',
      monthlyBudgetCents: null,
    }),
  );
  expect(calls.some((c) => c.command === 'ai.provider.setKey')).toBe(false);
});

test('a whitespace-only key in Edit keeps the current key: only the budget is sent', async () => {
  const calls = signedInGuardian({ 'ai.settings': overview(), 'ai.provider.setBudget': { ok: true } });
  renderAt(<AISettings />);
  const cloud = await screen.findByRole('region', { name: 'Cloud' });
  fireEvent.click(within(cloud).getByRole('button', { name: 'Edit: Anthropic API' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Anthropic API' });
  fireEvent.change(within(dialog).getByLabelText('New API key'), { target: { value: '   ' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.provider.setBudget')?.payload).toEqual({
      id: 'p2',
      monthlyBudgetCents: 500,
    }),
  );
  expect(calls.some((c) => c.command === 'ai.provider.setKey')).toBe(false);
});

test('a budget that is not a number is refused before anything is sent', async () => {
  const calls = signedInGuardian({
    'ai.settings': overview(),
    'ai.provider.setKey': { ok: true },
    'ai.provider.setBudget': { ok: true },
  });
  renderAt(<AISettings />);
  const cloud = await screen.findByRole('region', { name: 'Cloud' });
  fireEvent.click(within(cloud).getByRole('button', { name: 'Edit: Anthropic API' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Anthropic API' });
  fireEvent.change(within(dialog).getByLabelText('New API key'), { target: { value: 'sk-ant-new-456' } });
  const budget = within(dialog).getByLabelText('Budget per month ($)');
  fireEvent.change(budget, { target: { value: 'abc' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await within(dialog).findByText(/Enter an amount in dollars/)).toBeInTheDocument();
  expect(budget).toHaveAttribute('aria-invalid', 'true');
  expect(screen.getByRole('dialog', { name: 'Edit Anthropic API' })).toBeInTheDocument();
  expect(calls.some((c) => c.command === 'ai.provider.setKey' || c.command === 'ai.provider.setBudget')).toBe(false);
});

test("a local card's Edit opens the add form filled in, and saves the new name and address", async () => {
  const calls = signedInGuardian({
    'ai.settings': overview(),
    'ai.provider.update': { id: 'p1', urlChanged: true, reachable: true, models: 4, probed: 1 },
  });
  renderAt(<AISettings />);
  const local = await screen.findByRole('region', { name: 'On this computer' });
  // The mockup: "Re-check models" and "Edit" side by side.
  const buttons = within(local)
    .getAllByRole('button')
    .map((b) => b.textContent);
  const recheck = buttons.indexOf('Re-check models: Ollama');
  expect(buttons[recheck + 1]).toBe('Edit: Ollama');
  fireEvent.click(within(local).getByRole('button', { name: 'Edit: Ollama' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Ollama' });
  const name = within(dialog).getByLabelText('Name');
  const url = within(dialog).getByLabelText('Address');
  expect(name).toHaveValue('Ollama');
  expect(url).toHaveValue('http://localhost:11434/v1');
  // Local only: no key or budget fields.
  expect(within(dialog).queryByLabelText('New API key')).toBeNull();
  expect(within(dialog).queryByLabelText('Budget per month ($)')).toBeNull();
  // The dialog is portalled into document.body, so axe scans it, not the page behind it.
  expect(await axeViolations(dialog)).toEqual([]);
  fireEvent.change(name, { target: { value: 'Box upstairs' } });
  fireEvent.change(url, { target: { value: 'http://192.168.1.20:11434/v1' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.provider.update')?.payload).toEqual({
      id: 'p1',
      label: 'Box upstairs',
      baseUrl: 'http://192.168.1.20:11434/v1',
    }),
  );
  expect(await screen.findByText('Saved. Found 4 models at the new address.')).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  // Edit on a local card never sends a key or a budget.
  expect(calls.some((c) => c.command === 'ai.provider.setKey' || c.command === 'ai.provider.setBudget')).toBe(false);
});

test('a rename keeps the address, and a new address that cannot be reached yet says so', async () => {
  signedInGuardian({
    'ai.settings': overview(),
    'ai.provider.update': (p: { baseUrl: string }) =>
      p.baseUrl === 'http://localhost:11434/v1'
        ? { id: 'p1', urlChanged: false, reachable: null, models: null, probed: 0 }
        : { id: 'p1', urlChanged: true, reachable: false, models: 0, probed: 0 },
  });
  renderAt(<AISettings />);
  const local = await screen.findByRole('region', { name: 'On this computer' });
  fireEvent.click(within(local).getByRole('button', { name: 'Edit: Ollama' }));
  let dialog = screen.getByRole('dialog', { name: 'Edit Ollama' });
  fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Box' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await screen.findByText('Saved.')).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
  fireEvent.click(within(local).getByRole('button', { name: 'Edit: Ollama' }));
  dialog = screen.getByRole('dialog', { name: 'Edit Ollama' });
  fireEvent.change(within(dialog).getByLabelText('Address'), { target: { value: 'http://10.0.0.5:11434/v1' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await screen.findByText(/couldn't reach the new address yet/)).toBeInTheDocument();
});

test("a refused address is shown on its field, and the local card's Edit stays open", async () => {
  signedInGuardian({
    'ai.settings': overview(),
    'ai.provider.update': (p: { label: string }) =>
      p.label.trim() === ''
        ? new ApiError('invalid', 'Give the provider a name (up to 80 characters)', 422, { field: 'label' })
        : p.label === 'Busy'
          ? new ApiError('unavailable', 'Hearth is busy', 503)
          : new ApiError(
              'invalid',
              'Use an address on this computer or your own network; add a cloud service with Add cloud instead',
              422,
              { field: 'baseUrl' },
            ),
  });
  renderAt(<AISettings />);
  const local = await screen.findByRole('region', { name: 'On this computer' });
  fireEvent.click(within(local).getByRole('button', { name: 'Edit: Ollama' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Ollama' });
  const url = within(dialog).getByLabelText('Address');
  fireEvent.change(url, { target: { value: 'https://api.openai.com/v1' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await within(dialog).findByText(/Use an address on this computer/)).toBeInTheDocument();
  expect(url).toHaveAttribute('aria-invalid', 'true');
  expect(within(dialog).getByLabelText('Name')).not.toHaveAttribute('aria-invalid');
  expect(await axeViolations(dialog)).toEqual([]);
  // A blank name (the browser's own check aside) is refused on the name field.
  const name = within(dialog).getByLabelText('Name');
  fireEvent.change(name, { target: { value: ' ' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() => expect(name).toHaveAttribute('aria-invalid', 'true'));
  expect(url).not.toHaveAttribute('aria-invalid');
  // Any other error is shown under the form.
  fireEvent.change(name, { target: { value: 'Busy' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await within(dialog).findByText('Hearth is busy')).toHaveAttribute('role', 'alert');
  expect(screen.getByRole('dialog', { name: 'Edit Ollama' })).toBeInTheDocument();
});

test("on a hosted Hearth the local card's Edit renames only: the address cannot change", async () => {
  const calls = signedInGuardian({
    'ai.settings': { ...overview(), hosted: true },
    'ai.provider.update': { id: 'p1', urlChanged: false, reachable: null, models: null, probed: 0 },
  });
  renderAt(<AISettings />);
  const local = await screen.findByRole('region', { name: 'On this computer' });
  fireEvent.click(within(local).getByRole('button', { name: 'Edit: Ollama' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Ollama' });
  // Not the add form's "providers must be public services": the server refuses every new address.
  expect(within(dialog).queryByText(/must be public services/)).toBeNull();
  expect(within(dialog).queryByText(/For Ollama/)).toBeNull();
  const url = within(dialog).getByLabelText('Address');
  expect(url).toHaveAttribute('readonly');
  expect(url).toHaveAccessibleDescription(
    'On a hosted Hearth this provider can be renamed, but its address cannot change.',
  );
  expect(await axeViolations(dialog)).toEqual([]);
  fireEvent.change(within(dialog).getByLabelText('Name'), { target: { value: 'Box' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.provider.update')?.payload).toEqual({
      id: 'p1',
      label: 'Box',
      baseUrl: 'http://localhost:11434/v1',
    }),
  );
  expect(await screen.findByText('Saved.')).toBeInTheDocument();
});

test("while a local card's Edit is saving it says so, and Cancel and Escape wait for the answer", async () => {
  let answer: (v: unknown) => void = () => {};
  signedInGuardian({
    'ai.settings': overview(),
    'ai.provider.update': () => new Promise((resolve) => (answer = resolve)),
  });
  renderAt(<AISettings />);
  const local = await screen.findByRole('region', { name: 'On this computer' });
  fireEvent.click(within(local).getByRole('button', { name: 'Edit: Ollama' }));
  const dialog = screen.getByRole('dialog', { name: 'Edit Ollama' });
  const status = within(dialog).getByRole('status');
  expect(status).toHaveTextContent('');
  fireEvent.change(within(dialog).getByLabelText('Address'), { target: { value: 'http://10.0.0.5:11434/v1' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
  expect(await within(dialog).findByRole('button', { name: 'Saving…' })).toBeDisabled();
  expect(status).toHaveTextContent(/checks them again, which can take a minute/);
  const cancel = within(dialog).getByRole('button', { name: 'Cancel' });
  expect(cancel).toBeDisabled();
  fireEvent.click(cancel);
  fireEvent.keyDown(document, { key: 'Escape' });
  expect(screen.getByRole('dialog', { name: 'Edit Ollama' })).toBeInTheDocument();
  answer({ id: 'p1', urlChanged: true, reachable: true, models: 2, probed: 1 });
  expect(await screen.findByText('Saved. Found 2 models at the new address.')).toBeInTheDocument();
  await waitFor(() => expect(screen.queryByRole('dialog')).toBeNull());
});

test('a local provider with no models says none were found', async () => {
  const o = overview();
  o.providers[0] = { ...o.providers[0], models: [] };
  signedInGuardian({ 'ai.settings': o });
  renderAt(<AISettings />);
  const local = await screen.findByRole('region', { name: 'On this computer' });
  expect(within(local).getByText('No models found')).toHaveClass('pill');
  expect(within(local).queryByText('Connected')).toBeNull();
  expect(within(local).queryByText('Not checked yet')).toBeNull();
});

test('features: off by default, not-yet-available ones cannot be turned on, cloud is chosen per feature', async () => {
  const calls = signedInGuardian({ 'ai.settings': overview(), 'ai.feature.set': { ok: true } });
  const { container } = renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Features' }));
  const table = screen.getByRole('table', { name: 'Features' });
  // Each row says what the feature does, under its name (the mockup's wording).
  expect(within(table).getByRole('rowheader', { name: /Weekly digest/ })).toHaveTextContent(
    'Summary of the week from your charts, ready Monday morning',
  );
  expect(within(table).getByText('Term plan from a textbook, your calendar and a pace')).toBeInTheDocument();
  expect(within(table).getByRole('switch', { name: 'Turn Weekly digest on' })).toBeDisabled();
  const syllabus = within(table).getByRole('switch', { name: 'Turn Syllabus on' });
  expect(syllabus).not.toBeChecked();
  fireEvent.click(syllabus);
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.feature.set')?.payload).toEqual({
      key: 'syllabus',
      ...off,
      enabled: true,
    }),
  );
  const cloud = within(table).getByLabelText('Cloud use for Syllabus');
  // Planning data can be allowed; student work is not offered for a planning feature.
  expect(within(cloud).queryByRole('option', { name: 'Cloud, student work too' })).toBeNull();
  fireEvent.change(cloud, { target: { value: 'D1' } });
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'ai.feature.set').at(-1)?.payload).toMatchObject({
      key: 'syllabus',
      allowCloud: 'D1',
    }),
  );
  expect(screen.getByRole('table', { name: 'Plugins that can use AI' })).toHaveTextContent('Reading minutes');
  expect(await axeViolations(container)).toEqual([]);
});

test('?tab=inbox opens the drafts inbox (the link under an AI action)', async () => {
  signedInGuardian({ 'ai.settings': overview(), 'draft.list': [] });
  renderAt(<AISettings />, '/settings/ai?tab=inbox');
  expect(await screen.findByRole('tab', { name: 'Drafts inbox' })).toHaveAttribute('aria-selected', 'true');
  expect(await screen.findByText('Inbox clear.')).toBeInTheDocument();
});

test('an unknown ?tab= opens the first tab', async () => {
  signedInGuardian({ 'ai.settings': overview() });
  renderAt(<AISettings />, '/settings/ai?tab=nonsense');
  expect(await screen.findByRole('tab', { name: 'Providers' })).toHaveAttribute('aria-selected', 'true');
});

test('students and connected apps', async () => {
  signedInGuardian({ 'ai.settings': overview(), 'mcp.connection.list': [] });
  renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Students' }));
  expect(screen.getByRole('switch', { name: 'Hint tutor for Eli' })).toBeDisabled();
  expect(screen.getByText('Hints on assignment problems, never answers')).toBeInTheDocument();
  // Student cards sit in the mockup's grid.
  expect(screen.getByRole('region', { name: 'Eli' }).parentElement).toHaveClass('ai-students');
  fireEvent.click(screen.getByRole('tab', { name: 'Connected apps' }));
  expect(await screen.findByText('No AI apps are connected.')).toBeInTheDocument();
  expect(screen.getByText(/Students can never connect an app/)).toBeInTheDocument();
});

test('interests: hidden until word problems ship; then each student has them, saved one per line', async () => {
  signedInGuardian({ 'ai.settings': overview(), 'mcp.connection.list': [] });
  const off = renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Students' }));
  expect(screen.queryByLabelText('Interests for Eli')).toBeNull();
  off.unmount();

  const o = overview();
  o.features.push({
    key: 'word_problems',
    label: 'Word problems',
    class: 'D1',
    tier: 'small',
    audience: 'adult',
    available: true,
    setting: o.features[0].setting,
  });
  o.students[0].interests = ['horses'];
  const calls = signedInGuardian({
    'ai.settings': o,
    'mcp.connection.list': [],
    'ai.student.setInterests': { interests: ['horses', 'baking'] },
  });
  const { container } = renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Students' }));
  const box = screen.getByLabelText('Interests for Eli');
  expect(box).toHaveValue('horses');
  expect(screen.getByText('One per line, up to 10. Used only for interest-based word problems.')).toBeInTheDocument();
  fireEvent.change(box, { target: { value: 'horses\nbaking' } });
  fireEvent.click(within(box.closest('form') as HTMLElement).getByRole('button', { name: 'Save' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.student.setInterests',
      payload: { studentId: 'eli', interests: ['horses', 'baking'] },
    }),
  );
  expect(await screen.findByText('Interests saved.')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('private words are saved one per line', async () => {
  const calls = signedInGuardian({ 'ai.settings': overview(), 'ai.privateTerms.set': { terms: [] } });
  renderAt(<AISettings />);
  const box = await screen.findByLabelText('One per line');
  expect(box).toHaveValue('12 Oak Lane');
  fireEvent.change(box, { target: { value: '12 Oak Lane\nSpringfield' } });
  fireEvent.click(
    within(screen.getByRole('region', { name: 'Words never to send' })).getByRole('button', { name: 'Save' }),
  );
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.privateTerms.set')?.payload).toEqual({
      terms: ['12 Oak Lane', 'Springfield'],
    }),
  );
});

// Connected AI apps (S312).

const w = window as unknown as Record<string, unknown>;
afterEach(() => delete w.__TAURI_INTERNALS__);

const HOUR = 3_600_000;
const at = (ms: number) => new Date(Date.now() + ms).toISOString();
const TOKEN = 'hm1_' + 'a'.repeat(64);

function apps(): Connection[] {
  const base = { createdBy: 'u1', createdAt: at(-24 * HOUR), revokedAt: null };
  return [
    {
      ...base,
      id: 'c1',
      appName: 'Claude Desktop',
      scope: 'draft',
      transport: 'stdio',
      expiresAt: at(89 * 24 * HOUR),
      lastUsedAt: at(-2 * HOUR - 60_000),
    },
    {
      ...base,
      id: 'c2',
      appName: 'Local agent',
      scope: 'read',
      transport: 'http',
      expiresAt: at(60 * 24 * HOUR),
      lastUsedAt: null,
    },
    {
      ...base,
      id: 'c3',
      appName: 'Old helper',
      scope: 'admin',
      transport: 'oauth',
      expiresAt: at(-HOUR),
      lastUsedAt: at(-30 * HOUR),
    },
  ];
}

/** Render with a query client the test can inspect afterwards. */
function renderWithClient() {
  const qc = new QueryClient({ defaultOptions: { queries: { retry: false }, mutations: { retry: false } } });
  const view = render(
    <QueryClientProvider client={qc}>
      <ToastProvider>
        {/* Settings → AI always sits under the app's router (it reads ?tab=). */}
        <MemoryRouter>
          <AISettings />
        </MemoryRouter>
      </ToastProvider>
    </QueryClientProvider>,
  );
  return { qc, ...view };
}

async function openApps() {
  fireEvent.click(await screen.findByRole('tab', { name: 'Connected apps' }));
}

const row = (name: string) => screen.getByText(name).closest('li') as HTMLElement;

test('lists connected apps with where, last used, expiry and scope', async () => {
  signedInGuardian({ 'ai.settings': overview(), 'mcp.connection.list': apps() });
  const { container } = renderWithClient();
  await openApps();
  const claude = await screen.findByText('Claude Desktop');
  expect(claude.tagName).toBe('STRONG');
  const c1 = row('Claude Desktop');
  expect(
    within(c1).getByText(/^This computer \(stdio\) · last used 2 hours ago · expires [A-Z][a-z]{2} \d{1,2}$/),
  ).toBeInTheDocument();
  expect(within(c1).getByText('Draft')).toBeInTheDocument();
  const c2 = row('Local agent');
  expect(within(c2).getByText(/^Another device on your network \(HTTP\) · never used · expires/)).toBeInTheDocument();
  expect(within(c2).getByText('Read')).toBeInTheDocument();
  // Past its expiry: "Expired" instead of the scope.
  const c3 = row('Old helper');
  expect(within(c3).getByText(/^Signed in online \(OAuth\) · last used yesterday · /)).toBeInTheDocument();
  expect(within(c3).getByText('Expired')).toBeInTheDocument();
  expect(within(c3).queryByText('Admin')).toBeNull();
  expect(screen.getByText(/Students can never connect an app/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

test('create shows the token once, then forgets it', async () => {
  const calls = signedInGuardian({
    'ai.settings': overview(),
    'mcp.connection.list': [],
    'mcp.connection.create': (p: { appName: string; scope: string; transport: string }) => ({
      connection: { ...apps()[1], id: 'c9', appName: p.appName, scope: p.scope, transport: p.transport },
      token: TOKEN,
      householdId: 'h1',
    }),
  });
  const { qc, container } = renderWithClient();
  await openApps();
  // In a browser the app reaches this same server.
  expect(await screen.findByText(`${window.location.origin}/mcp`)).toBeInTheDocument();
  fireEvent.click(screen.getByRole('button', { name: 'Create connection token' }));
  const dialog = screen.getByRole('dialog', { name: 'Connect an AI app' });
  // No stdio from a browser: only the desktop app can start hearth-mcp.
  const from = within(dialog).getByLabelText('Connects from');
  expect(
    within(from)
      .getAllByRole('option')
      .map((o) => o.textContent),
  ).toEqual(['Another device on your network (HTTP)']);
  expect(within(dialog).getByText(/may send what it reads, including names, grades/)).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
  fireEvent.change(within(dialog).getByLabelText('App name'), { target: { value: 'Claude Desktop' } });
  fireEvent.change(within(dialog).getByLabelText('Access'), { target: { value: 'draft' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Create connection token' }));

  const shown = await screen.findByRole('dialog', { name: 'Connect Claude Desktop' });
  expect(calls.find((c) => c.command === 'mcp.connection.create')?.payload).toEqual({
    appName: 'Claude Desktop',
    scope: 'draft',
    transport: 'http',
    acknowledgeAdmin: false,
  });
  expect(within(shown).getByText("Copy this token now. Hearth won't show it again.")).toBeInTheDocument();
  expect(within(shown).getByText(TOKEN)).toBeInTheDocument();
  const setup = within(shown).getByText(/"Authorization": "Bearer hm1_/);
  expect(JSON.parse(setup.textContent ?? '')).toEqual({
    url: `${window.location.origin}/mcp`,
    headers: { Authorization: `Bearer ${TOKEN}` },
  });
  expect(within(shown).getByRole('button', { name: 'Copy: Connection token' })).toBeInTheDocument();
  // The list is refetched behind the dialog.
  await waitFor(() => expect(calls.filter((c) => c.command === 'mcp.connection.list').length).toBeGreaterThan(1));

  fireEvent.click(within(shown).getByRole('button', { name: 'Done' }));
  expect(screen.queryByRole('dialog')).toBeNull();
  expect(screen.queryByText(TOKEN)).toBeNull();
  expect(screen.queryByText(/hm1_/)).toBeNull();
  // Nothing react-query keeps holds the token.
  const kept = JSON.stringify([
    qc
      .getMutationCache()
      .getAll()
      .map((m) => m.state),
    qc
      .getQueryCache()
      .getAll()
      .map((q) => q.state),
  ]);
  expect(kept).not.toContain(TOKEN);
});

test('admin is hidden until I understand is checked', async () => {
  const calls = signedInGuardian({
    'ai.settings': overview(),
    'mcp.connection.list': [],
    'mcp.connection.create': {
      connection: { ...apps()[1], id: 'c9', appName: 'Agent', scope: 'admin' },
      token: TOKEN,
      householdId: 'h1',
    },
  });
  renderWithClient();
  await openApps();
  fireEvent.click(await screen.findByRole('button', { name: 'Create connection token' }));
  const dialog = screen.getByRole('dialog', { name: 'Connect an AI app' });
  const access = within(dialog).getByLabelText('Access');
  const options = () =>
    within(access)
      .getAllByRole('option')
      .map((o) => o.textContent);
  expect(options()).toEqual(['Read', 'Draft']);
  expect(
    within(dialog).getByText(
      'Admin also lets the app confirm drafts you already accepted. It can never accept a draft for you.',
    ),
  ).toBeInTheDocument();
  const understand = within(dialog).getByRole('checkbox', { name: 'I understand what admin access allows' });
  fireEvent.click(understand);
  expect(options()).toEqual(['Read', 'Draft', 'Admin']);
  fireEvent.change(access, { target: { value: 'admin' } });
  // Unchecking takes Admin away again, and the choice falls back to Draft.
  fireEvent.click(understand);
  expect(options()).toEqual(['Read', 'Draft']);
  expect(access).toHaveValue('draft');
  fireEvent.click(understand);
  fireEvent.change(access, { target: { value: 'admin' } });
  fireEvent.change(within(dialog).getByLabelText('App name'), { target: { value: 'Agent' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Create connection token' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'mcp.connection.create')?.payload).toEqual({
      appName: 'Agent',
      scope: 'admin',
      transport: 'http',
      acknowledgeAdmin: true,
    }),
  );
});

test('revoke calls mcp.connection.revoke and removes the row', async () => {
  let live = apps();
  const calls = signedInGuardian({
    'ai.settings': overview(),
    'mcp.connection.list': () => live,
    'mcp.connection.revoke': ({ id }: { id: string }) => {
      const gone = live.find((c) => c.id === id);
      live = live.filter((c) => c.id !== id);
      return { ...gone, revokedAt: at(0) };
    },
  });
  renderWithClient();
  await openApps();
  await screen.findByText('Local agent');
  fireEvent.click(screen.getByRole('button', { name: 'Revoke: Local agent' }));
  // No confirmation step, as in the mockup.
  expect(screen.queryByRole('dialog')).toBeNull();
  await waitFor(() => expect(screen.queryByText('Local agent')).toBeNull());
  expect(calls.find((c) => c.command === 'mcp.connection.revoke')?.payload).toEqual({ id: 'c2' });
  expect(screen.getByText('Claude Desktop')).toBeInTheDocument();
});

test('stdio block only in the desktop app', async () => {
  signedInGuardian({ 'ai.settings': overview(), 'mcp.connection.list': [] });
  const browser = renderWithClient();
  await openApps();
  await screen.findByText('No AI apps are connected.');
  expect(screen.queryByText(/hearth-mcp/)).toBeNull();
  expect(screen.queryByText('Same computer (stdio):')).toBeNull();
  browser.unmount();

  w.__TAURI_INTERNALS__ = {};
  const calls = signedInGuardian({
    'ai.settings': overview(),
    'mcp.connection.list': [],
    'server.mcpInfo': { command: 'C:\\Hearth\\hearth-mcp.exe', exists: true, householdId: 'h1', running: false },
    'server.status': { enabled: true, port: 8737, urls: ['http://192.168.1.20:8737'] },
    'mcp.connection.create': {
      connection: { ...apps()[0], id: 'c9', appName: 'Claude Desktop' },
      token: TOKEN,
      householdId: 'h1',
    },
  });
  const { container } = renderWithClient();
  await openApps();
  expect(await screen.findByText('hearth-mcp --household h1')).toBeInTheDocument();
  expect(screen.getByText('Same computer (stdio):')).toBeInTheDocument();
  expect(screen.getByText(/Anyone who uses this computer account can use this connection/)).toBeInTheDocument();
  expect(await screen.findByText('http://192.168.1.20:8737/mcp')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);

  // On the desktop the dialog offers stdio first, and its setup starts hearth-mcp with the token.
  fireEvent.click(screen.getByRole('button', { name: 'Create connection token' }));
  const dialog = screen.getByRole('dialog', { name: 'Connect an AI app' });
  expect(within(dialog).getByLabelText('Connects from')).toHaveValue('stdio');
  fireEvent.change(within(dialog).getByLabelText('App name'), { target: { value: 'Claude Desktop' } });
  fireEvent.click(within(dialog).getByRole('button', { name: 'Create connection token' }));
  const shown = await screen.findByRole('dialog', { name: 'Connect Claude Desktop' });
  expect(calls.find((c) => c.command === 'mcp.connection.create')?.payload).toMatchObject({ transport: 'stdio' });
  const setup = within(shown).getByText(/"mcpServers"/);
  expect(JSON.parse(setup.textContent ?? '')).toEqual({
    mcpServers: {
      hearth: {
        command: 'C:\\Hearth\\hearth-mcp.exe',
        args: ['--household', 'h1'],
        env: { HEARTH_MCP_TOKEN: TOKEN },
      },
    },
  });
});

test('desktop without the household server or hearth-mcp says what is missing', async () => {
  w.__TAURI_INTERNALS__ = {};
  signedInGuardian({
    'ai.settings': overview(),
    'mcp.connection.list': [],
    'server.mcpInfo': { command: 'C:\\Hearth\\hearth-mcp.exe', exists: false, householdId: 'h1', running: false },
    'server.status': { enabled: false, port: 8737, urls: [] },
  });
  renderWithClient();
  await openApps();
  expect(await screen.findByText(/hearth-mcp program isn't installed/)).toBeInTheDocument();
  expect(await screen.findByText(/Turn on the household server first/)).toBeInTheDocument();
  expect(screen.queryByText(/--household/)).toBeNull();
});

test('a hosted Hearth connects apps through sign-in, not tokens', async () => {
  signedInGuardian({ 'ai.settings': { ...overview(), hosted: true }, 'mcp.connection.list': [] });
  renderWithClient();
  await openApps();
  expect(await screen.findByText('On a hosted Hearth, connect from your AI app with sign-in.')).toBeInTheDocument();
  expect(screen.queryByRole('button', { name: 'Create connection token' })).toBeNull();
});

test('the AI log can be filtered by each connected app', async () => {
  const calls = signedInGuardian({ 'ai.settings': overview(), 'mcp.connection.list': apps(), 'ai.log': [] });
  renderWithClient();
  fireEvent.click(await screen.findByRole('tab', { name: 'AI log' }));
  const filter = await screen.findByLabelText('Feature or app');
  await waitFor(() => expect(within(filter).getByRole('option', { name: 'Claude Desktop' })).toBeInTheDocument());
  expect(within(filter).getByRole('option', { name: 'Old helper' })).toBeInTheDocument();
  fireEvent.change(filter, { target: { value: 'app:c1' } });
  await waitFor(() =>
    expect(calls.filter((c) => c.command === 'ai.log').at(-1)?.payload).toEqual({ feature: 'app:c1' }),
  );
});

test('a feature that sends photos says names on the page are not hidden (S335)', async () => {
  const o = overview();
  o.features.push(
    {
      key: 'photo_answers',
      label: 'Photo answers',
      class: 'D2',
      tier: 'vision',
      audience: 'adult',
      needs: ['images'],
      available: true,
      setting: off,
    },
    {
      key: 'toc_to_structure',
      label: 'Toc to structure',
      class: 'D1',
      tier: 'vision',
      audience: 'adult',
      needs: ['images'],
      available: false,
      setting: off,
    },
  );
  signedInGuardian({ 'ai.settings': o });
  renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Features' }));
  const rows = within(screen.getByRole('table', { name: 'Features' })).getAllByRole('row');
  const row = (name: string) => rows.find((r) => within(r).queryByRole('rowheader', { name: new RegExp(name) }))!;
  const note = 'Photos are sent as they are: a name written on the page is not hidden.';
  expect(within(row('Photo answers')).getByText(note)).toBeInTheDocument();
  expect(within(row('Toc to structure')).queryByText(note)).toBeNull();
  expect(within(row('Syllabus')).queryByText(note)).toBeNull();
});

test('an engine-only feature runs on the speech engine: no model or cloud choice (S347)', async () => {
  const o = overview();
  o.features.push({
    key: 'read_aloud',
    label: 'Read aloud',
    class: 'D2',
    tier: 'small',
    audience: 'adult',
    available: true,
    speech: 'speak',
    engineOnly: true,
    setting: off,
  });
  const calls = signedInGuardian({ 'ai.settings': o, 'ai.feature.set': { ok: true } });
  const { container } = renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Features' }));
  const rows = within(screen.getByRole('table', { name: 'Features' })).getAllByRole('row');
  const row = rows.find((r) => within(r).queryByRole('rowheader', { name: /Read aloud/ }))!;
  expect(within(row).getByText('Local · Kokoro')).toBeInTheDocument();
  expect(within(row).getByText('Recordings and text stay on this Hearth')).toBeInTheDocument();
  expect(within(row).queryByLabelText('Model for Read aloud')).toBeNull();
  expect(within(row).queryByLabelText('Cloud use for Read aloud')).toBeNull();
  fireEvent.click(within(row).getByRole('switch', { name: 'Turn Read aloud on' }));
  await waitFor(() =>
    expect(calls.find((c) => c.command === 'ai.feature.set')?.payload).toEqual({
      key: 'read_aloud',
      ...off,
      enabled: true,
    }),
  );
  // Other features keep their choices.
  expect(screen.getByLabelText('Cloud use for Syllabus')).toBeInTheDocument();
  expect(await axeViolations(container)).toEqual([]);
});

/** S349: the Students card of the mockup, with the student's own numbers. */
function studentsOverview(): AiOverview {
  const o = overview();
  const helper = (key: string, label: string, extra: object = {}) => ({
    key,
    label,
    available: true,
    enabled: false,
    dailyMinutes: null,
    hintsPerProblem: null,
    householdOn: true,
    ...extra,
  });
  o.students = [
    {
      id: 'eli',
      name: 'Eli',
      younger: false,
      conversations: 3,
      blocked: 1,
      features: [
        helper('hint_tutor', 'Hint tutor', { enabled: true, dailyMinutes: 25, hintsPerProblem: 2 }),
        helper('writing_coach', 'Writing coach', { enabled: true, householdOn: false }),
      ],
    },
    {
      id: 'june',
      name: 'June',
      younger: true,
      conversations: 0,
      blocked: 0,
      features: [helper('hint_tutor', 'Hint tutor'), helper('word_help', 'Word help')],
    },
  ];
  return o;
}

test('students: limits behind "Change limits", each control sending the switch and both limits', async () => {
  const calls = signedInGuardian({
    'ai.settings': studentsOverview(),
    'mcp.connection.list': [],
    'ai.student.set': { ok: true },
  });
  const { container } = renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Students' }));
  expect(
    screen.getByText('Tutor limit 25 minutes a day, 2 hints per problem. You can read every conversation.'),
  ).toBeInTheDocument();
  expect(screen.getByText('Turned off for the whole household, so it stays off.')).toBeInTheDocument();
  expect(screen.queryByLabelText('Hints per problem for Eli')).toBeNull();
  const more = screen.getByRole('button', { name: 'Change limits' });
  expect(more).toHaveAttribute('aria-expanded', 'false');
  fireEvent.click(more);
  expect(more).toHaveAttribute('aria-expanded', 'true');
  const hints = screen.getByLabelText('Hints per problem for Eli');
  expect(hints).toHaveValue(2);
  fireEvent.change(hints, { target: { value: '4' } });
  fireEvent.blur(hints);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.student.set',
      payload: { studentId: 'eli', key: 'hint_tutor', enabled: true, dailyMinutes: 25, hintsPerProblem: 4 },
    }),
  );
  const coachMinutes = screen.getByLabelText('Minutes a day for Writing coach (Eli)');
  expect(coachMinutes).toHaveAttribute('placeholder', '20');
  fireEvent.change(coachMinutes, { target: { value: '15' } });
  fireEvent.blur(coachMinutes);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.student.set',
      payload: { studentId: 'eli', key: 'writing_coach', enabled: true, dailyMinutes: 15, hintsPerProblem: null },
    }),
  );
  // Turning the switch off keeps the limits.
  fireEvent.click(screen.getByRole('switch', { name: 'Hint tutor for Eli' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.student.set',
      payload: { studentId: 'eli', key: 'hint_tutor', enabled: false, dailyMinutes: 25, hintsPerProblem: 2 },
    }),
  );
  expect(await axeViolations(container)).toEqual([]);
});

test('students: younger-student mode and the conversations link', async () => {
  signedInGuardian({ 'ai.settings': studentsOverview(), 'mcp.connection.list': [] });
  const { container } = renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Students' }));
  expect(screen.getByRole('switch', { name: 'Hint tutor for June' })).toBeDisabled();
  expect(screen.getByRole('switch', { name: 'Word help for June' })).toBeEnabled();
  expect(screen.getByText('Younger-student mode: voice and read-aloud only.')).toBeInTheDocument();
  expect(screen.getAllByRole('button', { name: 'Change limits' })).toHaveLength(1);
  const link = screen.getByRole('link', { name: 'Read conversations (3, 1 blocked)' });
  expect(link).toHaveAttribute('href', '/settings/ai/conversations?student=eli');
  expect(screen.queryByRole('link', { name: /Read conversations \(0/ })).toBeNull();
  expect(await axeViolations(container)).toEqual([]);
});

/** S352: every helper in the mockup's order (the quiz last), the server's labels, readiness and
 * younger-student mode. */
test('students: all five helpers, "Not set up yet", and younger-student mode', async () => {
  const o = overview();
  const helpers = (younger: boolean) =>
    [
      ['hint_tutor', 'Hint tutor'],
      ['writing_coach', 'Writing coach'],
      ['word_help', 'Read-aloud'],
      ['dictation', 'Dictation'],
      ['practice_quiz', 'Practice quiz'],
    ].map(([key, label]) => ({
      key,
      label,
      available: true,
      ready: key !== 'dictation',
      enabled: false,
      dailyMinutes: null,
      hintsPerProblem: null,
      householdOn: true,
      youngBlocked: younger && !['word_help', 'dictation'].includes(key),
    }));
  o.students = [
    { id: 'eli', name: 'Eli', younger: false, conversations: 0, blocked: 0, features: helpers(false) },
    { id: 'june', name: 'June', younger: true, conversations: 0, blocked: 0, features: helpers(true) },
  ];
  const calls = signedInGuardian({ 'ai.settings': o, 'mcp.connection.list': [], 'ai.student.set': { ok: true } });
  const { container } = renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Students' }));
  const eliSwitches = screen.getAllByRole('switch').filter((s) => s.getAttribute('aria-label')?.endsWith('for Eli'));
  expect(eliSwitches.map((s) => s.getAttribute('aria-label'))).toEqual([
    'Hint tutor for Eli',
    'Writing coach for Eli',
    'Read-aloud for Eli',
    'Dictation for Eli',
    'Practice quiz for Eli',
  ]);
  expect(
    screen.getAllByText('Reads pages and instructions out loud with a natural voice, and explains words'),
  ).toHaveLength(2);
  // Dictation has no speech-to-text here yet: Eli's row says so (June's too).
  expect(screen.getAllByText('Not set up yet')).toHaveLength(2);
  expect(screen.getAllByText('Student helpers use a model on this computer.')).toHaveLength(2);
  // June: every row shows; only Read-aloud and Dictation can be turned on.
  for (const h of ['Hint tutor', 'Writing coach', 'Practice quiz'])
    expect(screen.getByRole('switch', { name: `${h} for June` })).toBeDisabled();
  for (const h of ['Read-aloud', 'Dictation'])
    expect(screen.getByRole('switch', { name: `${h} for June` })).toBeEnabled();
  expect(screen.getByText('Younger-student mode: voice and read-aloud only.')).toBeInTheDocument();
  // The quiz has a daily time limit like the tutor and the coach.
  fireEvent.click(screen.getByRole('button', { name: 'Change limits' }));
  const quizMinutes = screen.getByLabelText('Minutes a day for Practice quiz (Eli)');
  fireEvent.change(quizMinutes, { target: { value: '10' } });
  fireEvent.blur(quizMinutes);
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.student.set',
      payload: { studentId: 'eli', key: 'practice_quiz', enabled: false, dailyMinutes: 10, hintsPerProblem: null },
    }),
  );
  fireEvent.click(screen.getByRole('switch', { name: 'Read-aloud for June' }));
  await waitFor(() =>
    expect(calls).toContainEqual({
      command: 'ai.student.set',
      payload: { studentId: 'june', key: 'word_help', enabled: true, dailyMinutes: null, hintsPerProblem: null },
    }),
  );
  expect(await axeViolations(container)).toEqual([]);
});
