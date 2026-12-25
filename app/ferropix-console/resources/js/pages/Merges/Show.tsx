// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Button,
    DefinitionList,
    LoggedNote,
    PageHeader,
    PersonSummary,
    StatusBadge,
    buttonVariants,
    useFormat,
} from '@ferrohealth/ui';
import { Head, setLayoutProps } from '@inertiajs/react';
import { HistoryIcon, Undo2Icon } from 'lucide-react';
import { useState, type ReactNode } from 'react';
import { personIdPrefix } from '@/lib/person';

import { shortId } from '@/components/pair/decide';
import { UndoDialog } from '@/components/person/merge';
import { useConsoleMessages } from '@/lang';
import { masked, sexWord } from '@/lib/words';
import type { MergeParty, MergeRecord, Notice } from '@/types/merge';
import type { PersonIdentifier } from '@/types/pair';

/** One person of the merge, in a card with what the merge did to it. */
function PartyCard({ title, party, line }: Readonly<{ title: string; party: MergeParty; line: string }>) {
    const t = useConsoleMessages();
    const format = useFormat();
    return (
        <section className="flex flex-col gap-2 rounded-lg border p-4" aria-label={title}>
            <h2 className="text-sm font-medium text-muted-foreground">{title}</h2>
            <PersonSummary
                name={party.summary.name ?? t.merges.unnamed}
                birthDate={party.summary.birth_date ? format.date(party.summary.birth_date) : t.merges.noBirthDate}
                sex={sexWord(t, party.summary.gender)}
                id={personIdPrefix(party.id)}
                href={`/persons/${party.id}`}
            />
            <p className="text-sm">{line}</p>
        </section>
    );
}

/** Identifiers as one line: each domain with its masked value. */
function listed(identifiers: readonly PersonIdentifier[], none: string): string {
    return identifiers.length === 0
        ? none
        : identifiers.map((identifier) => `${identifier.domain.name} ${masked(identifier.last)}`).join(', ');
}

/** One merge: who made it and why, what it moved and whom it told, and its undo. */
export default function Show({ merge }: Readonly<{ merge: MergeRecord }>) {
    const t = useConsoleMessages();
    const m = t.mergePage;
    const format = useFormat();
    const [undoing, setUndoing] = useState(false);
    const row = merge.merge;
    const name = shortId(row.id);
    const undoable = row.state === 'active' && row.latest;
    setLayoutProps({ crumbs: [{ title: t.merges.title, href: '/merges' }, { title: name }] });

    const notice = (notice: Notice) =>
        `${notice.destination} (${notice.channel === 'pmir' ? 'PMIR' : 'HL7 v2'}, ${
            notice.delivered_at
                ? m.delivered(format.moment(notice.delivered_at))
                : notice.abandoned_at
                  ? m.abandoned
                  : m.waiting
        })`;
    const stateLine =
        row.state === 'undone'
            ? m.undoneLine(merge.undone_by ?? t.history.system, merge.undone_at ? format.moment(merge.undone_at) : '')
            : row.latest
              ? m.latest
              : m.notLatest;
    const fromPair: ReactNode = merge.candidate ? (
        <span>
            <AppLink href={`/pairs/${merge.candidate}`} className="font-mono underline">
                {shortId(merge.candidate)}
            </AppLink>
            {merge.score === undefined ? null : `, ${m.score(format.number(Math.round(merge.score * 100)))}`}
        </span>
    ) : (
        m.none
    );

    return (
        <>
            <Head title={m.title(name)} />
            <PageHeader
                title={m.title(name)}
                description={
                    <span className="flex flex-col gap-1">
                        <span className="flex flex-wrap items-center gap-2">
                            {m.line(t.merges.kinds[row.kind], row.made_by, format.moment(row.made_at))}
                            <StatusBadge tone={row.state === 'active' ? 'ok' : 'neutral'}>
                                {t.merges.states[row.state]}
                            </StatusBadge>
                        </span>
                        <span>{stateLine}</span>
                    </span>
                }
                primary={
                    undoable ? (
                        <Button variant="outline" onClick={() => setUndoing(true)}>
                            <Undo2Icon aria-hidden="true" />
                            {t.merges.undo}
                        </Button>
                    ) : undefined
                }
                secondary={
                    <AppLink
                        href={`/persons/${row.survivor.id}?tab=history`}
                        className={buttonVariants({ variant: 'outline' })}
                    >
                        <HistoryIcon aria-hidden="true" />
                        {t.merges.history}
                    </AppLink>
                }
            />
            <LoggedNote>{m.logged}</LoggedNote>
            <div className="grid gap-4 md:grid-cols-2">
                {row.merged ? (
                    <PartyCard
                        title={m.retired}
                        party={row.merged}
                        line={m.moved(merge.moved.length, format.number(merge.moved.length))}
                    />
                ) : (
                    <section className="flex flex-col gap-2 rounded-lg border p-4" aria-label={m.retired}>
                        <h2 className="text-sm font-medium text-muted-foreground">{m.retired}</h2>
                        <p className="text-sm">{m.noSecond}</p>
                    </section>
                )}
                <PartyCard
                    title={m.survivor}
                    party={row.survivor}
                    line={m.after(merge.survivor_identifiers, format.number(merge.survivor_identifiers))}
                />
            </div>
            <div className="grid gap-6 lg:grid-cols-2">
                <section className="flex flex-col gap-2" aria-labelledby="decision">
                    <h2 id="decision" className="text-base font-semibold">
                        {m.decision}
                    </h2>
                    <DefinitionList
                        items={[
                            { id: 'kind', label: m.kind, value: t.merges.kinds[row.kind] },
                            { id: 'by', label: m.madeBy, value: row.made_by },
                            { id: 'reason', label: m.reason, value: merge.reason ?? m.none },
                            { id: 'pair', label: m.fromPair, value: fromPair },
                            {
                                id: 'request',
                                label: m.request,
                                value: merge.request_id ? (
                                    <span className="font-mono">{merge.request_id}</span>
                                ) : (
                                    m.none
                                ),
                            },
                            ...(merge.undo_reason
                                ? [{ id: 'undo', label: m.undoReason, value: merge.undo_reason }]
                                : []),
                        ]}
                    />
                </section>
                <section className="flex flex-col gap-2" aria-labelledby="changed">
                    <h2 id="changed" className="text-base font-semibold">
                        {m.changed}
                    </h2>
                    <DefinitionList
                        items={[
                            { id: 'moved', label: m.identifiersMoved, value: listed(merge.moved, m.none) },
                            {
                                id: 'pseudonyms',
                                label: m.pseudonyms,
                                value:
                                    merge.pseudonyms.length === 0
                                        ? m.none
                                        : `${format.number(merge.pseudonyms.length)} (${merge.pseudonyms.map((pseudonym) => pseudonym.name).join(', ')})`,
                            },
                            {
                                id: 'told',
                                label: m.told,
                                value: merge.notices.length === 0 ? m.none : merge.notices.map(notice).join(', '),
                            },
                            { id: 'closed', label: m.closed, value: format.number(merge.closed.length) },
                        ]}
                    />
                </section>
            </div>
            {undoable ? (
                <section className="flex flex-col gap-1 rounded-lg border p-4" aria-labelledby="undo">
                    <h2 id="undo" className="text-base font-semibold">
                        {m.undoTitle}
                    </h2>
                    <p className="text-sm">{row.merged ? m.undoText : m.undoNumberText}</p>
                </section>
            ) : null}
            {undoable ? (
                <UndoDialog person={row.survivor.id} merge={row.id} open={undoing} onOpenChange={setUndoing} />
            ) : null}
        </>
    );
}
