// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { expect, test, type Page } from '@playwright/test';

import { capture, signIn } from './capture';

const PERSON = '0193f2a4-7c1e-7000-8000-000000000001';
const SEEN = '0193f2a3-d740-7000-8000-000000000009';
const OTHER = '0193f2a3-d740-7000-8000-000000000010';
const THIRD = '0193f2b0-1a2b-7000-8000-000000010493';
const LONG = 'Wilhelmina Alexandra Sample-Testperson van den Voorbeeldenberg-Proefstra';

const EHR = { id: 'd-ehr', system: 'urn:oid:2.999.10.1', name: 'Hospital EHR', kind: 'local' };
const NATIONAL = { id: 'd-bsn', system: 'urn:oid:2.999.10.0', name: 'National ID (BSN)', kind: 'authoritative' };

/** The preview of merging `merged` into the person of the page, `conflicts` between them. */
function previewOf(merged: string, conflicts: object[] = []) {
    return {
        survivor: {
            id: PERSON,
            version: 'version-of-this',
            summary: { name: 'Jordan A. Sample', birth_date: '1980-01-01', gender: 'female' },
            created_at: '2025-01-14T09:00:00Z',
            identifiers: [
                { domain: EHR, last: '471' },
                { domain: NATIONAL, last: '123' },
            ],
        },
        merged: {
            id: merged,
            version: `version-of-${merged}`,
            summary: { name: LONG, birth_date: '1980-01-01', gender: 'female' },
            created_at: '2025-11-03T09:00:00Z',
            identifiers: conflicts.length === 0 ? [] : [{ domain: NATIONAL, last: '456' }],
        },
        conflicts,
        identifiers: [],
        pseudonyms: [],
        subscriptions: 2,
        candidates: [],
    };
}

/** Opens the merge sheet of the person and returns it. */
async function sheet(page: Page) {
    await signIn(page);
    await page.goto(`/persons/${PERSON}`);
    await page.getByRole('button', { name: 'Merge with…' }).first().click();
    return page.getByRole('dialog');
}

test('a changed form clears the preview, and the merge sends the persons it showed', async ({ page }) => {
    await page.route('**/merge/preview', (route) => {
        const other = new URLSearchParams(route.request().postData() ?? '').get('other') ?? '';
        return route.fulfill({ json: previewOf(other) });
    });
    const sent: Record<string, string>[] = [];
    await page.route(`**/persons/${PERSON}/merge`, (route) => {
        sent.push(Object.fromEntries(new URLSearchParams(route.request().postData() ?? '')));
        return route.fulfill({ status: 409, json: {} });
    });
    const dialog = await sheet(page);
    const id = dialog.getByLabel('The other person, by its id');
    const confirm = dialog.getByRole('button', { name: 'Merge', exact: true });

    await id.fill(SEEN);
    await dialog.getByRole('button', { name: 'Preview' }).click();
    await expect(dialog.getByText(SEEN)).toBeVisible();
    await dialog.getByLabel('Reason').fill('Same patient, confirmed by the ward');
    await expect(confirm).toBeEnabled();
    await capture(page, 'person-merge-preview');

    await id.fill(OTHER);
    await expect(dialog.getByText(SEEN)).toHaveCount(0);
    await expect(confirm).toBeDisabled();

    await dialog.getByRole('button', { name: 'Preview' }).click();
    await expect(dialog.getByText(OTHER)).toBeVisible();
    await dialog.getByLabel('Reason').fill('Same patient');
    await confirm.click();
    await expect(dialog.getByText('One of the two persons changed since the preview')).toBeVisible();
    expect(sent).toEqual([
        {
            survivor: PERSON,
            survivor_version: 'version-of-this',
            merged: OTHER,
            merged_version: `version-of-${OTHER}`,
            reason: 'Same patient',
        },
    ]);
    await expect(confirm).toBeDisabled();
    await capture(page, 'person-merge-changed');
});

test('a merge over two national numbers names them first and offers no confirmation', async ({ page }) => {
    await page.route('**/merge/preview', (route) =>
        route.fulfill({ json: previewOf(SEEN, [{ domain: NATIONAL, first: ['123'], second: ['456'] }]) }),
    );
    const dialog = await sheet(page);
    await dialog.getByLabel('The other person, by its id').fill(SEEN);
    await dialog.getByRole('button', { name: 'Preview' }).click();
    await expect(dialog.getByRole('alert')).toContainText('National ID (BSN): •••• 123 and •••• 456.');
    await expect(dialog.getByLabel('Reason')).toHaveCount(0);
    await expect(dialog.getByRole('button', { name: 'Merge', exact: true })).toBeDisabled();
    await capture(page, 'person-merge-two-numbers');
});

test('a late preview of an earlier id never shows beside the changed one', async ({ page }) => {
    let release = () => {};
    const held = new Promise<void>((resolve) => {
        release = resolve;
    });
    await page.route('**/merge/preview', async (route) => {
        await held;
        await route.fulfill({ json: previewOf(SEEN) });
    });
    const dialog = await sheet(page);
    const id = dialog.getByLabel('The other person, by its id');
    await id.fill(SEEN);
    const late = page.waitForResponse('**/merge/preview');
    await dialog.getByRole('button', { name: 'Preview' }).click();
    await id.fill(OTHER);
    release();
    await (await late).finished();
    // A frame drawn after the answer has every state change the answer made.
    await page.evaluate(() => new Promise((drawn) => requestAnimationFrame(() => requestAnimationFrame(drawn))));
    await expect(dialog.getByText(SEEN)).toHaveCount(0);
    await expect(dialog.getByRole('button', { name: 'Merge', exact: true })).toBeDisabled();
});

test('a server that does not answer is named as that, in the merge and in the undo', async ({ page }) => {
    await page.route('**/merge/preview', (route) => route.fulfill({ status: 503, json: {} }));
    await page.route('**/undo/preview', (route) => route.fulfill({ status: 503, json: {} }));
    const dialog = await sheet(page);
    await dialog.getByLabel('The other person, by its id').fill(SEEN);
    await dialog.getByRole('button', { name: 'Preview' }).click();
    await expect(dialog.getByText('FerroPIX did not answer, so there is no preview')).toBeVisible();

    await page.goto('/merges/0193f2a5-0000-7000-8000-00000000000b');
    await page.getByRole('button', { name: 'Undo merge' }).first().click();
    const undo = page.getByRole('alertdialog');
    await expect(undo.getByText('FerroPIX did not answer, so there is no preview')).toBeVisible();
    await capture(page, 'merge-undo-unreachable');
});

test('the undo leads to the question whose the results are', async ({ page }) => {
    const asked = '0193f2a5-0000-7000-8000-0000000000aa';
    await signIn(page);
    await page.route('**/undo', (route) => route.fulfill({ status: 200, json: { questions: [asked] } }));
    await page.goto(`/persons/${PERSON}`);
    await page.getByRole('button', { name: 'Undo latest merge' }).click();
    const undo = page.getByRole('alertdialog');
    await undo.getByLabel('Reason').fill('two patients');
    await undo.getByRole('button', { name: 'Undo merge' }).click();
    await page.waitForURL(`**/questions?asked=${asked}`);
    await expect(page.getByText(/They are separate patients now/)).toBeVisible();
    await expect(page.getByRole('button', { name: 'Answer', exact: true }).first()).toBeInViewport();

    // Two clicks beside the choice and the reason: Answer, and Answer in the dialog.
    let sent: unknown;
    await page.route('**/questions/pseudonyms/*/answer', (route) => {
        sent = Object.fromEntries(new URLSearchParams(route.request().postData() ?? ''));
        return route.fulfill({ status: 200, json: { action: asked } });
    });
    await page.getByRole('button', { name: 'Answer', exact: true }).first().click();
    const dialog = page.getByRole('alertdialog').or(page.getByRole('dialog'));
    await expect(dialog.getByText(/^Hospital EHR ••••\s938\. /)).toBeVisible();
    await expect(dialog.getByText(/^Hospital EHR ••••\s205\. /)).toBeVisible();
    await dialog.getByRole('radio', { name: /Robin/ }).click();
    await dialog.getByLabel('Reason').fill('read in the record');
    await capture(page, 'merge-undo-answer');
    await dialog.getByRole('button', { name: 'Answer', exact: true }).click();
    await expect(page.getByText('The answer is saved, and the subscribers are told.')).toBeVisible();
    expect(sent).toEqual({ whose: THIRD, reason: 'read in the record' });
});
