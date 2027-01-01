// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { StatusBadge, Table, TableBody, TableCell, TableHead, TableHeader, TableRow, useFormat } from '@ferrohealth/ui';

import { useConsoleMessages } from '@/lang';
import { masked, sexWord } from '@/lib/words';
import type { Demographics, Name } from '@/types/person';
import type { Death, NumberPair } from '@/types/question';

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
            name: (demographics?.names ?? []).map(nameOf).filter(Boolean).join(', ') || undefined,
            birthDate: demographics?.birth_date ? format.date(demographics.birth_date) : undefined,
            sex: demographics?.gender ? sexWord(t, demographics.gender) : undefined,
            address: lines.filter(Boolean).join(', ') || undefined,
            contact: contact || undefined,
        };
    };
}

type Field = 'name' | 'birthDate' | 'sex' | 'address' | 'contact';

const fields: readonly Field[] = ['name', 'birthDate', 'sex', 'address', 'contact'];

/** One row: what each of the two has, and whether that is the same where it cannot be read off. */
type Row = { id: string; title: string; one?: string; other?: string; same?: boolean };

/** Two persons side by side, with whether each field differs; a field neither states is left out. */
export function PersonsTable({
    left,
    right,
    deaths,
    lives = false,
    numbers,
    titles,
}: Readonly<{
    left: Demographics;
    right?: Demographics;
    deaths: readonly [Death | undefined, Death | undefined];
    /** Whether the other one is said to live, which then comes first. */
    lives?: boolean;
    numbers: readonly NumberPair[];
    titles: readonly [string, string];
}>) {
    const q = useConsoleMessages().questions;
    const format = useFormat();
    const stated = useStated();
    const [one, other] = [stated(left), stated(right)];
    const died = (death?: Death) => death && (death.date ? format.date(death.date) : q.noDate);
    const digits = (values: readonly string[]) => values.map((value) => masked(value)).join(', ') || undefined;
    const person = fields.map((field) => ({ id: field, title: q[field], one: one[field], other: other[field] }));
    const death = { id: 'death', title: q.kinds.death, one: died(deaths[0]), other: lives ? q.lives : died(deaths[1]) };
    const rows: Row[] = [
        ...(lives ? [death, ...person] : [...person, death]),
        ...numbers.map((pair) => ({
            id: pair.domain.id,
            title: pair.domain.name,
            one: digits(pair.first),
            other: digits(pair.second),
            same: pair.same,
        })),
    ];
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
                {rows
                    .filter((row) => row.one ?? row.other)
                    .map((row) => {
                        const both = row.one !== undefined && row.other !== undefined;
                        // A mask can be the same for two numbers, so the server says whether they are.
                        const same = row.same ?? row.one === row.other;
                        return (
                            <TableRow key={row.id}>
                                <TableCell className="font-medium">
                                    <span className="flex flex-col items-start gap-1">
                                        {/* A word longer than the column widens it and does not break. */}
                                        <span className="wrap-normal">{row.title}</span>
                                        {both ? (
                                            <StatusBadge tone={same ? 'ok' : 'bad'}>
                                                {same ? q.same : q.differs}
                                            </StatusBadge>
                                        ) : null}
                                    </span>
                                </TableCell>
                                <TableCell>{shown(row.one)}</TableCell>
                                <TableCell>{shown(row.other)}</TableCell>
                            </TableRow>
                        );
                    })}
            </TableBody>
        </Table>
    );
}
