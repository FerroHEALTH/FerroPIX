// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Alert, AlertDescription, AlertTitle, StatusBadge, useFormat } from '@ferrohealth/ui';
import { TriangleAlertIcon } from 'lucide-react';

import { useConsoleMessages } from '@/lang';
import type { Death } from '@/types/question';

type Props = Readonly<{ death?: Death | null }>;

/** That what waits reports a death, with the day it states, in the words of the page's language. */
function useReported(): (death: Death) => string {
    const q = useConsoleMessages().questions;
    const format = useFormat();
    return (death) => (death.date ? q.death(format.date(death.date)) : q.deathUndated);
}

/** A death that waits, in a row of the list. */
export function DeathBadge({ death }: Props) {
    const reported = useReported();
    return death ? <StatusBadge tone="bad">{reported(death)}</StatusBadge> : null;
}

/** A death that waits, above both persons. */
export function DeathAlert({ death }: Props) {
    const q = useConsoleMessages().questions;
    const reported = useReported();
    return death ? (
        <Alert variant="destructive">
            <TriangleAlertIcon aria-hidden="true" />
            <AlertTitle>{reported(death)}</AlertTitle>
            <AlertDescription>{q.deathText}</AlertDescription>
        </Alert>
    ) : null;
}
