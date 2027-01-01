// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Alert, AlertDescription, AlertTitle, StatusBadge, useFormat } from '@ferrohealth/ui';
import { TriangleAlertIcon } from 'lucide-react';

import { useConsoleMessages } from '@/lang';
import type { Death, Question } from '@/types/question';

type Props = Readonly<{ death?: Death | null }>;

/** That what waits reports a death, with the day it states, in the words of the page's language. */
export function useReported(): (death: Death) => string {
    const q = useConsoleMessages().questions;
    const format = useFormat();
    return (death) => (death.date ? q.death(format.date(death.date)) : q.deathUndated);
}

/** What the answer `as` stores of the death that waits, as the server says; nothing when none does. */
export function useStored(question: Question): (as: 'one' | 'another') => string | undefined {
    const q = useConsoleMessages().questions;
    const format = useFormat();
    const { death, stores } = question;
    return (as) => {
        if (!death || !stores) return undefined;
        const stored = stores[as];
        if (stored) return stored.date ? q.deathStored(format.date(stored.date)) : q.deathStoredUndated;
        return death.date ? q.deathLost(format.date(death.date)) : q.deathLostUndated;
    };
}

/** A death that waits, in a row of the list. */
export function DeathBadge({ death }: Props) {
    const reported = useReported();
    return death ? <StatusBadge tone="bad">{reported(death)}</StatusBadge> : null;
}

/** That a message says that a patient lives whom the index has as dead, in a row of the list. */
export function LivesBadge({ lives }: Readonly<{ lives: boolean }>) {
    const q = useConsoleMessages().questions;
    return lives ? <StatusBadge tone="warn">{q.livesAsked}</StatusBadge> : null;
}

/** The same above both persons, with what holds until the answer. */
export function LivesAlert({ lives }: Readonly<{ lives: boolean }>) {
    const q = useConsoleMessages().questions;
    return lives ? (
        <Alert>
            <TriangleAlertIcon aria-hidden="true" />
            <AlertTitle>{q.livesAsked}</AlertTitle>
            <AlertDescription>{q.livesUntil}</AlertDescription>
        </Alert>
    ) : null;
}

/** Whether one message that waits reports a death and another says that the patient lives. */
function contradicts(question: Question): boolean {
    const says = (kind: 'death' | 'lives') => question.messages.some((message) => message.kinds.includes(kind));
    return says('death') && says('lives');
}

/** A death that waits, above the persons, with another message that says that the patient lives. */
export function DeathAlert({ question }: Readonly<{ question: Question }>) {
    const q = useConsoleMessages().questions;
    const { death } = question;
    const reported = useReported();
    return death ? (
        <Alert variant="destructive">
            <TriangleAlertIcon aria-hidden="true" />
            <AlertTitle>{reported(death)}</AlertTitle>
            <AlertDescription>
                <p>{q.deathText}</p>
                {contradicts(question) ? <p>{q.deathDenied}</p> : null}
            </AlertDescription>
        </Alert>
    ) : null;
}
