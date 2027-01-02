// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    DefinitionList,
    PersonSummary,
    StatusBadge,
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow,
    buttonVariants,
    useFormat,
} from '@ferrohealth/ui';
import { handleKey, personIdPrefix } from '@/lib/person';

import { DeathBadge } from '@/components/question/death';
import { useConsoleMessages } from '@/lang';
import { masked, sexWord } from '@/lib/words';
import type { OtherPair, Pair, PairRecord, PersonIdentifier } from '@/types/pair';

import { shortId } from './decide';
import { NamesBefore } from './past';

/** One record's person: its id, its records and every identifier it holds. */
function PersonCard({ record }: Readonly<{ record: PairRecord }>) {
    const p = useConsoleMessages().pair;
    const format = useFormat();
    return (
        <section className="flex flex-col gap-2 rounded-lg border p-4" aria-labelledby={`person-${record.id}`}>
            <div className="flex flex-wrap items-center gap-2">
                <h2 id={`person-${record.id}`} className="mr-auto text-base font-semibold">
                    {p.person(record.domain.name)}
                </h2>
                <AppLink
                    href={`/persons/${record.person}`}
                    className={buttonVariants({ variant: 'outline', size: 'sm' })}
                >
                    {p.openPerson}
                </AppLink>
            </div>
            <p className="text-sm text-muted-foreground">
                <span className="font-mono">{record.person}</span> · {p.records(format.number(record.records))}
            </p>
            <Table>
                <TableHeader>
                    <TableRow>
                        <TableHead>{p.domain}</TableHead>
                        <TableHead>{p.identifier}</TableHead>
                        <TableHead className="hidden sm:table-cell">{p.lastFed}</TableHead>
                    </TableRow>
                </TableHeader>
                <TableBody>
                    {record.identifiers.map((identifier) => (
                        <TableRow key={handleKey(identifier.handle)}>
                            <TableCell>{identifier.domain.name}</TableCell>
                            <TableCell className="font-mono">{masked(identifier.last)}</TableCell>
                            <TableCell oneLine className="hidden sm:table-cell">
                                {identifier.last_fed ? format.moment(identifier.last_fed) : p.never}
                            </TableCell>
                        </TableRow>
                    ))}
                </TableBody>
            </Table>
        </section>
    );
}

/** Identifiers as one line: each domain with its masked value. */
function listed(identifiers: readonly PersonIdentifier[], none: string): string {
    return identifiers.length === 0
        ? none
        : identifiers.map((identifier) => `${identifier.domain.name} ${masked(identifier.last)}`).join(', ');
}

/** The Identifiers tab: both persons, and what a link would move or keep. */
export function PairIdentifiers({ pair }: Readonly<{ pair: Pair }>) {
    const p = useConsoleMessages().pair;
    const format = useFormat();
    return (
        <div className="grid gap-6 xl:grid-cols-[minmax(0,1fr)_22rem]">
            <div className="flex min-w-0 flex-col gap-4">
                <PersonCard record={pair.a} />
                <PersonCard record={pair.b} />
            </div>
            {pair.gone ? null : (
                <section className="flex flex-col gap-3 rounded-lg border p-4" aria-labelledby={`link-${pair.id}`}>
                    <h2 id={`link-${pair.id}`} className="text-base font-semibold">
                        {p.linkTitle}
                    </h2>
                    {pair.link.conflicts.length > 0 ? (
                        <p className="text-sm">{p.ifLinkRefused}</p>
                    ) : (
                        <p className="text-sm">{pair.link.shared.length === 0 ? p.linkNone : p.linkShared}</p>
                    )}
                    <DefinitionList
                        items={[
                            {
                                id: 'moves',
                                label: p.moves,
                                value: `${format.number(pair.link.moves.length)} (${listed(pair.link.moves, p.none)})`,
                            },
                            {
                                id: 'shared',
                                label: p.shared,
                                value:
                                    pair.link.shared.length === 0
                                        ? p.none
                                        : pair.link.shared.map((domain) => domain.name).join(', '),
                            },
                            {
                                id: 'authoritative',
                                label: p.authoritative,
                                value: listed(pair.link.authoritative, p.none),
                            },
                        ]}
                    />
                </section>
            )}
        </div>
    );
}

/** The Other candidates tab: the open pairs either record is also in. */
export function OtherPairs({ pair }: Readonly<{ pair: Pair }>) {
    const t = useConsoleMessages();
    const p = t.pair;
    const format = useFormat();
    const fieldName = (field: string) => t.evidence[field] ?? field;
    const row = (other: OtherPair) => (
        <TableRow key={other.id}>
            <TableCell oneLine>
                <AppLink href={`/pairs/${other.id}`} className="font-mono underline">
                    {shortId(other.id)}
                </AppLink>
            </TableCell>
            <TableCell>
                <DeathBadge death={other.death} />
                <PersonSummary
                    name={other.summary.name ?? t.queue.unnamed}
                    birthDate={other.summary.birth_date ? format.date(other.summary.birth_date) : t.queue.noBirthDate}
                    sex={sexWord(t, other.summary.gender)}
                    id={personIdPrefix(other.person)}
                />
                <NamesBefore names={other.before} />
                {other.deferred_until ? (
                    <StatusBadge tone="warn">
                        {`${t.queue.statuses.deferred} ${t.queue.until(format.date(other.deferred_until))}`}
                    </StatusBadge>
                ) : null}
            </TableCell>
            <TableCell>{other.domain.name}</TableCell>
            <TableCell oneLine className="tabular-nums">
                {format.number(Math.round(other.score * 100))}{' '}
                <StatusBadge tone="neutral">{t.grades[other.grade]}</StatusBadge>
            </TableCell>
            <TableCell>{other.differs.length === 0 ? p.nothing : other.differs.map(fieldName).join(', ')}</TableCell>
            <TableCell oneLine>{format.moment(other.created_at)}</TableCell>
        </TableRow>
    );
    return (
        <div className="flex flex-col gap-3">
            <p className="text-sm text-muted-foreground">{p.othersNote}</p>
            {pair.others.length === 0 ? (
                <p className="text-sm">{p.othersEmpty}</p>
            ) : (
                <Table>
                    <TableHeader>
                        <TableRow>
                            <TableHead>{t.queue.pair}</TableHead>
                            <TableHead>{p.candidate}</TableHead>
                            <TableHead>{p.source}</TableHead>
                            <TableHead>{t.queue.score}</TableHead>
                            <TableHead>{p.differs}</TableHead>
                            <TableHead>{p.found}</TableHead>
                        </TableRow>
                    </TableHeader>
                    <TableBody>{pair.others.map(row)}</TableBody>
                </Table>
            )}
        </div>
    );
}
