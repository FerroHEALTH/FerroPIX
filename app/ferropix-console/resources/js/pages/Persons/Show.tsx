// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { AppLink, Button, LoggedNote, PageHeader, PageTabs, StatusBadge, useFormat } from '@ferrohealth/ui';
import { Head, setLayoutProps, usePage } from '@inertiajs/react';
import { MergeIcon, Undo2Icon } from 'lucide-react';
import { useState } from 'react';

import { History } from '@/components/person/history';
import { Identifiers } from '@/components/person/identifiers';
import { MergeSheet, UndoDialog } from '@/components/person/merge';
import { Records } from '@/components/person/records';
import { TwoNumbersAlert } from '@/components/person/two-numbers';
import { useReveal } from '@/components/person/reveal';
import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import { leadingName, type Person } from '@/types/person';

type Tab = 'identifiers' | 'records' | 'history';

/** One person: who it is, and its identifiers, records and history, each a tab. */
export default function Show({ person, tab }: Readonly<{ person: Person; tab: Tab }>) {
    const t = useConsoleMessages();
    const p = t.person;
    const format = useFormat();
    const [merging, setMerging] = useState(false);
    const [undoing, setUndoing] = useState(false);
    const seconds = usePage().props.preferences.revealSeconds;
    const { reveal, dialog } = useReveal(person.id, seconds);
    const name = leadingName(person.leading) ?? t.persons.unnamed;
    const latest = person.undo;
    setLayoutProps({ crumbs: [{ title: t.persons.title, href: '/persons' }, { title: name }] });

    const facts = [
        person.leading?.birth_date ? p.born(format.date(person.leading.birth_date)) : p.noBirthDate,
        sexWord(t, person.leading?.gender),
        person.id,
    ].join(' · ');
    const href = (to: Tab) => (to === 'identifiers' ? `/persons/${person.id}` : `/persons/${person.id}?tab=${to}`);

    return (
        <>
            <Head title={name} />
            <PageHeader
                title={name}
                description={
                    <span className="flex flex-wrap items-center gap-2">
                        <span>{facts}</span>
                        {person.status === 'merged' ? <StatusBadge tone="info">{p.merged}</StatusBadge> : null}
                    </span>
                }
                primary={
                    person.status === 'active' ? (
                        <Button variant="outline" onClick={() => setMerging(true)}>
                            <MergeIcon aria-hidden="true" />
                            {p.mergeInto}
                        </Button>
                    ) : undefined
                }
                secondary={
                    latest ? (
                        <Button variant="outline" onClick={() => setUndoing(true)}>
                            <Undo2Icon aria-hidden="true" />
                            {p.undoLatest}
                        </Button>
                    ) : undefined
                }
            />
            <LoggedNote>{p.logged}</LoggedNote>
            <TwoNumbersAlert
                conflicts={person.conflicts ?? []}
                merged={latest !== undefined}
                historyHref={href('history')}
                recordsHref={href('records')}
            />
            {person.status === 'merged' && person.merged_into ? (
                <p className="text-sm">
                    {p.mergedInto}{' '}
                    <AppLink href={`/persons/${person.merged_into}`} className="font-mono underline">
                        {person.merged_into}
                    </AppLink>
                </p>
            ) : null}
            <PageTabs
                label={p.tabs}
                tabs={(['identifiers', 'records', 'history'] as const).map((to) => ({
                    title: p.tab[to],
                    href: href(to),
                    isActive: tab === to,
                    count:
                        to === 'identifiers'
                            ? person.identifiers.length
                            : to === 'records'
                              ? person.records.length
                              : undefined,
                }))}
            />
            {tab === 'identifiers' ? (
                <Identifiers person={person} reveal={reveal} seconds={seconds} historyHref={href('history')} />
            ) : null}
            {tab === 'records' ? <Records person={person} /> : null}
            {tab === 'history' ? <History person={person} onUndo={() => setUndoing(true)} /> : null}
            {dialog}
            <MergeSheet person={person.id} open={merging} onOpenChange={setMerging} />
            {latest ? <UndoDialog person={person.id} merge={latest} open={undoing} onOpenChange={setUndoing} /> : null}
        </>
    );
}
