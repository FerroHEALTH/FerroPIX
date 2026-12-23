// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { usePage } from '@inertiajs/react';
import { useEffect } from 'react';

import { useConsoleMessages } from '@/lang';

/**
 * The sentence on `field` after a refused form, or nothing when the last answer refused nothing there.
 * A refusal takes the person to the first refused field, which can be off the screen at the save button.
 */
export function useRefusal(): (field: string) => string | undefined {
    const words = useConsoleMessages().refusal as Readonly<Record<string, string>>;
    const { errors } = usePage().props;
    useEffect(() => {
        if (Object.keys(errors).length > 0) {
            document.querySelector<HTMLElement>('[aria-invalid="true"]')?.focus();
        }
    }, [errors]);
    return (field) => {
        const word = errors[field];
        return word === undefined ? undefined : (words[word] ?? words.unread);
    };
}
