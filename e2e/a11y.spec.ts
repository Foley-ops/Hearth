// S190: axe (WCAG 2.1 A/AA) on every route, at desktop, tablet and phone sizes; S355: again with
// the easier-to-read display on for the guardian and both children.
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { api, expect, signInDemo, test, type HearthServer } from './fixtures';

test.use({ demo: true });
test.setTimeout(240_000);

const VIEWPORTS = {
  desktop: { width: 1280, height: 800 },
  tablet: { width: 820, height: 1180 },
  phone: { width: 390, height: 844 },
};

interface Found {
  where: string;
  id: string;
  help: string;
  targets: string[];
}

async function scan(page: Page, where: string, out: Found[]) {
  await page.waitForLoadState('networkidle');
  await page.waitForTimeout(150);
  const r = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa']).analyze();
  for (const v of r.violations) {
    out.push({ where, id: v.id, help: v.help, targets: v.nodes.map((n) => n.target.join(' ')) });
  }
}

async function signOut(page: Page) {
  await page.evaluate(async () => {
    const st = await fetch('/api/auth.status', { method: 'POST', body: '{}' }).then((r) => r.json());
    await fetch('/api/auth.logout', {
      method: 'POST',
      body: '{}',
      headers: { 'Content-Type': 'application/json', 'X-CSRF-Token': st.me?.csrfToken ?? '' },
    });
  });
}

async function signInStudent(page: Page, server: HearthServer, name: string, pin: string) {
  await page.goto(`${server.url}/login?student=1`);
  await page.getByRole('group', { name: 'Pick your name' }).getByRole('button', { name }).click();
  for (const d of pin) await page.getByRole('button', { name: d, exact: true }).click();
  await page.getByRole('button', { name: 'Go' }).click();
  await page.waitForURL(/\/student\//);
}

for (const [label, viewport] of Object.entries(VIEWPORTS)) {
  test(`no WCAG A/AA violations · ${label}`, async ({ page, server }) => {
    await page.setViewportSize(viewport);
    const found: Found[] = [];
    await page.goto(`${server.url}/login`);
    await scan(page, `${label} /login`, found);

    await signInDemo(page, server);
    const students = await api<{ id: string; displayName: string }[]>(page, 'student.list', {});
    const eli = students.find((s) => s.displayName === 'Eli')!.id;
    const books = await api<{ id: string }[]>(page, 'textbook.list', {});
    const routes = [
      '/today',
      '/week',
      '/week?view=month',
      '/lessons',
      '/gradebook',
      '/books',
      '/books?tab=reading',
      `/books/textbooks/${books[0].id}/structure`,
      `/books/textbooks/${books[0].id}/builder`,
      '/compliance',
      '/library',
      '/review/missing',
      `/portfolio/${eli}`,
      `/transcript/${eli}`,
      `/transcript/${eli}?tab=targets`,
      '/assessments',
      '/settings/students',
      '/settings/terms',
      '/settings/courses',
      '/settings/categories',
      '/settings/rhythms',
      '/settings/backup',
      '/settings/export',
      '/settings/calendars',
      '/settings/privacy',
      '/community',
      '/plugins',
      '/no-such-page',
    ];
    for (const r of routes) {
      await page.goto(`${server.url}${r}`);
      await scan(page, `${label} ${r}`, found);
    }
    // The College targets tab again with a target (the demo seed has none): the gap grid and a
    // test cell's evidence drawer with Link a result.
    await api(page, 'college.save', {
      target: {
        studentId: eli,
        name: 'Sample State University',
        sourceUrl: 'https://admissions.example.edu/homeschool',
        checkedOn: new Date().toLocaleDateString('en-CA'),
      },
      requirements: [
        { kind: 'area', area: 'english', requiredUnits: 4 },
        { kind: 'test', label: 'SAT or ACT', policy: 'required' },
      ],
    });
    await page.goto(`${server.url}/transcript/${eli}?tab=targets`);
    await page.getByRole('rowheader', { name: 'SAT or ACT' }).locator('xpath=..').getByRole('button').click();
    await expect(page.getByRole('complementary', { name: 'SAT or ACT' })).toBeVisible();
    await scan(page, `${label} /transcript/${eli}?tab=targets (grid and drawer)`, found);
    await signOut(page);

    await signInStudent(page, server, 'Eli', '1111');
    for (const r of [
      '/student/today',
      '/student/work',
      '/student/books',
      '/student/grades',
      '/student/portfolio',
      '/student/me',
    ]) {
      await page.goto(`${server.url}${r}`);
      await scan(page, `${label} Eli ${r}`, found);
    }
    await signOut(page);
    await signInStudent(page, server, 'June', '2222');
    await scan(page, `${label} June /student/today`, found);
    await page.goto(`${server.url}/student/me`);
    await scan(page, `${label} June /student/me`, found);
    await signOut(page);

    // S355: the easier-to-read display, for the guardian and for both children, in a real browser
    // (colour contrast included).
    await signInDemo(page, server);
    await api(page, 'a11y.set', { display: 'easier', showReadAloud: true });
    const june = students.find((s) => s.displayName === 'June')!.id;
    for (const id of [eli, june]) await api(page, 'a11y.setStudent', { studentId: id, display: 'easier' });
    const work = await api<{ id: string }[]>(page, 'assignment.list', { studentId: eli });
    for (const r of ['/today', '/gradebook', '/settings/accessibility']) {
      await page.goto(`${server.url}${r}`);
      await expect(page.locator('html')).toHaveAttribute('data-display', 'easier');
      await scan(page, `${label} easier ${r}`, found);
    }
    await api(page, 'a11y.set', { display: 'standard', showReadAloud: false });
    await signOut(page);
    await signInStudent(page, server, 'Eli', '1111');
    const eliRoutes = ['/student/today', ...(work[0] ? [`/student/work/${work[0].id}`] : [])];
    for (const r of eliRoutes) {
      await page.goto(`${server.url}${r}`);
      await expect(page.locator('html')).toHaveAttribute('data-display', 'easier');
      await scan(page, `${label} easier Eli ${r}`, found);
    }
    await signOut(page);
    await signInStudent(page, server, 'June', '2222');
    await expect(page.locator('html')).toHaveAttribute('data-display', 'easier');
    await scan(page, `${label} easier June /student/today`, found);
    await signOut(page);
    await signInDemo(page, server);
    for (const id of [eli, june]) await api(page, 'a11y.setStudent', { studentId: id, display: 'standard' });

    expect(found, JSON.stringify(found, null, 2)).toEqual([]);
  });
}
