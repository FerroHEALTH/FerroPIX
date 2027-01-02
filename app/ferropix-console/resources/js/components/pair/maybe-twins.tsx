// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    Alert,
    AlertDescription,
    AlertTitle,
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow,
    useFormat,
} from '@ferrohealth/ui';
import { TriangleAlertIcon } from 'lucide-react';

import { useConsoleMessages } from '@/lang';
import { masked } from '@/lib/words';
import type { Birth, Pair, PairRecord } from '@/types/pair';

/** The reasons a pair waits because its records may be of two children of one birth. */
const reasons: readonly string[] = ['birth_order', 'birth_order_unsaid', 'gender_unread', 'unnamed', 'two_numbers'];

/** Why the two records may be of twins, who can agree on every field, and what tells them apart. */
export function MaybeTwins({ pair }: Readonly<{ pair: Pair }>) {
    const t = useConsoleMessages();
    const p = t.pair;
    const format = useFormat();
    const found = (pair.evidence.conflicts ?? []).filter((conflict) => reasons.includes(conflict));
    if (found.length === 0) {
        return null;
    }
    const birth = (stated: Birth) => (typeof stated === 'string' ? p.births[stated] : format.number(stated.order));
    const rows: [string, (record: PairRecord) => string][] = [
        [p.birth, (record) => birth(record.birth)],
        [p.began, (record) => format.moment(record.began_at)],
        [
            p.numbers,
            (record) => record.identifiers.map(({ domain, last }) => `${domain.name} ${masked(last)}`).join(', '),
        ],
    ];
    return (
        <>
            <Alert variant="destructive">
                <TriangleAlertIcon aria-hidden="true" />
                <AlertTitle>{p.twinsTitle}</AlertTitle>
                <AlertDescription>
                    <p>{`${found.map((conflict) => t.evidence[conflict] ?? conflict).join('. ')}.`}</p>
                    <p>{p.twins}</p>
                    {pair.another_child && !pair.another_child.died ? <p>{p.anotherChild}</p> : null}
                </AlertDescription>
            </Alert>
            <Table>
                <TableHeader>
                    <TableRow>
                        <TableHead>{p.field}</TableHead>
                        <TableHead>{pair.a.domain.name}</TableHead>
                        <TableHead>{pair.b.domain.name}</TableHead>
                    </TableRow>
                </TableHeader>
                <TableBody>
                    {rows.map(([label, shown]) => (
                        <TableRow key={label}>
                            <TableCell oneLine className="font-medium">
                                {label}
                            </TableCell>
                            <TableCell className="min-w-22">{shown(pair.a)}</TableCell>
                            <TableCell className="min-w-22">{shown(pair.b)}</TableCell>
                        </TableRow>
                    ))}
                </TableBody>
            </Table>
        </>
    );
}
