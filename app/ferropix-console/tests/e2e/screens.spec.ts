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
async function capture(page: Page, name: string) {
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
async function signIn(page: Page) {
    await page.goto('/sign-in');
    await page.getByRole('link', { name: /FerroSMART/ }).click();
    await page.waitForURL('/');
}

test('the sign-in page', async ({ page }) => {
    await page.goto('/sign-in');
    await capture(page, 'sign-in');
});

test('the overview', async ({ page }) => {
    await signIn(page);
    await expect(page.getByRole('heading', { level: 1, name: 'Overview' })).toBeVisible();
    await capture(page, 'overview');
});

test('the not-found page, signed in', async ({ page }) => {
    await signIn(page);
    await page.goto('/no-such-page');
    await capture(page, 'not-found');
});

test('the not-found page, signed out', async ({ page }) => {
    await page.goto('/no-such-page');
    await capture(page, 'not-found-guest');
});

test('the session-expired page', async ({ page }) => {
    await page.goto('/session-expired');
    await capture(page, 'session-expired');
});

test('the sign-out lands on the signed-out page', async ({ page }, info) => {
    await signIn(page);
    if (info.project.name === 'phone') {
        // The phone shell lists the user's items flat in the opened menu.
        await page.getByRole('button', { name: 'Open the menu' }).click();
        await page.getByRole('dialog').getByRole('button', { name: 'Log out' }).click();
    } else {
        await page
            .getByRole('button', { name: /Data steward|Administrator/ })
            .last()
            .click();
        await page.getByRole('menuitem', { name: 'Log out' }).click();
    }
    await page.waitForURL('/signed-out');
    await capture(page, 'signed-out');
});

test('no response is stored by a cache', async ({ page }) => {
    const answer = await page.goto('/sign-in');
    expect(answer?.headers()['cache-control']).toBe('no-store');
});

const PERSON = '0193f2a4-7c1e-7000-8000-000000000001';

test('the persons list', async ({ page }) => {
    await signIn(page);
    await page.goto('/persons');
    await expect(page.getByRole('heading', { level: 1, name: 'Persons' })).toBeVisible();
    await capture(page, 'persons');
});

test('a person, its identifiers', async ({ page }) => {
    await signIn(page);
    await page.goto(`/persons/${PERSON}`);
    await expect(page.getByRole('heading', { level: 1, name: 'Jordan A. Sample' })).toBeVisible();
    await capture(page, 'person');
});

test('a person, its records', async ({ page }) => {
    await signIn(page);
    await page.goto(`/persons/${PERSON}?tab=records`);
    await capture(page, 'person-records');
});

test('a person, its history', async ({ page }) => {
    await signIn(page);
    await page.goto(`/persons/${PERSON}?tab=history`);
    await capture(page, 'person-history');
});

test('a person, the merge sheet', async ({ page }) => {
    await signIn(page);
    await page.goto(`/persons/${PERSON}`);
    await page.getByRole('button', { name: 'Merge with…' }).first().click();
    await expect(page.getByRole('dialog')).toBeVisible();
    await capture(page, 'person-merge');
});

test('find a person, with results', async ({ page }) => {
    await signIn(page);
    await page.goto('/search');
    await page.getByLabel('Family name').fill('Sample');
    await page.getByLabel('Family name').press('Enter');
    await expect(page.getByText('3 persons match')).toBeVisible();
    expect(page.url()).not.toContain('Sample');
    await capture(page, 'search');
});

const PAIR = '0193f2b0-1a2b-7000-8000-000000010491';
const MERGE = '0193f2a5-0000-7000-8000-00000000000b';

test('the review queue', async ({ page }) => {
    await signIn(page);
    await page.goto('/queue');
    await expect(page.getByRole('heading', { level: 1, name: 'Review queue' })).toBeVisible();
    await capture(page, 'queue');
});

test('the review queue, a pair beside it', async ({ page }) => {
    await signIn(page);
    await page.goto(`/queue?pair=${PAIR}`);
    await expect(page.getByRole('dialog')).toBeVisible();
    await capture(page, 'queue-pair');
});

test('a pair, compared', async ({ page }) => {
    await signIn(page);
    await page.goto(`/pairs/${PAIR}`);
    await expect(page.getByRole('heading', { level: 1, name: 'Pair 00010491' })).toBeVisible();
    await capture(page, 'pair');
});

test('a pair, its identifiers', async ({ page }) => {
    await signIn(page);
    await page.goto(`/pairs/${PAIR}?tab=identifiers`);
    await capture(page, 'pair-identifiers');
});

test('a pair, the other candidates', async ({ page }) => {
    await signIn(page);
    await page.goto(`/pairs/${PAIR}?tab=others`);
    await capture(page, 'pair-others');
});

test('a pair, the link named before it is confirmed', async ({ page }) => {
    await signIn(page);
    await page.goto(`/pairs/${PAIR}`);
    await page.getByLabel('Reason').fill('Same patient, the phone number changed');
    await page.getByRole('button', { name: 'Link records' }).click();
    await expect(page.getByRole('alertdialog')).toBeVisible();
    await capture(page, 'pair-link');
});

test('the merges', async ({ page }) => {
    await signIn(page);
    await page.goto('/merges');
    await expect(page.getByRole('heading', { level: 1, name: 'Merges' })).toBeVisible();
    await capture(page, 'merges');
});

test('a merge', async ({ page }) => {
    await signIn(page);
    await page.goto(`/merges/${MERGE}`);
    await expect(page.getByRole('heading', { level: 1, name: 'Merge 0000000b' })).toBeVisible();
    await capture(page, 'merge');
});

test('a merge, the undo dialog', async ({ page }) => {
    await signIn(page);
    await page.goto(`/merges/${MERGE}`);
    await page.getByRole('button', { name: 'Undo merge' }).first().click();
    await expect(page.getByRole('alertdialog')).toBeVisible();
    await capture(page, 'merge-undo');
});

test('the sources', async ({ page }) => {
    await signIn(page);
    await page.goto('/sources');
    await expect(page.getByRole('heading', { level: 1, name: 'Sources' })).toBeVisible();
    await capture(page, 'sources');
});

test('a source behind, its day and its messages', async ({ page }) => {
    await signIn(page);
    await page.goto('/sources/GPNET.ADT');
    await expect(page.getByRole('heading', { level: 1, name: 'GPNET|ADT' })).toBeVisible();
    await capture(page, 'source');
});

test('the identifier domains', async ({ page }) => {
    await signIn(page);
    await page.goto('/domains');
    await expect(page.getByRole('heading', { level: 1, name: 'Identifier domains' })).toBeVisible();
    await capture(page, 'domains');
});

test('a domain with its feeds and its definition', async ({ page }) => {
    await signIn(page);
    await page.goto('/domains/0193f2c0-0000-7000-8000-000000000013');
    await expect(page.getByRole('heading', { level: 1, name: 'Laboratory' })).toBeVisible();
    await capture(page, 'domain');
});

test('the form of a new domain', async ({ page }) => {
    await signIn(page);
    await page.goto('/domains/new');
    await expect(page.getByRole('heading', { level: 1, name: 'New identifier domain' })).toBeVisible();
    await expect(page.getByLabel('Identifier type')).toContainText('PI: patient internal identifier');
    await page.getByText('National identifier', { exact: true }).click();
    await expect(page.getByLabel('Identifier type')).toContainText('NI: national unique individual identifier');
    await capture(page, 'domain-new');
});

test('the pseudonym domains', async ({ page }) => {
    await signIn(page);
    await page.goto('/pseudonym-domains');
    await expect(page.getByRole('heading', { level: 1, name: 'Pseudonym domains' })).toBeVisible();
    await capture(page, 'pseudonym-domains');
});

test('a pseudonym domain with its latest resolutions', async ({ page }) => {
    await signIn(page);
    await page.goto('/pseudonym-domains/0193f2c0-0000-7000-8000-000000000040');
    await expect(page.getByRole('heading', { level: 1, name: 'Research cohort A' })).toBeVisible();
    await capture(page, 'pseudonym-domain');
});

test('a pseudonym domain, the sheet that retires it', async ({ page }) => {
    await signIn(page);
    await page.goto('/pseudonym-domains/0193f2c0-0000-7000-8000-000000000040');
    await page.getByRole('button', { name: 'Change', exact: true }).click();
    const sheet = page.getByRole('dialog');
    await expect(sheet.getByText('A retired domain cannot come back.')).toBeVisible();
    await sheet.getByLabel('Retire this domain').click();
    const retire = sheet.getByRole('button', { name: 'Retire the domain' });
    await expect(retire).toBeDisabled();
    await sheet.getByLabel('Reason').fill('The study ended');
    await expect(retire).toBeEnabled();
    await capture(page, 'pseudonym-domain-change');
});

test('resolving a pseudonym asks for a reason', async ({ page }) => {
    await signIn(page);
    await page.goto('/pseudonym-domains');
    await page.getByRole('button', { name: 'Resolve a pseudonym' }).click();
    await expect(page.getByRole('dialog', { name: 'Resolve a pseudonym' })).toBeVisible();
    await capture(page, 'pseudonym-resolve');
});

test('the audit trail, one action picked', async ({ page }) => {
    await signIn(page);
    await page.goto('/audit');
    await expect(page.getByRole('heading', { level: 1, name: 'Audit trail' })).toBeVisible();
    await capture(page, 'audit');
});

test('matching', async ({ page }) => {
    await signIn(page);
    await page.goto('/matching');
    await expect(page.getByRole('heading', { level: 1, name: 'Matching' })).toBeVisible();
    await capture(page, 'matching');
});

test('the settings', async ({ page }) => {
    await signIn(page);
    await page.goto('/settings');
    await expect(page.getByRole('heading', { level: 1, name: 'Settings' })).toBeVisible();
    await capture(page, 'settings');
});

test('the preferences', async ({ page }) => {
    await signIn(page);
    await page.goto('/preferences');
    await expect(page.getByRole('heading', { level: 1, name: 'Preferences' })).toBeVisible();
    await capture(page, 'preferences');
});

test('help with about', async ({ page }) => {
    await signIn(page);
    await page.goto('/help');
    await expect(page.getByRole('heading', { level: 1, name: 'Help' })).toBeVisible();
    await capture(page, 'help');
});

test('the shortcuts dialog', async ({ page }, info) => {
    test.skip(info.project.name === 'phone', 'a phone has no keyboard shortcuts');
    await signIn(page);
    await page.keyboard.press('?');
    await expect(page.getByRole('dialog')).toBeVisible();
    await capture(page, 'shortcuts');
});

test('the command menu finds persons', async ({ page }, info) => {
    test.skip(info.project.name === 'phone', 'a phone opens the menu from its sheet');
    await signIn(page);
    await page.keyboard.press('ControlOrMeta+k');
    await page.getByRole('dialog').getByRole('combobox').fill('jor');
    await expect(page.getByRole('dialog').getByText('Opening a person is logged.')).toBeVisible();
    await capture(page, 'command-menu');
});

test('the user menu', async ({ page }, info) => {
    if (info.project.name === 'phone') {
        await signIn(page);
        await page.getByRole('button', { name: 'Open the menu' }).click();
        await expect(page.getByRole('dialog')).toBeVisible();
        await capture(page, 'phone-menu');
        return;
    }
    await signIn(page);
    await page
        .getByRole('button', { name: /Data steward|Administrator/ })
        .last()
        .click();
    await expect(page.getByRole('menuitem', { name: 'Log out' })).toBeVisible();
    await capture(page, 'user-menu');
});
