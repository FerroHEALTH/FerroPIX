// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    DataTable,
    DataTableFacet,
    PageHeader,
    StatusBadge,
    buttonVariants,
    useFormat,
    type DataTableColumn,
    type PageSize,
} from '@ferrohealth/ui';
import { Head, setLayoutProps, usePage } from '@inertiajs/react';
import { FingerprintIcon, PlusIcon } from 'lucide-react';
import { useState } from 'react';

import { useConsoleMessages } from '@/lang';
import { systemText } from '@/lib/registry';
import type { Domain } from '@/types/domain';
import type { DomainKind } from '@/types/person';

const kinds: readonly DomainKind[] = ['local', 'authoritative'];
type State = 'active' | 'retired';
const states: readonly State[] = ['active', 'retired'];

/** Every identifier domain with its source, its records and its last feed. */
export default function DomainsIndex({ domains }: Readonly<{ domains: Domain[] }>) {
    const t = useConsoleMessages();
    const d = t.domains;
    const format = useFormat();
    const n = format.number;
    const admin = usePage().props.operator?.role === 'admin';
    const [text, setText] = useState('');
    const [kind, setKind] = useState<DomainKind | undefined>();
    const [sensitive, setSensitive] = useState<'yes' | 'no' | undefined>();
    const [state, setState] = useState<State | undefined>();
    const [page, setPage] = useState<{ index: number; size: PageSize }>({ index: 0, size: 25 });
    setLayoutProps({ crumbs: [{ title: d.title }] });

    const wanted = text.trim().toLowerCase();
    const shown = domains.filter(
        (domain) =>
            (wanted === '' ||
                domain.name.toLowerCase().includes(wanted) ||
                domain.system.toLowerCase().includes(wanted)) &&
            (kind === undefined || domain.kind === kind) &&
            (sensitive === undefined || domain.sensitive === (sensitive === 'yes')) &&
            (state === undefined || (domain.retired_at === undefined) === (state === 'active')),
    );
    const rows = shown.slice(page.index * page.size, (page.index + 1) * page.size);
    const filtered = (apply: () => void) => {
        apply();
        setPage({ ...page, index: 0 });
    };

    const columns: DataTableColumn<Domain>[] = [
        {
            id: 'domain',
            header: d.domain,
            enableSorting: false,
            cell: ({ row }) => (
                <AppLink href={`/domains/${row.original.id}`} className="font-medium underline">
                    {row.original.name}
                </AppLink>
            ),
        },
        {
            id: 'system',
            meta: { phone: 'hide' },
            header: d.system,
            enableSorting: false,
            cell: ({ row }) => <span className="font-mono text-xs">{systemText(row.original.system)}</span>,
        },
        { id: 'kind', header: d.kind, enableSorting: false, cell: ({ row }) => d.kinds[row.original.kind] },
        {
            id: 'sensitive',
            meta: { phone: 'hide' },
            header: d.sensitive,
            enableSorting: false,
            cell: ({ row }) => (row.original.sensitive ? d.yes : d.no),
        },
        {
            id: 'source',
            meta: { phone: 'hide' },
            header: d.source,
            enableSorting: false,
            cell: ({ row }) => (
                <AppLink
                    href={`/sources/${encodeURIComponent(row.original.source_client_id)}`}
                    className="text-muted-foreground underline"
                >
                    {row.original.source_client_id}
                </AppLink>
            ),
        },
        {
            id: 'records',
            meta: { oneLine: true, phone: 'under' },
            header: d.records,
            enableSorting: false,
            cell: ({ row }) => <span className="tabular-nums">{n(row.original.records)}</span>,
        },
        {
            id: 'last',
            meta: { oneLine: true, phone: 'hide' },
            header: d.lastFed,
            enableSorting: false,
            cell: ({ row }) => (
                <span className="whitespace-nowrap">
                    {row.original.last_fed ? format.moment(row.original.last_fed) : d.never}
                </span>
            ),
        },
        {
            id: 'state',
            meta: { oneLine: true, phone: 'under' },
            header: d.state,
            enableSorting: false,
            cell: ({ row }) =>
                row.original.retired_at ? (
                    <StatusBadge tone="neutral">{d.states.retired}</StatusBadge>
                ) : (
                    <StatusBadge tone="ok">{d.states.active}</StatusBadge>
                ),
        },
    ];

    return (
        <>
            <Head title={d.title} />
            <PageHeader
                title={d.title}
                description={d.description}
                primary={
                    admin ? (
                        <AppLink href="/domains/new" className={buttonVariants()}>
                            <PlusIcon aria-hidden="true" />
                            {d.create}
                        </AppLink>
                    ) : undefined
                }
            />
            <DataTable
                caption={d.caption(n(shown.length))}
                columns={columns}
                rows={rows}
                rowId={(row) => row.id}
                page={{ ...page, total: shown.length }}
                sorting={[]}
                onSortingChange={() => undefined}
                onPageChange={setPage}
                search={{
                    kind: 'live',
                    value: text,
                    onChange: (value) => filtered(() => setText(value)),
                    placeholder: d.filter,
                }}
                rowActions={(row) => [{ id: 'open', label: d.open, href: `/domains/${row.id}` }]}
                empty={
                    <div className="flex flex-col items-center gap-2 py-8 text-center">
                        <FingerprintIcon aria-hidden="true" className="size-6 text-muted-foreground" />
                        <p className="font-medium">{domains.length === 0 ? d.empty : d.noneFound}</p>
                    </div>
                }
                filters={
                    <div className="flex flex-wrap items-center gap-2">
                        <DataTableFacet
                            title={d.kind}
                            options={kinds.map((value) => ({ value, label: d.kinds[value] }))}
                            selected={kind ? [kind] : []}
                            onChange={(selected) => filtered(() => setKind(selected.at(-1) as DomainKind | undefined))}
                            clearLabel={d.clear}
                        />
                        <DataTableFacet
                            title={d.sensitive}
                            options={[
                                { value: 'yes', label: d.yes },
                                { value: 'no', label: d.no },
                            ]}
                            selected={sensitive ? [sensitive] : []}
                            onChange={(selected) =>
                                filtered(() => setSensitive(selected.at(-1) as 'yes' | 'no' | undefined))
                            }
                            clearLabel={d.clear}
                        />
                        <DataTableFacet
                            title={d.state}
                            options={states.map((value) => ({ value, label: d.states[value] }))}
                            selected={state ? [state] : []}
                            onChange={(selected) => filtered(() => setState(selected.at(-1) as State | undefined))}
                            clearLabel={d.clear}
                        />
                    </div>
                }
            />
        </>
    );
}
