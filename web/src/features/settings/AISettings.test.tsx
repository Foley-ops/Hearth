import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { expect, test } from 'vitest';
import { axeViolations } from '../../test/axe';
import { renderAt, signedInGuardian } from '../../test/render';
import { AISettings, type AiOverview } from './AISettings';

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

test('features: off by default, not-yet-available ones cannot be turned on, cloud is chosen per feature', async () => {
  const calls = signedInGuardian({ 'ai.settings': overview(), 'ai.feature.set': { ok: true } });
  const { container } = renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Features' }));
  const table = screen.getByRole('table', { name: 'Features' });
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

test('students and connected apps', async () => {
  signedInGuardian({ 'ai.settings': overview() });
  renderAt(<AISettings />);
  fireEvent.click(await screen.findByRole('tab', { name: 'Students' }));
  expect(screen.getByRole('switch', { name: 'Hint tutor for Eli' })).toBeDisabled();
  expect(screen.getByText('Hints on assignment problems, never answers')).toBeInTheDocument();
  fireEvent.click(screen.getByRole('tab', { name: 'Connected apps' }));
  expect(screen.getByText('No AI apps are connected.')).toBeInTheDocument();
  expect(screen.getByText(/Students can never connect an app/)).toBeInTheDocument();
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
