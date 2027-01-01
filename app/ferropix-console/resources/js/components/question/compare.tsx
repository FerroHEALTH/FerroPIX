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

/** The names `demographics` states, as they are read. */
export function namesOf(demographics?: Demographics): string | undefined {
    return (demographics?.names ?? []).map(nameOf).filter(Boolean).join(', ') || undefined;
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
            name: namesOf(demographics),
            birthDate: demographics?.birth_date ? format.date(demographics.birth_date) : undefined,
            sex: demographics?.gender ? sexWord(t, demographics.gender) : undefined,
            address: lines.filter(Boolean).join(', ') || undefined,
            contact: contact || undefined,
        };
    };
}

type Field = 'name' | 'birthDate' | 'sex' | 'address' | 'contact';

const fields: readonly Field[] = ['name', 'birthDate', 'sex', 'address', 'contact'];

/** One person of the table: the patient held, or what one message says by itself. */
export type Side = Readonly<{
    id: string;
    title: string;
    demographics?: Demographics;
    death?: Death;
    /** Whether it says that the patient lives. */
    lives?: boolean;
}>;

type Props = Readonly<{ first: Side; others: readonly Side[]; numbers: readonly NumberPair[] }>;

/** One row: what the first has, and what each of the others has. */
type Row = { id: string; title: string; one?: string; others: (string | undefined)[] };

/** The name of a row, with whether both sides agree where both state something. */
function FieldCell({ title, same }: Readonly<{ title: string; same?: boolean }>) {
    const q = useConsoleMessages().questions;
    return (
        <TableCell className="font-medium">
            <span className="flex flex-col items-start gap-1">
                {/* A word longer than the column widens it and does not break. */}
                <span className="wrap-normal">{title}</span>
                {same === undefined ? null : (
                    <StatusBadge tone={same ? 'ok' : 'bad'}>{same ? q.same : q.differs}</StatusBadge>
                )}
            </span>
        </TableCell>
    );
}

/** The patient held beside each of the others, with whether a field differs; one nobody states is left out. */
export function PersonsTable({ first, others, numbers }: Props) {
    const q = useConsoleMessages().questions;
    const format = useFormat();
    const stated = useStated();
    const dated = (death?: Death) => death && (death.date ? format.date(death.date) : q.noDate);
    const word = (side: Side) => (side.lives ? q.lives : dated(side.death));
    const digits = (values: readonly string[]) => values.map((value) => masked(value)).join(', ') || undefined;
    const one = stated(first.demographics);
    const said = others.map((side) => stated(side.demographics));
    const person: Row[] = fields.map((field) => ({
        id: field,
        title: q[field],
        one: one[field],
        others: said.map((other) => other[field]),
    }));
    const death: Row = { id: 'death', title: q.kinds.death, one: word(first), others: others.map(word) };
    // A death comes first, and so does that a patient lives whom the index has as dead.
    const urgent = others.some((side) => side.death ?? side.lives);
    const rows = urgent ? [death, ...person] : [...person, death];
    // Beside several messages a name keeps its words whole, and the table scrolls.
    const width = others.length > 1 ? 'min-w-36' : undefined;
    const shown = (value?: string) => value ?? <span className="text-muted-foreground">{q.notStated}</span>;
    return (
        <Table>
            <TableHeader>
                <TableRow>
                    <TableHead>{q.field}</TableHead>
                    <TableHead className={width}>{first.title}</TableHead>
                    {others.map((side) => (
                        <TableHead key={side.id} className={width}>
                            {side.title}
                        </TableHead>
                    ))}
                </TableRow>
            </TableHeader>
            <TableBody>
                {rows
                    .filter((row) => row.one ?? row.others.find(Boolean))
                    .map((row) => {
                        const told = row.others.filter((value) => value !== undefined);
                        const same = told.every((value) => value === row.one);
                        return (
                            <TableRow key={row.id}>
                                <FieldCell
                                    title={row.title}
                                    same={row.one !== undefined && told.length > 0 ? same : undefined}
                                />
                                <TableCell>{shown(row.one)}</TableCell>
                                {others.map((side, place) => (
                                    <TableCell key={side.id}>{shown(row.others[place])}</TableCell>
                                ))}
                            </TableRow>
                        );
                    })}
                {numbers.map((pair) => (
                    <TableRow key={pair.domain.id}>
                        {/* A mask can be the same for two numbers, so the server says whether they are. */}
                        <FieldCell title={pair.domain.name} same={pair.same} />
                        <TableCell>{shown(digits(pair.first))}</TableCell>
                        <TableCell colSpan={others.length}>{shown(digits(pair.second))}</TableCell>
                    </TableRow>
                ))}
            </TableBody>
        </Table>
    );
}
