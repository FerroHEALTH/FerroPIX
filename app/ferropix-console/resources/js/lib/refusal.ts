// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { usePage } from '@inertiajs/react';

import { useConsoleMessages } from '@/lang';

/** The sentence on `field` after a refused form, or nothing when the last answer refused nothing there. */
export function useRefusal(): (field: string) => string | undefined {
    const words = useConsoleMessages().refusal as Readonly<Record<string, string>>;
    const { errors } = usePage().props;
    return (field) => {
        const word = errors[field];
        return word === undefined ? undefined : (words[word] ?? words.unread);
    };
}
