import axe from 'axe-core';

/** Runs axe on a container and returns violations (color-contrast skipped: jsdom has no layout). */
export async function axeViolations(container: Element) {
  const result = await axe.run(container, {
    rules: { 'color-contrast': { enabled: false }, region: { enabled: false } },
  });
  return result.violations;
}
