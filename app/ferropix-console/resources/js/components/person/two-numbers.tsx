// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Alert, AlertDescription, AlertTitle, AppLink } from '@ferrohealth/ui';
import { TriangleAlertIcon } from 'lucide-react';

import { useConsoleMessages } from '@/lang';
import { masked } from '@/lib/words';
import type { NumberConflict } from '@/types/person';

/**
 * The different numbers one person holds where a person has one, each by its last characters with the sources
 * that state it, and the two ways to repair it: undo the merge that joined them, or have a source correct its
 * number. `merged` says whether a merge into the person stands.
 */
export function TwoNumbersAlert({
    conflicts,
    merged,
    historyHref,
    recordsHref,
}: Readonly<{ conflicts: readonly NumberConflict[]; merged: boolean; historyHref: string; recordsHref: string }>) {
    const messages = useConsoleMessages();
    const p = messages.person.twoNumbers;
    if (conflicts.length === 0) {
        return null;
    }
    return (
        <Alert variant="destructive">
            <TriangleAlertIcon aria-hidden="true" />
            <AlertTitle>{p.title}</AlertTitle>
            <AlertDescription className="flex flex-col gap-2">
                {conflicts.map(({ domain, numbers }) => (
                    <div key={domain.system}>
                        <div>{domain.name}</div>
                        <ul className="list-disc pl-5">
                            {numbers.map(({ last, stated_by }) => {
                                const sources = stated_by.map((source) => source.name).join(', ');
                                return <li key={`${last} ${sources}`}>{p.stated(masked(last), sources)}</li>;
                            })}
                        </ul>
                        {new Set(numbers.map(({ last }) => last)).size < numbers.length ? (
                            <div>{messages.conflict.alike}</div>
                        ) : null}
                    </div>
                ))}
                <div>
                    {p.why} {merged ? `${p.undo} ` : null}
                    {p.correct}
                </div>
                <div className="flex flex-wrap gap-x-4 gap-y-1">
                    <AppLink href={historyHref} className="underline">
                        {p.history}
                    </AppLink>
                    <AppLink href={recordsHref} className="underline">
                        {p.records}
                    </AppLink>
                </div>
            </AlertDescription>
        </Alert>
    );
}
