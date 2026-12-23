// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { expect, test, type Page } from '@playwright/test';

const PERSON = '0193f2a4-7c1e-7000-8000-000000000001';
const VALUE = 'synthetic-value-4471';

/** Signs in through the test provider, which approves every request. */
async function signIn(page: Page) {
    await page.goto('/sign-in');
    await page.getByRole('link', { name: /FerroSMART/ }).click();
    await page.waitForURL('/');
}

for (const seconds of [10, 30]) {
    test(`a revealed identifier stays for the ${seconds} seconds the steward chose`, async ({ page }) => {
        await signIn(page);
        await page.goto('/preferences');
        await page.getByText(`${seconds} seconds`, { exact: true }).click();
        const kept = page.waitForResponse((answer) => answer.request().method() === 'PUT');
        await page.getByRole('button', { name: 'Save' }).click();
        await kept;

        await page.route('**/reveal', (route) =>
            route.fulfill({ json: { value: VALUE, system: 'urn:oid:2.999.10.1', seconds, action: 'a-1' } }),
        );
        await page.clock.install();
        await page.goto(`/persons/${PERSON}`);
        await page
            .getByRole('button', { name: /^Reveal the/ })
            .first()
            .click();
        const dialog = page.getByRole('alertdialog');
        await expect(dialog.getByText(`The value shows for ${seconds} seconds.`)).toBeVisible();
        await dialog.getByLabel('Reason').fill('Checked with the ward');
        await dialog.getByRole('button', { name: 'Reveal' }).click();
        await expect(page.getByText(VALUE)).toBeVisible();
        await page.clock.runFor((seconds - 2) * 1000);
        await expect(page.getByText(VALUE)).toBeVisible();
        await page.clock.runFor(3000);
        await expect(page.getByText(VALUE)).toHaveCount(0);
    });
}
