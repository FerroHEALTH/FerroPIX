// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Alert, AlertDescription, AlertTitle } from '@ferrohealth/ui';
import { TriangleAlertIcon } from 'lucide-react';

import { useConsoleMessages } from '@/lang';
import { masked } from '@/lib/words';
import type { IdentifierConflict } from '@/types/person';

/**
 * Two persons that hold different numbers where a person has one, each number by its last characters,
 * and why the server makes them no one person. The server compared the numbers themselves, so two that
 * end alike are said to differ.
 */
export function ConflictAlert({ conflicts }: Readonly<{ conflicts: readonly IdentifierConflict[] }>) {
    const c = useConsoleMessages().conflict;
    if (conflicts.length === 0) {
        return null;
    }
    const listed = (numbers: readonly string[]) => numbers.map(masked).join(', ');
    return (
        <Alert variant="destructive">
            <TriangleAlertIcon aria-hidden="true" />
            <AlertTitle>{c.title}</AlertTitle>
            <AlertDescription>
                <ul>
                    {conflicts.map((conflict) => {
                        const [first, second] = [listed(conflict.first), listed(conflict.second)];
                        return (
                            <li key={conflict.domain.system}>
                                {c.numbers(conflict.domain.name, first, second)}
                                {first === second ? ` ${c.alike}` : null}
                            </li>
                        );
                    })}
                </ul>
                <p>{c.why}</p>
            </AlertDescription>
        </Alert>
    );
}
