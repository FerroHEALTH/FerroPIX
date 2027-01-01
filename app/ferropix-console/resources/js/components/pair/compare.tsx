// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { StatusBadge, Table, TableBody, TableCell, TableHead, TableHeader, TableRow, useFormat } from '@ferrohealth/ui';

import { useConsoleMessages } from '@/lang';
import { handleKey } from '@/lib/person';
import { masked, sexWord } from '@/lib/words';
import { isWaiting, type Agreement, type FieldEvidence, type Pair, type PairRecord } from '@/types/pair';

const tones = { agree: 'ok', partial: 'warn', disagree: 'bad', absent: 'neutral' } as const;

/** The order the canvas reads a pair in: what differs first, then what agrees. */
const order: Record<Agreement, number> = { disagree: 0, partial: 1, absent: 2, agree: 3 };

/** The fields that differ come first, so the steward reads them first. */
export function byConcern(fields: readonly FieldEvidence[]): FieldEvidence[] {
    return [...fields].sort((left, right) => order[left.agreement] - order[right.agreement]);
}

/** A field's name in the console's language. */
export function useFieldName(): (field: string) => string {
    const evidence = useConsoleMessages().evidence;
    return (field) => evidence[field] ?? field;
}

/** A record's column title: its domain. */
function heading(record: PairRecord): string {
    return record.domain.name;
}

/** The fields of the two records side by side, with how far each agrees. */
export function FieldTable({ pair, compact = false }: Readonly<{ pair: Pair; compact?: boolean }>) {
    const t = useConsoleMessages();
    const name = useFieldName();
    const none = t.pair.none;
    const format = useFormat();
    const shown = (field: string, value?: string) => {
        if (value === undefined) {
            return <span className="text-muted-foreground">{none}</span>;
        }
        if (field === 'birth_date') {
            return format.date(value);
        }
        return field === 'gender' ? sexWord(t, value) : value;
    };
    return (
        <Table>
            <TableHeader>
                <TableRow>
                    <TableHead>{t.pair.field}</TableHead>
                    <TableHead>{heading(pair.a)}</TableHead>
                    <TableHead>{heading(pair.b)}</TableHead>
                    {compact ? null : <TableHead phone="under">{t.pair.agreement}</TableHead>}
                </TableRow>
            </TableHeader>
            <TableBody>
                {byConcern(pair.evidence.fields).map((field) => {
                    const agreement = (
                        <StatusBadge tone={tones[field.agreement]}>{t.agreement[field.agreement]}</StatusBadge>
                    );
                    return (
                        <TableRow key={field.field}>
                            <TableCell
                                oneLine={compact}
                                under={compact ? undefined : [{ label: t.pair.agreement, value: agreement }]}
                                className="font-medium"
                            >
                                {name(field.field)}
                            </TableCell>
                            <TableCell className={compact ? 'min-w-22' : undefined}>
                                {shown(field.field, field.a)}
                            </TableCell>
                            <TableCell className={compact ? 'min-w-22' : undefined}>
                                {shown(field.field, field.b)}
                                {compact && field.agreement !== 'absent' ? (
                                    <span className="sr-only">{`, ${t.agreement[field.agreement]}`}</span>
                                ) : null}
                            </TableCell>
                            {compact ? null : (
                                <TableCell oneLine phone="under">
                                    {agreement}
                                </TableCell>
                            )}
                        </TableRow>
                    );
                })}
            </TableBody>
        </Table>
    );
}

/** Each field's weight toward the score, and the thresholds it is read against. */
export function WhyScore({ pair }: Readonly<{ pair: Pair }>) {
    const t = useConsoleMessages();
    const p = t.pair;
    const name = useFieldName();
    const format = useFormat();
    const score = (value: number) => format.number(Math.round(value * 100));
    const signed = (weight: number) => `${weight >= 0 ? '+' : '−'}${Math.abs(weight).toFixed(1)}`;
    const fields = [...pair.evidence.fields].sort((left, right) => right.weight - left.weight);
    return (
        <section className="flex flex-col gap-2 rounded-lg border p-4" aria-labelledby={`why-${pair.id}`}>
            <h2 id={`why-${pair.id}`} className="text-base font-semibold">
                {p.why(score(pair.score))}
            </h2>
            <ul className="flex flex-col gap-1 text-sm">
                {fields.map((field) => (
                    <li key={field.field} className="flex gap-2">
                        <span className="mr-auto">{name(field.field)}</span>
                        <span className="text-muted-foreground">{t.agreement[field.agreement]}</span>
                        <span className="w-12 text-right tabular-nums">{signed(field.weight)}</span>
                    </li>
                ))}
            </ul>
            {pair.evidence.conflicts && pair.evidence.conflicts.length > 0 ? (
                <p className="text-sm text-destructive">
                    {p.conflicts(pair.evidence.conflicts.map((conflict) => name(conflict)).join(', '))}
                </p>
            ) : null}
            <p className="text-sm text-muted-foreground">
                {p.review(score(pair.thresholds.probable))} · {p.auto(score(pair.thresholds.certain))}
            </p>
        </section>
    );
}

/** What linking the pair does, in one line. */
export function IfLink({ pair }: Readonly<{ pair: Pair }>) {
    const p = useConsoleMessages().pair;
    const format = useFormat();
    return (
        <section className="flex flex-col gap-1 rounded-lg border p-4" aria-labelledby={`if-${pair.id}`}>
            <h2 id={`if-${pair.id}`} className="text-base font-semibold">
                {p.ifLink}
            </h2>
            <p className="text-sm">
                {pair.link.conflicts.length > 0
                    ? p.ifLinkRefused
                    : pair.merges
                      ? p.ifLinkMerges(pair.link.moves.length, format.number(pair.link.moves.length))
                      : p.ifLinkJoins}
            </p>
        </section>
    );
}

/** The identifiers each record's person holds besides the record's own. */
function OtherIdentifiers({ record }: Readonly<{ record: PairRecord }>) {
    const p = useConsoleMessages().pair;
    return (
        <section className="flex flex-col gap-1" aria-label={p.otherIdentifiers(record.domain.name)}>
            <h3 className="text-sm font-semibold">{p.otherIdentifiers(record.domain.name)}</h3>
            {record.identifiers.length === 0 ? (
                <p className="text-sm text-muted-foreground">{p.none}</p>
            ) : (
                <ul className="flex flex-col gap-1 text-sm">
                    {record.identifiers.map((identifier) => (
                        <li key={handleKey(identifier.handle)} className="flex gap-3">
                            <span className="mr-auto">{identifier.domain.name}</span>
                            <span className="font-mono">{masked(identifier.last)}</span>
                        </li>
                    ))}
                </ul>
            )}
        </section>
    );
}

/** The Compare tab: the fields, the persons' other identifiers, the link's effect and the score. */
export function Compare({ pair }: Readonly<{ pair: Pair }>) {
    return (
        <div className="grid gap-6 xl:grid-cols-[minmax(0,1fr)_20rem]">
            <div className="flex min-w-0 flex-col gap-6">
                <FieldTable pair={pair} />
                <div className="grid gap-4 sm:grid-cols-2">
                    <OtherIdentifiers record={pair.a} />
                    <OtherIdentifiers record={pair.b} />
                </div>
            </div>
            <div className="flex flex-col gap-4">
                {isWaiting(pair) && !pair.gone ? <IfLink pair={pair} /> : null}
                <WhyScore pair={pair} />
            </div>
        </div>
    );
}
