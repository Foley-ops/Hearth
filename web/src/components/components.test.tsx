import { fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, test, vi } from 'vitest';
import { axeViolations } from '../test/axe';
import {
  Avatar,
  Button,
  Card,
  Checkbox,
  Chip,
  Dialog,
  EmptyState,
  Field,
  Pill,
  ProgressBar,
  SegmentedControl,
  SelectField,
  TabPanel,
  Tabs,
  TextAreaField,
  ToastProvider,
  useToast,
} from './index';

async function expectAccessible(container: Element) {
  expect(await axeViolations(container)).toEqual([]);
}

describe('UI kit', () => {
  test('Button', async () => {
    const onClick = vi.fn();
    const { container } = render(
      <>
        <Button variant="primary" onClick={onClick}>
          Add block
        </Button>
        <Button>Prev</Button>
      </>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Add block' }));
    expect(onClick).toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Add block' })).toHaveClass('btn-primary');
    await expectAccessible(container);
  });

  test('Pill and Chip', async () => {
    const { container } = render(
      <>
        <Pill tone="success">Done</Pill>
        <Chip tone="danger">Overlap</Chip>
      </>,
    );
    expect(screen.getByText('Done')).toHaveClass('tone-success');
    expect(screen.getByText('Overlap')).toHaveClass('chip');
    await expectAccessible(container);
  });

  test('Card', async () => {
    const { container } = render(
      <Card title="Needs you" actions={<span>4 open</span>}>
        body
      </Card>,
    );
    expect(screen.getByRole('region', { name: 'Needs you' })).toBeInTheDocument();
    await expectAccessible(container);
  });

  test('SegmentedControl', async () => {
    function S() {
      const [v, setV] = useState<'day' | 'week'>('week');
      return (
        <SegmentedControl
          label="View"
          value={v}
          onChange={setV}
          options={[
            { value: 'day', label: 'Day' },
            { value: 'week', label: 'Week' },
          ]}
        />
      );
    }
    const { container } = render(<S />);
    expect(screen.getByRole('button', { name: 'Week' })).toHaveAttribute('aria-pressed', 'true');
    fireEvent.click(screen.getByRole('button', { name: 'Day' }));
    expect(screen.getByRole('button', { name: 'Day' })).toHaveAttribute('aria-pressed', 'true');
    await expectAccessible(container);
  });

  test('Tabs', async () => {
    function T() {
      const [v, setV] = useState<'a' | 'b'>('a');
      return (
        <>
          <Tabs
            label="Books"
            value={v}
            onChange={setV}
            tabs={[
              { value: 'a', label: 'Textbooks' },
              { value: 'b', label: 'Reading log' },
            ]}
          />
          <TabPanel value={v}>panel {v}</TabPanel>
        </>
      );
    }
    const { container } = render(<T />);
    const second = screen.getByRole('tab', { name: 'Reading log' });
    fireEvent.click(second);
    expect(second).toHaveAttribute('aria-selected', 'true');
    fireEvent.keyDown(second, { key: 'ArrowRight' });
    expect(screen.getByRole('tab', { name: 'Textbooks' })).toHaveAttribute('aria-selected', 'true');
    await expectAccessible(container);
  });

  test('Field, SelectField, TextAreaField, Checkbox', async () => {
    const { container } = render(
      <>
        <Field label="Name" error="Name is required" hint="As your child likes to be called" />
        <SelectField label="Color">
          <option>blue</option>
        </SelectField>
        <TextAreaField label="Notes" />
        <Checkbox label="Can see grades" />
      </>,
    );
    const input = screen.getByLabelText('Name');
    expect(input).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByRole('alert')).toHaveTextContent('Name is required');
    expect(screen.getByLabelText('Color')).toBeInTheDocument();
    expect(screen.getByLabelText('Can see grades')).toBeInTheDocument();
    await expectAccessible(container);
  });

  test('ProgressBar', async () => {
    const { container } = render(<ProgressBar label="5 of 12 done" value={5} max={12} />);
    expect(screen.getByRole('progressbar', { name: '5 of 12 done' })).toHaveAttribute(
      'aria-valuenow',
      '5',
    );
    await expectAccessible(container);
  });

  test('EmptyState and Avatar', async () => {
    const { container } = render(
      <>
        <EmptyState>Everything is on the calendar.</EmptyState>
        <Avatar name="Eli" color="blue" />
      </>,
    );
    expect(screen.getByText('Everything is on the calendar.')).toBeInTheDocument();
    expect(screen.getByText('E')).toBeInTheDocument();
    await expectAccessible(container);
  });

  test('Dialog closes on Escape', async () => {
    const onClose = vi.fn();
    render(
      <Dialog open title="Move a repeating block" onClose={onClose} actions={<Button>All</Button>}>
        <p>Which blocks?</p>
      </Dialog>,
    );
    expect(screen.getByRole('dialog', { name: 'Move a repeating block' })).toBeInTheDocument();
    fireEvent.keyDown(document, { key: 'Escape' });
    expect(onClose).toHaveBeenCalled();
    await expectAccessible(document.body);
  });

  test('Toast', async () => {
    function T() {
      const t = useToast();
      return <Button onClick={() => t.show('Saved')}>Save</Button>;
    }
    const { container } = render(
      <ToastProvider>
        <T />
      </ToastProvider>,
    );
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(screen.getByRole('status')).toHaveTextContent('Saved');
    await expectAccessible(container);
  });
});
