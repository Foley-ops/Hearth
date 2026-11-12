import { readFileSync } from "node:fs";
import path from "node:path";
import type { Page } from "@playwright/test";
import {
  api,
  expect,
  root,
  signInDemo,
  test,
  type HearthServer,
} from "./fixtures";

test.use({
  demo: true,
  viewport: { width: 820, height: 1180 },
  hasTouch: true,
});

interface Node {
  id: string;
  number: string | null;
  children: Node[];
}
const find = (nodes: Node[], n: string): Node | undefined =>
  nodes.flatMap((x) => [x, ...x.children]).find((x) => x.number === n) ??
  nodes.map((x) => find(x.children, n)).find(Boolean);

async function signOut(page: Page) {
  await page.evaluate(async () => {
    const st = await fetch("/api/auth.status", {
      method: "POST",
      body: "{}",
    }).then((r) => r.json());
    await fetch("/api/auth.logout", {
      method: "POST",
      body: "{}",
      headers: {
        "Content-Type": "application/json",
        "X-CSRF-Token": st.me?.csrfToken ?? "",
      },
    });
  });
}

async function signInEli(page: Page, server: HearthServer) {
  await page.goto(`${server.url}/login?student=1`);
  await page
    .getByRole("group", { name: "Pick your name" })
    .getByRole("button", { name: "Eli" })
    .click();
  for (const d of "1111")
    await page.getByRole("button", { name: d, exact: true }).click();
  await page.getByRole("button", { name: "Go" }).click();
  await expect(page.locator('[data-layout="tablet"]')).toBeVisible();
}

test("student answers, adds a photo, turns in; guardian grades; student sees the grade", async ({
  page,
  server,
}) => {
  // Guardian: an auto-checked section for Eli with a private answer key.
  await signInDemo(page, server);
  const students = await api<{ id: string; displayName: string }[]>(
    page,
    "student.list",
    {},
  );
  const eli = students.find((s) => s.displayName === "Eli")!.id;
  const courses = await api<{ id: string; title: string }[]>(
    page,
    "course.list",
    {},
  );
  const math5 = courses.find((c) => c.title === "Math 5")!.id;
  const tb = await api<{ id: string }>(page, "textbook.add", {
    book: {
      title: "Sample Math 5",
      publisher: "Example Press",
      kind: "textbook",
    },
    studentId: eli,
    courseId: math5,
    status: "in_use",
  });
  const pack = JSON.parse(
    readFileSync(
      path.join(root, "fixtures", "structure", "sample-math-5.structure.json"),
      "utf8",
    ),
  );
  await api(page, "structure.importPack", { textbookId: tb.id, pack });
  const tree = await api<Node[]>(page, "structure.get", { textbookId: tb.id });
  const section = find(tree, "1.1")!;
  await api(page, "assignment.generateCommit", {
    textbookId: tb.id,
    nodeIds: [section.id],
    templateKey: "aops-section",
    days: ["MO", "TU", "WE", "TH", "FR"],
  });
  await api(page, "answerKey.set", {
    textbookId: tb.id,
    entries: [
      { problemLabel: "1.1.1", answer: "3/4", requireLowestTerms: false },
      { problemLabel: "1.1.2", answer: "12", requireLowestTerms: false },
    ],
  });
  const work = await api<{ id: string; title: string }[]>(
    page,
    "assignment.list",
    { studentId: eli },
  );
  const assignment = work.find((a) => a.title.includes("1.1"))!;
  await signOut(page);

  // Student on a tablet: PIN sign-in, two answers (one right, one wrong), a photo, turn in.
  await signInEli(page, server);
  await page.goto(`${server.url}/student/work/${assignment.id}`);
  await page.getByLabel("Answer for 1.1.1").fill("0.75");
  await page.getByLabel("Answer for 1.1.2").fill("13");
  await page
    .getByLabel(/Add photo.*1\.1\.1/)
    .setInputFiles(path.join(root, "fixtures", "uploads", "tiny.png"));
  await expect(
    page.getByRole("list", { name: "Attached files" }).getByRole("img"),
  ).toHaveCount(1);
  await page.getByRole("button", { name: "Turn in" }).click();
  await expect(page.getByText("Turned in")).toBeVisible();
  await signOut(page);

  // Guardian: auto-check results on the review page, then a grade.
  await signInDemo(page, server);
  const subs = await api<{ id: string; assignmentId: string }[]>(
    page,
    "submission.list",
    { status: "submitted" },
  );
  const sub = subs.find((s) => s.assignmentId === assignment.id)!;
  await page.goto(`${server.url}/review/${sub.id}`);
  const rows = page.getByRole("table").getByRole("row");
  await expect(rows.filter({ hasText: "1.1.1" })).toContainText("Correct");
  await expect(rows.filter({ hasText: "1.1.2" })).toContainText("Check this");
  await expect(page.getByRole("button", { name: /Zoom in on/ })).toHaveCount(1);
  await page.getByLabel("Score").fill("5");
  await page.getByLabel("Out of").fill("6");
  await page.getByRole("button", { name: "Save grade" }).click();
  await expect(page).toHaveURL(/\/gradebook/);
  await signOut(page);

  // Student sees the grade (permission on in the demo).
  await signInEli(page, server);
  await page.getByRole("link", { name: "My grades" }).click();
  const card = page.locator(".card", { hasText: "Math 5" });
  await expect(card.getByText(assignment.title)).toBeVisible();
  await expect(card.getByText("83%", { exact: true })).toBeVisible();
});
