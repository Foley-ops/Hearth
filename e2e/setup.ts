// Shared household setup for the student portal specs (S357 moved it here from student-portal.spec.ts).
import { readFileSync } from 'node:fs';
import path from 'node:path';
import type { Page } from '@playwright/test';
import { api, expect, root, type HearthServer } from './fixtures';

interface Node {
  id: string;
  number: string | null;
  children: Node[];
}
const find = (nodes: Node[], n: string): Node | undefined =>
  nodes.flatMap((x) => [x, ...x.children]).find((x) => x.number === n) ??
  nodes.map((x) => find(x.children, n)).find(Boolean);

export interface EliSection {
  /** Eli's student id. */
  eli: string;
  textbookId: string;
  /** The assignment generated for section 1.1 of "Sample Math 5". */
  assignment: { id: string; title: string };
}

/**
 * As the signed-in demo guardian: Eli's textbook "Sample Math 5" with its structure pack, an
 * assignment generated for section 1.1, and the guardian's private answers 1.1.1 = 3/4 and 1.1.2 = 12.
 */
export async function setupEliSection(page: Page): Promise<EliSection> {
  const students = await api<{ id: string; displayName: string }[]>(page, 'student.list', {});
  const eli = students.find((s) => s.displayName === 'Eli')!.id;
  const courses = await api<{ id: string; title: string }[]>(page, 'course.list', {});
  const math5 = courses.find((c) => c.title === 'Math 5')!.id;
  const tb = await api<{ id: string }>(page, 'textbook.add', {
    book: {
      title: 'Sample Math 5',
      publisher: 'Example Press',
      kind: 'textbook',
    },
    studentId: eli,
    courseId: math5,
    status: 'in_use',
  });
  const pack = JSON.parse(
    readFileSync(path.join(root, 'fixtures', 'structure', 'sample-math-5.structure.json'), 'utf8'),
  );
  await api(page, 'structure.importPack', { textbookId: tb.id, pack });
  const tree = await api<Node[]>(page, 'structure.get', { textbookId: tb.id });
  const section = find(tree, '1.1')!;
  await api(page, 'assignment.generateCommit', {
    textbookId: tb.id,
    nodeIds: [section.id],
    templateKey: 'aops-section',
    days: ['MO', 'TU', 'WE', 'TH', 'FR'],
  });
  await api(page, 'answerKey.set', {
    textbookId: tb.id,
    entries: [
      { problemLabel: '1.1.1', answer: '3/4', requireLowestTerms: false },
      { problemLabel: '1.1.2', answer: '12', requireLowestTerms: false },
    ],
  });
  const work = await api<{ id: string; title: string }[]>(page, 'assignment.list', { studentId: eli });
  // The demo seed has its own Prealgebra sections; this is the one generated above.
  const assignment = work.find((a) => a.title.includes('1.1') && !a.title.startsWith('Prealgebra'))!;
  expect(assignment, 'the generated 1.1 assignment').toBeTruthy();
  return { eli, textbookId: tb.id, assignment: { id: assignment.id, title: assignment.title } };
}

/** Sign out of whoever is signed in (guardian or student). */
export async function signOut(page: Page) {
  await page.evaluate(async () => {
    const st = await fetch('/api/auth.status', {
      method: 'POST',
      body: '{}',
    }).then((r) => r.json());
    await fetch('/api/auth.logout', {
      method: 'POST',
      body: '{}',
      headers: {
        'Content-Type': 'application/json',
        'X-CSRF-Token': st.me?.csrfToken ?? '',
      },
    });
  });
}

/** Eli signs in with his PIN on the student sign-in page (tablet layout at this viewport). */
export async function signInEli(page: Page, server: HearthServer) {
  await page.goto(`${server.url}/login?student=1`);
  await page.getByRole('group', { name: 'Pick your name' }).getByRole('button', { name: 'Eli' }).click();
  for (const d of '1111') await page.getByRole('button', { name: d, exact: true }).click();
  await page.getByRole('button', { name: 'Go' }).click();
  await expect(page.locator('[data-layout="tablet"]')).toBeVisible();
}
