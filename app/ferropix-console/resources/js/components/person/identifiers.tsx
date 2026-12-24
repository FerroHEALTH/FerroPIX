// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    MaskedIdentifier,
    StatusBadge,
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow,
    useFormat,
} from '@ferrohealth/ui';

import { useTitle } from '@/components/person/history';
import type { Handle } from '@/components/person/reveal';
import { useConsoleMessages } from '@/lang';
import { masked } from '@/lib/words';
import type { IdentifierRow, Person, RecordState } from '@/types/person';

const tones = { active: 'ok', subsumed: 'neutral', removed: 'bad' } as const;

/** Where a record stands: with its source, and whether its domain still answers. */
export function RecordStatus({ state, retired }: Readonly<{ state: RecordState; retired: boolean }>) {
    const p = useConsoleMessages().person;
    return (
        <span className="flex flex-wrap items-center gap-1">
            <StatusBadge tone={tones[state]}>{p.states[state]}</StatusBadge>
            {retired ? <StatusBadge tone="warn">{p.retired}</StatusBadge> : null}
        </span>
    );
}

/** The handle a reveal of `row` names. */
function handleOf(row: IdentifierRow): Handle {
    return 'record' in row.handle
        ? { kind: 'record', id: row.handle.record }
        : { kind: 'carried', id: row.handle.carried };
}

/** The person's identifiers, its pseudonyms and its latest changes. */
export function Identifiers({
    person,
    reveal,
    historyHref,
    seconds,
}: Readonly<{
    person: Person;
    seconds: number;
    reveal: (handle: Handle) => () => Promise<string | null>;
    historyHref: string;
}>) {
    const t = useConsoleMessages();
    const p = t.person;
    const format = useFormat();
    const title = useTitle();
    return (
        <div className="flex flex-col gap-6">
            <Table>
                <TableHeader>
                    <TableRow>
                        <TableHead>{p.domain}</TableHead>
                        <TableHead>{p.identifier}</TableHead>
                        <TableHead>{p.state}</TableHead>
                        <TableHead className="hidden md:table-cell">{p.lastFed}</TableHead>
                        <TableHead className="hidden md:table-cell">{p.linkedBy}</TableHead>
                    </TableRow>
                </TableHeader>
                <TableBody>
                    {person.identifiers.map((row) => {
                        const handle = handleOf(row);
                        return (
                            <TableRow key={`${handle.kind}-${handle.id}`}>
                                <TableCell>{row.domain.name}</TableCell>
                                <TableCell>
                                    {row.retired ? (
                                        <span className="font-mono">{masked(row.last)}</span>
                                    ) : (
                                        <MaskedIdentifier
                                            last={row.last}
                                            label={p.identifierOf(row.domain.name)}
                                            reveal={reveal(handle)}
                                            seconds={seconds}
                                        />
                                    )}
                                </TableCell>
                                <TableCell oneLine>
                                    <RecordStatus state={row.state} retired={row.retired} />
                                </TableCell>
                                <TableCell oneLine className="hidden md:table-cell">
                                    {row.last_fed ? format.moment(row.last_fed) : p.never}
                                </TableCell>
                                <TableCell className="hidden md:table-cell">
                                    {row.link
                                        ? t.history.links[row.link.kind]
                                        : handle.kind === 'carried'
                                          ? p.carried
                                          : p.none}
                                </TableCell>
                            </TableRow>
                        );
                    })}
                </TableBody>
            </Table>
            <section className="flex flex-col gap-2">
                <h2 className="text-base font-semibold">{p.pseudonyms}</h2>
                <Table>
                    <TableHeader>
                        <TableRow>
                            <TableHead>{p.namespace}</TableHead>
                            <TableHead>{p.pseudonym}</TableHead>
                        </TableRow>
                    </TableHeader>
                    <TableBody>
                        {person.pseudonyms.map((row) => (
                            <TableRow key={row.domain}>
                                <TableCell>{row.name}</TableCell>
                                <TableCell>
                                    {row.last ? (
                                        <MaskedIdentifier
                                            last={row.last}
                                            label={p.pseudonymOf(row.name)}
                                            reveal={reveal({ kind: 'pseudonym', id: row.domain })}
                                            seconds={seconds}
                                        />
                                    ) : (
                                        <span className="text-muted-foreground">{p.noneYet}</span>
                                    )}
                                </TableCell>
                            </TableRow>
                        ))}
                    </TableBody>
                </Table>
            </section>
            <section className="flex flex-col gap-2">
                <div className="flex items-center gap-2">
                    <h2 className="mr-auto text-base font-semibold">{p.latest}</h2>
                    <AppLink href={historyHref} className="text-sm underline">
                        {p.fullHistory}
                    </AppLink>
                </div>
                <ol className="flex flex-col gap-1 text-sm">
                    {person.history.slice(0, 5).map((entry, index) => (
                        <li key={`${entry.at}-${index}`} className="flex gap-4">
                            <time dateTime={entry.at} className="shrink-0 whitespace-nowrap text-muted-foreground">
                                {format.moment(entry.at)}
                            </time>
                            <span>{title(entry, person.id)}</span>
                        </li>
                    ))}
                </ol>
            </section>
        </div>
    );
}
