// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { expect, test, type Page } from '@playwright/test';

import { capture, inDutch, signIn } from './capture';

const RENAMED = '0193f2b0-1a2b-7000-8000-000000010497';
const UNNAMED = '0193f2b0-1a2b-7000-8000-000000010498';

const words = {
    en: {
        main: 'Names before',
        before: /^Before: Baby girl Sample-Testperson .*, .*3.* to .*9.*/,
        died: /^Death reported: .*20/,
        another: 'Another child had this name before, and a death is reported for that child',
        link: 'Link records',
        row: /^Laboratory: Death reported/,
    },
    nl: {
        main: 'Eerdere namen',
        before: /^Eerder: Baby girl Sample-Testperson .*, .*3.* t\/m .*9.*/,
        died: /^Overlijden gemeld: .*20/,
        another: 'Een ander kind had eerder deze naam, en van dat kind is een overlijden gemeld',
        link: 'Records koppelen',
        row: /^Laboratory: Overlijden gemeld/,
    },
} as const;

/** Holds that the answers cover nothing above them, on the first screen and at the end of the page. */
async function answersHideNothing(page: Page, link: string) {
    const answers = page.locator('[data-slot="answers"]');
    await expect(answers.getByRole('button', { name: link })).toHaveCount(1);
    for (const end of [false, true]) {
        await page.evaluate((down) => window.scrollTo(0, down ? document.documentElement.scrollHeight : 0), end);
        const overlap = await answers.evaluate((element) => {
            const above = element.previousElementSibling;
            return above ? above.getBoundingClientRect().bottom - element.getBoundingClientRect().top : 0;
        });
        expect(overlap, end ? 'at the end' : 'on the first screen').toBeLessThanOrEqual(0);
    }
}

for (const locale of ['en', 'nl'] as const) {
    const w = words[locale];
    const end = locale === 'en' ? '' : '-nl';

    test(`a pair shows the name a child had before and that a twin died (${locale})`, async ({ page }, info) => {
        await signIn(page);
        if (locale === 'nl') await inDutch(page);
        await page.goto(`/pairs/${RENAMED}`);
        await expect(page.getByRole('region', { name: w.main }).getByText(w.before)).toBeVisible();
        await capture(page, `pair-renamed${end}`);
        await answersHideNothing(page, w.link);
        await page.screenshot({ path: `screens/${info.project.name}/pair-renamed-end${end}.png` });
        await page.goto(`/pairs/${RENAMED}?tab=others`);
        await expect(page.getByText(w.died)).toBeVisible();
        await expect(page.getByRole('cell').getByText(w.before)).toBeVisible();
        await capture(page, `pair-renamed-others${end}`);
    });

    test(`a death stands first on a pair, also of a child no pair leads to (${locale})`, async ({ page }) => {
        await signIn(page);
        if (locale === 'nl') await inDutch(page);
        await page.goto(`/pairs/${UNNAMED}`);
        const alerts = page.getByRole('alert');
        await expect(alerts.first()).toContainText(w.died);
        await expect(alerts.nth(1)).toContainText(w.another);
        await capture(page, `pair-died${end}`);
        await page.goto('/queue');
        await expect(page.getByText(w.row).filter({ visible: true })).toBeVisible();
        await capture(page, `queue-death${end}`);
    });
}
