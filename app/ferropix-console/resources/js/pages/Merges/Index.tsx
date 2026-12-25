// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Button,
    DataTable,
    DataTableFacet,
    Input,
    PageHeader,
    PersonSummary,
    StatusBadge,
    useFormat,
    type DataTableColumn,
    type PageSize,
} from '@ferrohealth/ui';
import { Head, router, setLayoutProps } from '@inertiajs/react';
import { MergeIcon } from 'lucide-react';
import { useState, type FormEvent } from 'react';
import { personIdPrefix } from '@/lib/person';

import { shortId } from '@/components/pair/decide';
import { UndoDialog } from '@/components/person/merge';
import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import type { MergeKind, MergeParty, MergeRow, MergeState, Merges } from '@/types/merge';

type Filters = { kind?: MergeKind; actor?: string; state?: MergeState; page: number; size: PageSize };

const kinds: readonly MergeKind[] = ['steward', 'source', 'deterministic', 'probabilistic'];

/** One person of a merge, with a link to it. */
function Party({ party }: Readonly<{ party: MergeParty }>) {
    const t = useConsoleMessages();
    const format = useFormat();
    return (
        <PersonSummary
            name={party.summary.name ?? t.merges.unnamed}
            birthDate={party.summary.birth_date ? format.date(party.summary.birth_date) : t.merges.noBirthDate}
            sex={sexWord(t, party.summary.gender)}
            id={personIdPrefix(party.id)}
            href={`/persons/${party.id}`}
        />
    );
}

/** Every merge, newest first; a typed merge id, name or person id prefix posts. */
export default function MergesIndex({
    merges,
    filters,
    filtered,
}: Readonly<{ merges: Merges; filters: Filters; filtered: boolean }>) {
    const t = useConsoleMessages();
    const m = t.merges;
    const format = useFormat();
    const [text, setText] = useState('');
    const [undoing, setUndoing] = useState<MergeRow | null>(null);
    setLayoutProps({ crumbs: [{ title: m.title }] });

    const narrowed = filtered || Boolean(filters.kind ?? filters.actor ?? filters.state);
    const data = (wanted: Filters) => ({
        kind: wanted.kind ?? '',
        actor: wanted.actor ?? '',
        state: wanted.state ?? '',
        page: String(wanted.page),
        size: String(wanted.size),
    });
    const visit = (next: Partial<Filters>) => {
        const wanted = { ...filters, ...next };
        if (filtered && text.trim() !== '') {
            router.post('/merges', { ...data(wanted), text }, { preserveState: true });
        } else {
            router.get('/merges', data(wanted), { preserveState: true });
        }
    };
    const submit = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (text.trim() === '') {
            router.get('/merges');
        } else {
            router.post('/merges', { ...data({ ...filters, page: 1 }), text }, { preserveState: true });
        }
    };
    const actors = [...new Set(merges.rows.map((row) => row.made_by))].sort();

    const columns: DataTableColumn<MergeRow>[] = [
        {
            id: 'merge',
            header: m.merge,
            enableSorting: false,
            meta: { oneLine: true },
            cell: ({ row }) => (
                <AppLink href={`/merges/${row.original.id}`} className="font-mono underline">
                    {shortId(row.original.id)}
                </AppLink>
            ),
        },
        {
            id: 'survivor',
            meta: { phone: 'under' },
            header: m.survivor,
            enableSorting: false,
            cell: ({ row }) => <Party party={row.original.survivor} />,
        },
        {
            id: 'merged',
            meta: { phone: 'under' },
            header: m.merged,
            enableSorting: false,
            cell: ({ row }) => (row.original.merged ? <Party party={row.original.merged} /> : m.noSecond),
        },
        {
            id: 'kind',
            meta: { phone: 'hide' },
            header: m.kind,
            enableSorting: false,
            cell: ({ row }) => m.kinds[row.original.kind],
        },
        {
            id: 'by',
            meta: { phone: 'hide' },
            header: m.madeBy,
            enableSorting: false,
            cell: ({ row }) => row.original.made_by,
        },
        {
            id: 'when',
            meta: { oneLine: true, phone: 'hide' },
            header: m.when,
            enableSorting: false,
            cell: ({ row }) => format.moment(row.original.made_at),
        },
        {
            id: 'state',
            meta: { oneLine: true, phone: 'under' },
            header: m.state,
            enableSorting: false,
            cell: ({ row }) => (
                <StatusBadge tone={row.original.state === 'active' ? 'ok' : 'neutral'}>
                    {m.states[row.original.state]}
                </StatusBadge>
            ),
        },
    ];

    return (
        <>
            <Head title={m.title} />
            <PageHeader title={m.title} description={m.description} />
            <DataTable
                caption={m.caption(format.number(merges.total))}
                columns={columns}
                rows={merges.rows}
                rowId={(row) => row.id}
                page={{ index: filters.page - 1, size: filters.size, total: merges.total }}
                sorting={[]}
                onSortingChange={() => undefined}
                onPageChange={({ index, size }) => visit({ page: index + 1, size })}
                rowActions={(row) => [
                    { id: 'open', label: m.open, href: `/merges/${row.id}` },
                    { id: 'survivor', label: m.openSurvivor, href: `/persons/${row.survivor.id}` },
                    { id: 'history', label: m.history, href: `/persons/${row.survivor.id}?tab=history` },
                    ...(row.state === 'active' && row.latest
                        ? [{ id: 'undo', label: m.undo, destructive: true, onSelect: () => setUndoing(row) }]
                        : []),
                ]}
                empty={
                    <div className="flex flex-col items-center gap-2 py-8 text-center">
                        <MergeIcon aria-hidden="true" className="size-6 text-muted-foreground" />
                        <p className="font-medium">{narrowed ? m.noneFound : m.empty}</p>
                    </div>
                }
                filters={
                    <div className="flex flex-wrap items-center gap-2">
                        <form onSubmit={submit} className="flex items-center gap-2" role="search">
                            <Input
                                aria-label={m.filter}
                                placeholder={m.filter}
                                value={text}
                                onChange={(event) => setText(event.target.value)}
                                className="w-72"
                                autoComplete="off"
                            />
                            <Button type="submit" variant="outline" size="sm">
                                {m.apply}
                            </Button>
                        </form>
                        <DataTableFacet
                            title={m.kind}
                            options={kinds.map((kind) => ({ value: kind, label: m.kinds[kind] }))}
                            selected={filters.kind ? [filters.kind] : []}
                            onChange={(selected) => visit({ kind: selected.at(-1) as MergeKind | undefined, page: 1 })}
                            clearLabel={m.clear}
                        />
                        <DataTableFacet
                            title={m.madeBy}
                            options={(filters.actor && !actors.includes(filters.actor)
                                ? [filters.actor, ...actors]
                                : actors
                            ).map((actor) => ({ value: actor, label: actor }))}
                            selected={filters.actor ? [filters.actor] : []}
                            onChange={(selected) => visit({ actor: selected.at(-1), page: 1 })}
                            clearLabel={m.clear}
                        />
                        <DataTableFacet
                            title={m.state}
                            options={(['active', 'undone'] as const).map((state) => ({
                                value: state,
                                label: m.states[state],
                            }))}
                            selected={filters.state ? [filters.state] : []}
                            onChange={(selected) =>
                                visit({ state: selected.at(-1) as MergeState | undefined, page: 1 })
                            }
                            clearLabel={m.clear}
                        />
                    </div>
                }
            />
            {undoing ? (
                <UndoDialog
                    person={undoing.survivor.id}
                    merge={undoing.id}
                    open
                    onOpenChange={(open) => (open ? undefined : setUndoing(null))}
                />
            ) : null}
        </>
    );
}
