// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import AxeBuilder from '@axe-core/playwright';
import { expect, test, type Page } from '@playwright/test';

/**
 * Saves the page as `screens/<project>/<name>.png` and holds it to WCAG 2.2 AA. A page with a dialog or a
 * menu open is drawn as the viewport, where its overlay covers the page. A page taller than the screen
 * with a phone action bar is drawn in a screen as tall as the page, so the sticky bar sits after the
 * last card as on the canvas, where a full-page capture at the first screen's height drew it across a card.
 */
export async function capture(page: Page, name: string) {
    await page.waitForLoadState('networkidle');
    const overlaid = (await page.locator('[role="dialog"], [role="alertdialog"], [role="menu"]').count()) > 0;
    const screen = page.viewportSize();
    const height = await page.evaluate(() => document.documentElement.scrollHeight);
    const barred = await page.locator('[data-slot="page-actions"]').first().isVisible();
    const tall = !overlaid && barred && screen !== null && height > screen.height;
    if (tall) await page.setViewportSize({ width: screen.width, height });
    // A sheet or a dialog that still slides in is drawn where it comes to rest.
    await page.screenshot({
        path: `screens/${test.info().project.name}/${name}.png`,
        fullPage: !overlaid,
        animations: 'disabled',
    });
    if (tall) await page.setViewportSize(screen);
    const axe = await new AxeBuilder({ page }).withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa']).analyze();
    expect(axe.violations, `axe on ${name}`).toEqual([]);
}

/** Signs in through the test provider, which approves every request. */
export async function signIn(page: Page) {
    await page.goto('/sign-in');
    await page.getByRole('link', { name: /FerroSMART/ }).click();
    await page.waitForURL('/');
}

/** Has the console read in Dutch, as a steward chooses in the account menu. */
export async function inDutch(page: Page) {
    const status = await page.evaluate(async () => {
        const token = document.querySelector<HTMLMetaElement>('meta[name="csrf-token"]')?.content ?? '';
        const answer = await fetch('/language', {
            method: 'PUT',
            headers: { 'Content-Type': 'application/json', 'X-CSRF-TOKEN': token },
            body: JSON.stringify({ locale: 'nl' }),
            redirect: 'manual',
        });
        return answer.type;
    });
    expect(status, 'the language is kept').toBe('opaqueredirect');
}
