// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Alert, AlertDescription, AlertTitle } from '@ferrohealth/ui';
import { TriangleAlertIcon } from 'lucide-react';

import { useConsoleMessages } from '@/lang';
import type { Joins } from '@/types/question';

/** Whom "one patient" can join, in the words of the page's language. */
export function useJoins(): (joins: Joins) => string {
    const q = useConsoleMessages().questions;
    return (joins) => {
        const text = q.joinsText(joins.records, joins.sources.join(', '));
        return joins.pseudonyms ? `${text} ${q.joinsPseudonyms}` : text;
    };
}

/** Whom "one patient" can join, above both persons. */
export function JoinsAlert({ joins }: Readonly<{ joins?: Joins }>) {
    const q = useConsoleMessages().questions;
    const said = useJoins();
    return joins ? (
        <Alert>
            <TriangleAlertIcon aria-hidden="true" />
            <AlertTitle>{q.joinsTitle}</AlertTitle>
            <AlertDescription>{said(joins)}</AlertDescription>
        </Alert>
    ) : null;
}
