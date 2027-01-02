// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Alert, AlertDescription, AlertTitle, useFormat } from '@ferrohealth/ui';
import { InfoIcon, TriangleAlertIcon } from 'lucide-react';

import { ConflictAlert } from '@/components/identifier-conflict';
import { MaybeTwins } from '@/components/pair/maybe-twins';
import { PairDeaths, RecordsBefore } from '@/components/pair/past';
import { useConsoleMessages } from '@/lang';
import type { Pair } from '@/types/pair';

/**
 * What a steward has to know of a pair before its fields: what bars a link, first, and what changed, or that it
 * closed by itself.
 */
export function PairNotices({ pair }: Readonly<{ pair: Pair }>) {
    const p = useConsoleMessages().pair;
    const format = useFormat();
    if (pair.status === 'withdrawn') {
        return (
            <>
                <PairDeaths pair={pair} />
                <Alert>
                    <InfoIcon aria-hidden="true" />
                    <AlertTitle>{p.withdrawnTitle(pair.decided_at ? format.moment(pair.decided_at) : '')}</AlertTitle>
                    <AlertDescription>{p.withdrawn}</AlertDescription>
                </Alert>
            </>
        );
    }
    return (
        <>
            <PairDeaths pair={pair} />
            <ConflictAlert conflicts={pair.link.conflicts} />
            <MaybeTwins pair={pair} />
            <RecordsBefore pair={pair} />
            {pair.gone ? (
                <Alert variant="destructive">
                    <TriangleAlertIcon aria-hidden="true" />
                    <AlertTitle>{p.goneTitle}</AlertTitle>
                    <AlertDescription>{p.gone}</AlertDescription>
                </Alert>
            ) : null}
            {pair.changed ? (
                <Alert>
                    <InfoIcon aria-hidden="true" />
                    <AlertTitle>{p.changedTitle}</AlertTitle>
                    <AlertDescription>{p.changed}</AlertDescription>
                </Alert>
            ) : null}
            {pair.status === 'deferred' && pair.deferred_until ? (
                <p className="text-sm text-muted-foreground">
                    {p.deferredUntil(pair.decided_by ?? '', format.date(pair.deferred_until))}
                    {pair.reason ? ` ${pair.reason}` : null}
                </p>
            ) : null}
        </>
    );
}
