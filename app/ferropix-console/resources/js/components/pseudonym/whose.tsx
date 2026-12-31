// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { ChoiceField } from '@ferrohealth/ui';
import { useEffect, useRef } from 'react';

import { useConsoleMessages } from '@/lang';
import type { Whose } from '@/types/pseudonym';

/** Says that whose the results are was not chosen, or that the reason is empty. */
export function Missing() {
    return (
        <p role="alert" className="text-sm text-destructive">
            {useConsoleMessages().whose.choose}
        </p>
    );
}

/**
 * Whose a pseudonym is that was made while two patients were one person, each choice with what it does to the
 * results filed under it: `staying` keeps the page's person and `leaving` gets their own. It comes into view when the server asks, since a long dialog
 * would hide it under its edge. `missing` says that the choice was left out.
 */
export function WhoseField({
    staying,
    leaving,
    value,
    missing,
    onChange,
}: Readonly<{
    staying: string;
    leaving: string;
    value: Whose | '';
    missing: boolean;
    onChange: (value: Whose) => void;
}>) {
    const w = useConsoleMessages().whose;
    const field = useRef<HTMLDivElement>(null);
    useEffect(() => field.current?.scrollIntoView({ block: 'start' }), []);
    return (
        <div ref={field} className="grid gap-2 pb-4">
            <p>{w.filed}</p>
            <ChoiceField
                legend={w.question}
                name="pseudonyms"
                value={value}
                onChange={(next) => onChange(next as Whose)}
                choices={[
                    { value: 'this-patient', title: staying, description: w.theirs },
                    { value: 'other-patient', title: leaving, description: w.theirs },
                    { value: 'unknown', title: w.unknown, description: w.unknownLine },
                ]}
            />
            {missing ? <Missing /> : null}
        </div>
    );
}
