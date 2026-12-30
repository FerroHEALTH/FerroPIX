// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { StatusBadge, Table, TableBody, TableCell, TableHead, TableHeader, TableRow, useFormat } from '@ferrohealth/ui';

import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import type { Demographics, Name } from '@/types/person';

/** A name as it is read: the given names, then the family name. */
function nameOf(name?: Name): string | undefined {
    const parts = [...(name?.given ?? []), name?.family].filter(Boolean);
    return parts.length > 0 ? parts.join(' ') : undefined;
}

/** What `demographics` states, field by field, in the words of the page's language. */
function useStated(): (demographics?: Demographics) => Record<Field, string | undefined> {
    const t = useConsoleMessages();
    const format = useFormat();
    return (demographics) => {
        const address = demographics?.addresses?.[0];
        const lines = [...(address?.lines ?? []), address?.postal_code, address?.city, address?.country];
        const contact = demographics?.telecom?.map((point) => point.value).join(', ');
        return {
            name: nameOf(demographics?.names?.[0]),
            birthDate: demographics?.birth_date ? format.date(demographics.birth_date) : undefined,
            sex: demographics?.gender ? sexWord(t, demographics.gender) : undefined,
            address: lines.filter(Boolean).join(', ') || undefined,
            contact: contact || undefined,
        };
    };
}

type Field = 'name' | 'birthDate' | 'sex' | 'address' | 'contact';

const fields: readonly Field[] = ['name', 'birthDate', 'sex', 'address', 'contact'];

/** Two persons side by side, with whether each field differs; a field neither states is left out. */
export function PersonsTable({
    left,
    right,
    titles,
}: Readonly<{ left: Demographics; right?: Demographics; titles: readonly [string, string] }>) {
    const q = useConsoleMessages().questions;
    const stated = useStated();
    const [one, other] = [stated(left), stated(right)];
    const shown = (value?: string) => value ?? <span className="text-muted-foreground">{q.notStated}</span>;
    return (
        <Table>
            <TableHeader>
                <TableRow>
                    <TableHead>{q.field}</TableHead>
                    <TableHead>{titles[0]}</TableHead>
                    <TableHead>{titles[1]}</TableHead>
                </TableRow>
            </TableHeader>
            <TableBody>
                {fields
                    .filter((field) => one[field] ?? other[field])
                    .map((field) => {
                        const both = one[field] !== undefined && other[field] !== undefined;
                        const same = one[field] === other[field];
                        return (
                            <TableRow key={field}>
                                <TableCell className="font-medium">
                                    <span className="flex flex-col items-start gap-1">
                                        {q[field]}
                                        {both ? (
                                            <StatusBadge tone={same ? 'ok' : 'bad'}>
                                                {same ? q.same : q.differs}
                                            </StatusBadge>
                                        ) : null}
                                    </span>
                                </TableCell>
                                <TableCell>{shown(one[field])}</TableCell>
                                <TableCell>{shown(other[field])}</TableCell>
                            </TableRow>
                        );
                    })}
            </TableBody>
        </Table>
    );
}
