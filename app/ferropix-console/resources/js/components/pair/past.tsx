// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { Alert, AlertDescription, AlertTitle, StatusBadge, useFormat } from '@ferrohealth/ui';
import { TriangleAlertIcon } from 'lucide-react';

import { useReported } from '@/components/question/death';
import { useConsoleMessages } from '@/lang';
import type { FormerName, Pair, PairRecord, PairRow } from '@/types/pair';

/** The leading name `record` states now, as a list writes it. */
function useName(): (record: PairRecord) => string {
    const t = useConsoleMessages();
    return ({ demographics }) => {
        const name = demographics.names?.[0];
        return [...(name?.given ?? []), name?.family].filter(Boolean).join(' ') || t.queue.unnamed;
    };
}

/** The names a record had before, each on a line that wraps, with the days its source stated it. */
export function NamesBefore({ names }: Readonly<{ names?: readonly FormerName[] }>) {
    const p = useConsoleMessages().pair;
    const format = useFormat();
    return names?.map((one) => {
        const [first, last] = [format.date(one.first), format.date(one.last)];
        return (
            <p key={one.name} className="text-sm wrap-anywhere whitespace-normal">
                {p.before(one.name, first === last ? first : p.days(first, last))}
            </p>
        );
    });
}

/** Each record of the pair that had another name before, under the name it has now. */
export function RecordsBefore({ pair }: Readonly<{ pair: Pair }>) {
    const p = useConsoleMessages().pair;
    const nameOf = useName();
    const renamed = [pair.a, pair.b].filter((record) => record.before?.length);
    return renamed.length === 0 ? null : (
        <section className="flex flex-col gap-2 rounded-lg border p-4" aria-label={p.namesBefore}>
            {renamed.map((record) => (
                <div key={record.id}>
                    <p className="text-sm font-medium wrap-anywhere">{`${nameOf(record)} · ${record.domain.name}`}</p>
                    <NamesBefore names={record.before} />
                </div>
            ))}
        </section>
    );
}

/** That a patient of the pair died, or a child it may be about, before anything else. */
export function PairDeaths({ pair }: Readonly<{ pair: Pair }>) {
    const p = useConsoleMessages().pair;
    const nameOf = useName();
    const reported = useReported();
    return (
        <>
            {[pair.a, pair.b].map((record) =>
                record.death ? (
                    <Alert key={record.id} variant="destructive">
                        <TriangleAlertIcon aria-hidden="true" />
                        <AlertTitle>{reported(record.death)}</AlertTitle>
                        <AlertDescription className="wrap-anywhere">
                            {`${nameOf(record)} · ${record.domain.name}`}
                        </AlertDescription>
                    </Alert>
                ) : null,
            )}
            {pair.another_child?.died ? (
                <Alert variant="destructive">
                    <TriangleAlertIcon aria-hidden="true" />
                    <AlertTitle>{p.anotherDiedTitle}</AlertTitle>
                    <AlertDescription>{p.anotherDied}</AlertDescription>
                </Alert>
            ) : null}
        </>
    );
}

/** That a patient of the pair died, in a row of a list, with the source that says so. */
export function RowDeaths({ row }: Readonly<{ row: PairRow }>) {
    const reported = useReported();
    return [row.a, row.b].map((side) =>
        side.death ? (
            <StatusBadge key={side.domain.id} tone="bad" className="h-auto max-w-full whitespace-normal">
                {`${side.domain.name}: ${reported(side.death)}`}
            </StatusBadge>
        ) : null,
    );
}
