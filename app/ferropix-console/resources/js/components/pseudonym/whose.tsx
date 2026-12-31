// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { ChoiceField } from '@ferrohealth/ui';

import { useConsoleMessages } from '@/lang';
import type { Whose } from '@/types/pseudonym';

/**
 * Whose a pseudonym is that was made while two patients were one person, each choice with what it does to the
 * results filed under it: `staying` keeps the page's person and `leaving` gets their own.
 */
export function WhoseField({
    staying,
    leaving,
    value,
    onChange,
}: Readonly<{ staying: string; leaving: string; value: Whose | ''; onChange: (value: Whose) => void }>) {
    const w = useConsoleMessages().whose;
    return (
        <div className="grid gap-2 pb-4">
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
        </div>
    );
}
