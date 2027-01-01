// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { expect, test, type Locator } from '@playwright/test';

import { capture, inDutch, signIn } from './capture';

test('the sign-in page', async ({ page }) => {
    await page.goto('/sign-in');
    await capture(page, 'sign-in');
});

test('the overview', async ({ page }) => {
    await signIn(page);
    await expect(page.getByRole('heading', { level: 1, name: 'Overview' })).toBeVisible();
    await expect(page.getByText('3 persons hold two different numbers')).toBeVisible();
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

test('a person of two numbers, the numbers named first', async ({ page }) => {
    await signIn(page);
    await page.goto('/persons/0193f2a4-7c1e-7000-8000-000000000002');
    await expect(page.getByText('Two different numbers in one person')).toBeVisible();
    await expect(page.getByRole('link', { name: 'Compare the records' })).toBeVisible();
    await capture(page, 'person-two-numbers');
});

test('the persons that hold two numbers', async ({ page }) => {
    await signIn(page);
    await page.goto('/persons?two_numbers=true');
    await expect(page.getByRole('heading', { level: 1, name: 'Persons' })).toBeVisible();
    await capture(page, 'persons-two-numbers');
});

test('the persons that hold one number many hold', async ({ page }) => {
    await signIn(page);
    await expect(page.getByText('37 persons hold the number ending in 000')).toBeVisible();
    await capture(page, 'overview-shared-number');
    await page.getByRole('link', { name: /37 persons hold the number/ }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Persons' })).toBeVisible();
    await capture(page, 'persons-shared-number');
});

test('a person, its records', async ({ page }) => {
    await signIn(page);
    await page.goto(`/persons/${PERSON}?tab=records`);
    await capture(page, 'person-records');
});

test('one record is taken out of a person', async ({ page }) => {
    await signIn(page);
    await page.goto(`/persons/${PERSON}?tab=records`);
    await page
        .getByRole('button', { name: /^Take out/ })
        .last()
        .click();
    await expect(page.getByRole('alertdialog').or(page.getByRole('dialog'))).toContainText('out of this person');
    await capture(page, 'person-separate');
});

for (const language of ['en', 'nl'] as const) {
    test(`whose the results are is asked once a record is taken out, in ${language}`, async ({ page }) => {
        await signIn(page);
        if (language === 'nl') await inDutch(page);
        await page.goto(`/persons/${PERSON}?tab=records`);
        const act = language === 'nl' ? 'Uitnemen' : 'Take out';
        await page
            .getByRole('button', { name: new RegExp(`^${act}`) })
            .last()
            .click();
        const dialog = page.getByRole('alertdialog').or(page.getByRole('dialog'));
        await dialog.getByRole('textbox').fill('two patients');
        await dialog.getByRole('button', { name: act }).click();
        await page.waitForURL('**/questions?asked=*');
        const answer = language === 'nl' ? 'Antwoord' : 'Answer';
        await expect(page.getByRole('button', { name: answer, exact: true }).first()).toBeInViewport();
        await capture(page, `person-separate-whose-${language}`);
    });
}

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

test('a search nobody can be found by says so', async ({ page }) => {
    await signIn(page);
    await page.goto('/search');
    await page.getByLabel('Family name').fill('Namealone');
    await page.getByLabel('Family name').press('Enter');
    await expect(page.getByRole('alert')).toContainText('Nobody was looked for');
    await expect(page.getByText('persons match')).toHaveCount(0);
    await capture(page, 'search-too-few');
});

test('find a person, with results', async ({ page }) => {
    await signIn(page);
    await page.goto('/search');
    await page.getByLabel('Birth date').fill('1980-01-01');
    await page.getByLabel('Family name').fill('Sample');
    await page.getByLabel('Family name').press('Enter');
    await expect(page.getByText('27 persons match')).toBeVisible();
    expect(page.url()).not.toContain('Sample');
    await capture(page, 'search');

    // What is typed after the search never changes whose next page it is.
    await page.getByLabel('Family name').fill('Other');
    const next = page.waitForRequest('**/search/demographics');
    await page.getByRole('button', { name: /next page/i }).click();
    expect((await next).postDataJSON()).toMatchObject({ family: 'Sample', page: '2' });
    await expect(page.locator('[data-slot="table"] tbody tr')).toHaveCount(2);
    await capture(page, 'search-next');
});

test('find a person by an identifier in every domain', async ({ page }) => {
    await signIn(page);
    await page.goto('/search');
    await page.getByRole('tab', { name: 'Identifier' }).click();
    await expect(page.getByLabel('Domain', { exact: true })).toContainText('Every domain');
    await page.getByLabel('Identifier', { exact: true }).last().fill('4471');
    await page.getByRole('button', { name: 'Search', exact: true }).last().click();
    await expect(page.getByRole('cell', { name: 'Hospital EHR, Laboratory', exact: true })).toBeVisible();
    expect(page.url()).not.toContain('4471');
    await capture(page, 'search-identifier');
});

const PAIR = '0193f2b0-1a2b-7000-8000-000000010491';
const TWINS = '0193f2b0-1a2b-7000-8000-000000010493';
const NEWBORNS = '0193f2b0-1a2b-7000-8000-000000010495';
const CHANGED = '0193f2b0-1a2b-7000-8000-000000010494';
const WITHDRAWN = '0193f2b0-1a2b-7000-8000-000000010496';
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

test('a pair of two national numbers, named first and never linked', async ({ page }) => {
    await signIn(page);
    await page.goto(`/pairs/${TWINS}`);
    await expect(page.getByRole('alert')).toContainText('The two numbers end alike and are different.');
    await capture(page, 'pair-two-numbers');
    await page.getByRole('button', { name: 'Link records' }).click();
    const dialog = page.getByRole('alertdialog');
    await expect(dialog).toContainText('National ID (BSN): •••• 123 and •••• 123.');
    await expect(dialog.getByRole('button')).toHaveText(['Close']);
    await capture(page, 'pair-link-two-numbers');
    await page.goto(`/pairs/${TWINS}?tab=identifiers`);
    await expect(page.getByText('so nothing blocks it')).toHaveCount(0);
    await capture(page, 'pair-identifiers-two-numbers');
    await page.goto(`/queue?pair=${TWINS}`);
    await expect(page.getByRole('dialog').getByRole('alert')).toContainText('Two different numbers');
    await capture(page, 'queue-pair-two-numbers');
});

test('a pair that closed by itself says why and asks nothing', async ({ page }) => {
    await signIn(page);
    await page.goto(`/pairs/${WITHDRAWN}`);
    await expect(page.getByRole('alert')).toHaveCount(1);
    await expect(page.getByRole('alert')).toContainText('This pair closed by itself');
    await expect(page.getByLabel('Reason')).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Link records' })).toHaveCount(0);
    await expect(page.getByText('If you link')).toHaveCount(0);
    await capture(page, 'pair-withdrawn');
});

/** How many tables in `panel` are wider than the place they have. */
function cutOff(panel: Locator) {
    return panel
        .locator('[data-slot="table-container"]')
        .evaluateAll((boxes) => boxes.filter((box) => box.scrollWidth > box.clientWidth).length);
}

test('a pair that may be twins says so, with what each record states of the birth', async ({ page }) => {
    await signIn(page);
    await page.goto(`/queue?pair=${NEWBORNS}`);
    const panel = page.getByRole('dialog');
    await expect(panel.getByRole('heading', { name: 'Pair' })).toBeFocused();
    await expect(panel.getByText('May be twins')).toBeInViewport();
    await expect(panel.getByRole('alert')).toContainText('May be a multiple birth: not said which child');
    await expect(panel.getByRole('row', { name: 'Birth order' })).toContainText('2One of several, not said which');
    await expect(panel.getByRole('row', { name: 'Known since' })).toHaveCount(1);
    expect(await cutOff(panel), 'both records are read without scrolling aside').toBe(0);
    await capture(page, 'queue-pair-maybe-twins');
    await page.goto(`/pairs/${NEWBORNS}`);
    await expect(page.getByRole('alert')).toContainText('May be twins');
    await capture(page, 'pair-maybe-twins');
});

test('a pair that may be twins reads whole in Dutch, down to the button that links', async ({ page }) => {
    await signIn(page);
    await inDutch(page);
    await page.goto(`/queue?pair=${NEWBORNS}`);
    const panel = page.getByRole('dialog');
    await expect(panel.getByRole('heading', { name: 'Paar' })).toBeFocused();
    await expect(panel.getByText('Misschien een tweeling')).toBeInViewport();
    await expect(panel.getByRole('row', { name: 'Geboortevolgorde' })).toContainText('niet gezegd welk kind');
    expect(await cutOff(panel), 'both records are read without scrolling aside').toBe(0);
    await capture(page, 'queue-pair-maybe-twins-nl');
    const link = panel.getByRole('button', { name: 'Records koppelen' });
    await link.scrollIntoViewIfNeeded();
    await expect(link).toBeInViewport();
    await capture(page, 'queue-pair-maybe-twins-nl-end');
});

test('a deferred pair that is back, changed meanwhile, can be decided and not linked', async ({ page }) => {
    await signIn(page);
    await page.goto(`/pairs/${CHANGED}`);
    await expect(page.getByText('A record changed since this pair was found')).toBeVisible();
    await expect(page.getByText('A source removed or replaced one of the records')).toBeVisible();
    await expect(page.getByRole('heading', { name: 'If you link' })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Not a match' })).toBeEnabled();
    await expect(page.getByRole('button', { name: 'Link records' })).toBeDisabled();
    await capture(page, 'pair-changed');
    await page.goto(`/queue?pair=${CHANGED}`);
    await expect(page.getByRole('dialog').getByRole('button', { name: 'Not a match' })).toBeEnabled();
    await capture(page, 'queue-pair-changed');
});

const QUESTION = '0193f2b7-0000-7000-8000-000000000001';
const ANSWERED = '0193f2b7-0000-7000-8000-000000000003';
const LIVES = '0193f2b7-0000-7000-8000-000000000006';
const PASSED = '0193f2b7-0000-7000-8000-000000000007';
const WHOSE = '0193f2b7-0000-7000-8000-000000000008';
const WHOSE_DIED = '0193f2b7-0000-7000-8000-000000000009';
const LIVING =
    'The patient is stored as living. The death of 17 Dec 2026 is not stored. Did they die? Have the source send the death again, as a new message, after your answer.';

test('the messages that may be about another patient', async ({ page }) => {
    await signIn(page);
    await page.goto('/questions');
    await expect(page.getByRole('heading', { level: 1, name: 'Same patient?' })).toBeVisible();
    await expect(page.getByRole('row', { name: /Robin Example/ })).toBeVisible();
    await expect(page.getByRole('row').nth(1)).toContainText('Death reported');
    await expect(page.getByRole('row', { name: /A message says that the patient lives/ })).toHaveCount(1);
    await expect(page.getByRole('row', { name: /Whose number is this/ })).toHaveCount(1);
    await capture(page, 'questions');
});

test('whose results are asked about is answered with what each answer does', async ({ page }) => {
    await signIn(page);
    await page.goto('/questions');
    const heading = page.getByRole('heading', { level: 2, name: /^Whose results are these/ });
    await expect(heading).toBeVisible();
    const deaths = page.getByRole('heading', { level: 2, name: 'Answer these first: they report a death' });
    const top = async (one: typeof heading) => (await one.boundingBox())?.y ?? 0;
    expect(await top(deaths)).toBeLessThan(await top(heading));
    await expect(page.getByText('Some of these results can be of another patient.')).toBeVisible();
    const answer = page.getByRole('button', { name: 'Answer', exact: true });
    await answer.last().click();
    const dialog = page.getByRole('alertdialog').or(page.getByRole('dialog'));
    await expect(dialog.getByRole('radio')).toHaveCount(3);
    await expect(dialog).toContainText('Nobody can tell yet? Choose Cancel.');
    await capture(page, 'questions-whose');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await answer.first().click();
    await expect(dialog).toContainText('They stay at this patient, as now.');
    await expect(dialog.getByRole('radio')).toHaveCount(4);
    await expect(dialog).toContainText('A mix, or nobody can tell');
    await expect(dialog).toContainText('A mix? Cancel, have the few documents of the other patients moved');
    await expect(dialog).toContainText('is then empty until somebody has moved each document');
    await capture(page, 'questions-whose-three');
});

test('results left at the patient who had them are answered again', async ({ page }) => {
    await signIn(page);
    await page.goto('/questions?answered=true');
    await page.getByRole('button', { name: 'Answer again' }).click();
    const dialog = page.getByRole('alertdialog').or(page.getByRole('dialog'));
    await expect(dialog.getByRole('radio')).toHaveCount(2);
    await capture(page, 'questions-whose-again');
});

test('a question shows both persons, and its answer asks a reason and names its effect', async ({ page }) => {
    await signIn(page);
    await page.goto(`/questions/${QUESTION}`);
    await expect(page.getByRole('row', { name: /^Birth date/ })).toContainText('Differs');
    await expect(page.getByRole('row', { name: /^National number/ })).toContainText('Differs');
    await expect(page.getByRole('alert').first()).toContainText('Death reported');
    await expect(page.getByRole('alert').nth(1)).toContainText('2 records (City registry, GP practice)');
    const one = page.getByRole('button', { name: 'One patient' });
    await one.click();
    await expect(page.getByLabel('Reason')).toBeFocused();
    await capture(page, 'question');
    await page.getByLabel('Reason').fill('Checked with the ward');
    await one.click();
    await expect(page.getByRole('alertdialog')).toContainText('A death it has now stays');
    await expect(page.getByRole('alertdialog')).toContainText('undo the merge first and then the answer.');
});

test('a question whether the patient lives says so, and each answer names its effect', async ({ page }) => {
    await signIn(page);
    await page.goto(`/questions/${LIVES}`);
    await expect(page.getByRole('heading', { level: 1, name: 'Does the patient live?' })).toBeVisible();
    await expect(page.getByRole('alert').first()).toContainText('so it stays until you answer');
    await expect(page.getByRole('row', { name: /^Death/ })).toContainText('The patient lives');
    await expect(page.getByRole('button', { name: 'One patient' })).toHaveCount(0);
    await page.getByLabel('Reason').fill('Asked the registry');
    await capture(page, 'question-lives');
    await page.getByRole('button', { name: 'The patient died' }).click();
    await expect(page.getByRole('alertdialog')).toContainText('the death stays');
    await page.getByRole('alertdialog').getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('button', { name: 'The patient lives' }).click();
    await expect(page.getByRole('alertdialog')).toContainText('The death goes from this number');
    await expect(page.getByRole('alertdialog')).toContainText('A death on another record of this patient stays');
});

test('a question whose a number is has three answers, and each names its effect', async ({ page }) => {
    await signIn(page);
    await page.goto(`/questions/${WHOSE}`);
    await expect(page.getByRole('heading', { level: 1, name: 'Whose number is this?' })).toBeVisible();
    await expect(page.getByText('Another patient had this number before')).toContainText('or of neither?');
    await expect(page.getByRole('definition')).toHaveText([
        `It is stored for the patient who has the number now. ${LIVING}`,
        `The number goes to a new record, and it is stored there. ${LIVING}`,
        'Mistyped, or messages of more than one patient: all of it is deleted, a death too, and stored for nobody.',
    ]);
    const headers = page.getByRole('columnheader', { name: /^Message of/ });
    await expect(headers).toHaveCount(3);
    const name = page.getByRole('row', { name: /^Name/ }).getByRole('cell');
    await expect(name.nth(2)).toContainText('Wilhelmina');
    await expect(name.nth(3)).not.toContainText('Wilhelmina');
    const death = page.getByRole('row', { name: /^Death/ }).getByRole('cell');
    await expect(death.nth(2)).toHaveText('Not stated');
    await expect(death.nth(3)).toContainText('2026');
    await expect(death.nth(4)).toHaveText('The patient lives');
    await expect(page.getByRole('alert').first()).toContainText('Another message says that the patient lives.');
    const waits = page.getByRole('region', { name: 'What waits' }).getByRole('listitem');
    await expect(waits).toHaveCount(3);
    await expect(waits.nth(0)).toContainText('Wilhelmina');
    await expect(waits.nth(1)).toContainText('Death reported');
    await expect(waits.nth(1)).not.toContainText('Wilhelmina');
    await expect(waits.nth(2)).toContainText('The patient lives');
    await page.getByLabel('Reason').fill('Asked the ward');
    await expect(page.getByRole('button', { name: 'One patient' })).toBeEnabled();
    await capture(page, 'question-whose');
    // The panel with the reason comes after what waits, from the top of the page too.
    const panel = page.getByLabel('Reason');
    await page.getByRole('heading', { level: 1 }).scrollIntoViewIfNeeded();
    const [low, high] = [await waits.nth(2).boundingBox(), await panel.boundingBox()];
    expect((low?.y ?? 0) + (low?.height ?? 0)).toBeLessThanOrEqual(high?.y ?? 0);
    const dialog = page.getByRole('alertdialog');
    await page.getByRole('button', { name: 'Another patient' }).click();
    await expect(dialog).toContainText('Results that were filed under the number meanwhile do not move');
    await expect(dialog).toContainText(LIVING);
    await capture(page, 'question-whose-another');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('button', { name: 'One patient' }).click();
    await expect(dialog).toContainText(LIVING);
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await page.getByRole('button', { name: 'Neither' }).click();
    await expect(dialog).toContainText(
        /stored for nobody: Death reported: .*2026 · Name, birth date or sex · The patient lives\./,
    );
    await expect(dialog).toContainText('ask it to send this right');
    await capture(page, 'question-whose-neither');
    await dialog.getByRole('button', { name: 'Neither' }).click();
    await page.waitForURL('**/questions');
    await expect(page.getByText('Answered: neither patient, and nothing was stored')).toBeVisible();
});

test('a question whose a number is says that the death is stored where that word is the newest', async ({ page }) => {
    await signIn(page);
    await page.goto(`/questions/${WHOSE_DIED}`);
    await expect(page.getByRole('definition').nth(0)).toHaveText(
        'It is stored for the patient who has the number now. The death of 17 Dec 2026 is stored.',
    );
    await expect(page.getByRole('definition').nth(1)).toHaveText(
        'The number goes to a new record, and it is stored there. The death of 17 Dec 2026 is stored.',
    );
    await page.getByLabel('Reason').fill('Asked the ward');
    await capture(page, 'question-whose-died');
    const dialog = page.getByRole('alertdialog');
    for (const answer of ['One patient', 'Another patient']) {
        await page.getByRole('button', { name: answer }).click();
        await expect(dialog).toContainText('The death of 17 Dec 2026 is stored.');
        await expect(dialog).not.toContainText('stored as living');
        await dialog.getByRole('button', { name: 'Cancel' }).click();
    }
    await inDutch(page);
    await page.goto(`/questions/${WHOSE_DIED}`);
    await expect(page.getByRole('definition').nth(0)).toContainText('Het overlijden van 17 dec 2026 wordt opgeslagen.');
    await capture(page, 'question-whose-died-nl');
});

test('a question whose a number is in Dutch', async ({ page }) => {
    await signIn(page);
    await inDutch(page);
    await page.goto(`/questions/${WHOSE}`);
    await expect(page.getByRole('heading', { level: 1, name: 'Van wie is dit nummer?' })).toBeVisible();
    await page.getByLabel('Reden').fill('Nagevraagd op de afdeling');
    await expect(page.getByRole('definition').nth(0)).toContainText(
        'De patiënt wordt opgeslagen als in leven. Het overlijden van 17 dec 2026 wordt niet opgeslagen.',
    );
    await capture(page, 'question-whose-nl');
    await page.getByRole('button', { name: 'Geen van beiden' }).click();
    await expect(page.getByRole('alertdialog')).toContainText('voor niemand opgeslagen: Overlijden gemeld');
    await capture(page, 'question-whose-neither-nl');
});

test('a question whose number passed on leaves one answer and says what to do', async ({ page }) => {
    await signIn(page);
    await page.goto(`/questions/${PASSED}`);
    await expect(page.getByText('This number passed on to another patient')).toContainText('first and last day');
    await expect(page.getByRole('button', { name: 'One patient' })).toBeDisabled();
    await page.getByLabel('Reason').fill('Asked the hospital');
    await capture(page, 'question-passed');
    await page.getByRole('button', { name: 'Another patient' }).click();
    await expect(page.getByRole('alertdialog')).toContainText('unless the source sends it again');
});

test('a question whose number passed on in Dutch', async ({ page }) => {
    await signIn(page);
    await inDutch(page);
    await page.goto(`/questions/${PASSED}`);
    await expect(page.getByText('Dit nummer is naar een andere patiënt gegaan')).toBeVisible();
    await capture(page, 'question-passed-nl');
});

test('a question whether the patient lives in Dutch', async ({ page }) => {
    await signIn(page);
    await inDutch(page);
    await page.goto(`/questions/${LIVES}`);
    await expect(page.getByRole('heading', { level: 1, name: 'Leeft de patiënt?' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'De patiënt is overleden' })).toBeVisible();
    await capture(page, 'question-lives-nl');
});

test('a question in Dutch', async ({ page }) => {
    await signIn(page);
    await inDutch(page);
    await page.goto(`/questions/${QUESTION}`);
    await expect(page.getByRole('heading', { level: 1, name: 'Dezelfde patiënt?' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Andere patiënt' })).toBeVisible();
    await expect(page.getByRole('alert').first()).toContainText('Overlijden gemeld');
    await expect(page.getByRole('alert').nth(1)).toContainText('kan een andere persoon erbij voegen');
    await capture(page, 'question-nl');
});

test('an answered question shows who was there before and can be undone', async ({ page }) => {
    await signIn(page);
    await page.goto(`/questions/${ANSWERED}`);
    await expect(page.getByRole('columnheader', { name: 'Before the answer' })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Undo the answer' })).toBeEnabled();
    await capture(page, 'question-answered');
});

test('an undo that would leave two patients as one person leads to the history', async ({ page }) => {
    await signIn(page);
    await page.goto(`/questions/${ANSWERED}`);
    await page.getByLabel('Reason').fill('Two patients after all');
    await page.getByRole('button', { name: 'Undo the answer' }).click();
    await page.getByRole('alertdialog').getByRole('button', { name: 'Undo the answer' }).click();
    await expect(page.getByText('Choose "Undo latest merge"')).toBeVisible();
    await expect(page.getByRole('link', { name: 'Open the history of the person' })).toHaveAttribute(
        'href',
        /\?tab=history$/,
    );
    await capture(page, 'question-still-one-person');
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
    const undo = page.getByRole('alertdialog');
    await expect(undo.getByText('Laboratory •••• 815')).toBeVisible();
    await expect(undo.getByText('Pairs it closes')).toHaveCount(0);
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

test('a new domain whose system another domain holds', async ({ page }) => {
    await signIn(page);
    await page.goto('/domains/new');
    await page.getByLabel('Name', { exact: true }).fill('Laboratory, second site');
    await page.getByLabel('System (OID)').fill('2.999.10.3');
    await page.getByLabel('Source', { exact: true }).click();
    await page.getByRole('option').first().click();
    await page.getByRole('button', { name: 'Create domain' }).click();
    await expect(page.getByRole('alert')).toHaveText('Another domain uses this one already.');
    await expect(page.getByLabel('System (OID)')).toBeFocused();
    await expect(page.getByLabel('Name', { exact: true })).toHaveValue('Laboratory, second site');
    await capture(page, 'domain-new-held');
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
    await expect(sheet.getByText('Leave it empty for none.')).toHaveCount(0);
    await sheet.getByRole('switch', { name: 'Retire this domain' }).click();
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
    // The page listens to the keys once it is drawn.
    await expect(page.getByRole('heading', { level: 1, name: 'Overview' })).toBeVisible();
    await page.keyboard.press('?');
    await expect(page.getByRole('dialog')).toBeVisible();
    await capture(page, 'shortcuts');
});

test('the command menu finds persons', async ({ page }, info) => {
    test.skip(info.project.name === 'phone', 'a phone opens the menu from its sheet');
    await signIn(page);
    // The page listens to the keys once it is drawn.
    await expect(page.getByRole('heading', { level: 1, name: 'Overview' })).toBeVisible();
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
