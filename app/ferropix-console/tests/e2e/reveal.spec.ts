// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { expect, test } from '@playwright/test';

import { signIn } from './capture';

const PERSON = '0193f2a4-7c1e-7000-8000-000000000001';
const VALUE = 'synthetic-value-4471';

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
        const opened = new Date();
        await page.clock.install({ time: opened });
        await page.goto(`/persons/${PERSON}`);
        await page
            .getByRole('button', { name: /^Reveal the/ })
            .first()
            .click();
        const dialog = page.getByRole('alertdialog');
        await expect(dialog.getByText(`The value shows for ${seconds} seconds.`)).toBeVisible();
        await dialog.getByLabel('Reason').fill('Checked with the ward');
        // The clock stands still from here, so only the test moves it.
        await page.clock.pauseAt(new Date(opened.getTime() + 60_000));
        await dialog.getByRole('button', { name: 'Reveal' }).click();
        await expect(page.getByText(VALUE)).toBeVisible();
        // One second at a time: the page counts each one down before it asks for the next.
        for (let left = seconds; left > 0; left -= 1) {
            await expect(page.getByText(`Hides in ${left} s`)).toBeVisible();
            await expect(page.getByText(VALUE)).toBeVisible();
            await page.clock.runFor(1000);
        }
        await expect(page.getByText(VALUE)).toHaveCount(0);
    });
}
