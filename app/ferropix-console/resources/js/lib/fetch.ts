// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { csrfToken } from '@/lib/session';

/** Why a JSON post did not give its document: the status the console answered, and its word for why. */
export class Refused extends Error {
    constructor(
        readonly status: number,
        readonly refusal?: string,
    ) {
        super(`the console answered ${status}`);
    }
}

/**
 * Posts `fields` to `url` and reads the JSON answer. What comes back lives only in the caller's
 * state: it never enters page props, the history or a cache.
 */
export async function postJson<T>(url: string, fields: Readonly<Record<string, string>>): Promise<T> {
    const answer = await fetch(url, {
        method: 'POST',
        credentials: 'same-origin',
        cache: 'no-store',
        headers: {
            Accept: 'application/json',
            'Content-Type': 'application/x-www-form-urlencoded',
            'X-CSRF-TOKEN': csrfToken(),
        },
        body: new URLSearchParams(fields),
    });
    if (!answer.ok) {
        const body = (await answer.json().catch(() => null)) as { refusal?: string } | null;
        throw new Refused(answer.status, body?.refusal);
    }
    return (await answer.json()) as T;
}
