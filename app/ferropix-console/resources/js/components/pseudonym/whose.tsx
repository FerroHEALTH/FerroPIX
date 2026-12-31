// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { useConsoleMessages } from '@/lang';

/** Says that whose the results are was not chosen, or that the reason is empty. */
export function Missing() {
    return (
        <p role="alert" className="text-sm text-destructive">
            {useConsoleMessages().whose.choose}
        </p>
    );
}

/** The page that asks the questions `ids` alone, which an act has just left; `null` when it left none. */
export function questionsLeft(ids: readonly string[]): string | null {
    return ids.length > 0 ? `/questions?asked=${ids.join(',')}` : null;
}
