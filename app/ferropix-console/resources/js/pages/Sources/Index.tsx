// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    DataTable,
    DataTableFacet,
    PageHeader,
    SettingSourceBadge,
    StatusBadge,
    buttonVariants,
    useFormat,
    type DataTableColumn,
    type PageSize,
} from '@ferrohealth/ui';
import { Head, setLayoutProps } from '@inertiajs/react';
import { NetworkIcon } from 'lucide-react';
import { useState } from 'react';

import { useConsoleMessages } from '@/lang';
import { healthTone } from '@/lib/words';
import type { Channel, Health, Source, Sources } from '@/types/source';

const channels: readonly Channel[] = ['fhir', 'v2', 'pmir'];
/** Each health, the worst first. */
const healths: readonly Health[] = ['slow', 'quiet', 'no_messages', 'too_little_history', 'healthy'];

/** The sources a problem marks first, then by name. */
function problemsFirst(sources: readonly Source[]): Source[] {
    return [...sources].sort(
        (a, b) =>
            healths.indexOf(a.health) - healths.indexOf(b.health) ||
            (b.lag_seconds ?? 0) - (a.lag_seconds ?? 0) ||
            a.name.localeCompare(b.name),
    );
}

/** Every source FerroPIX admits, with its activity and its health, problems first. */
export default function SourcesIndex({ sources }: Readonly<{ sources: Sources }>) {
    const t = useConsoleMessages();
    const s = t.sources;
    const format = useFormat();
    const n = format.number;
    const [text, setText] = useState('');
    const [channel, setChannel] = useState<Channel | undefined>();
    const [health, setHealth] = useState<Health | undefined>();
    const [page, setPage] = useState<{ index: number; size: PageSize }>({ index: 0, size: 25 });
    setLayoutProps({ crumbs: [{ title: s.title }] });

    const all = problemsFirst(sources.sources);
    const wanted = text.trim().toLowerCase();
    const shown = all.filter(
        (source) =>
            (wanted === '' || source.name.toLowerCase().includes(wanted) || source.id.toLowerCase().includes(wanted)) &&
            (channel === undefined || source.channel === channel) &&
            (health === undefined || source.health === health),
    );
    const rows = shown.slice(page.index * page.size, (page.index + 1) * page.size);
    const messages = all.reduce((sum, source) => sum + source.messages_today, 0);
    const rejected = all.reduce((sum, source) => sum + (source.rejected_today ?? 0), 0);
    const worst = all
        .filter((source) => source.lag_seconds !== undefined)
        .sort((a, b) => (b.lag_seconds ?? 0) - (a.lag_seconds ?? 0))[0];

    const columns: DataTableColumn<Source>[] = [
        {
            id: 'source',
            header: s.source,
            enableSorting: false,
            cell: ({ row }) => (
                <AppLink href={`/sources/${encodeURIComponent(row.original.id)}`} className="font-medium underline">
                    {row.original.name}
                </AppLink>
            ),
        },
        {
            id: 'channel',
            meta: { phone: 'hide' },
            header: s.channel,
            enableSorting: false,
            cell: ({ row }) => t.channels[row.original.channel],
        },
        {
            id: 'admitted',
            meta: { phone: 'hide' },
            header: s.admittedAs,
            enableSorting: false,
            cell: ({ row }) => {
                const admission = row.original.admission;
                return (
                    <span className="text-muted-foreground">
                        {admission.kind === 'registered_sender'
                            ? s.sender(admission.facility)
                            : s.client(row.original.id)}
                    </span>
                );
            },
        },
        {
            id: 'domains',
            meta: { oneLine: true, phone: 'hide' },
            header: s.domains,
            enableSorting: false,
            cell: ({ row }) => <span className="tabular-nums">{n(row.original.domains.length)}</span>,
        },
        {
            id: 'last',
            meta: { oneLine: true, phone: 'hide' },
            header: s.lastMessage,
            enableSorting: false,
            cell: ({ row }) => (
                <span className="whitespace-nowrap">
                    {row.original.last_activity
                        ? format.moment(row.original.last_activity)
                        : s.never[row.original.channel]}
                </span>
            ),
        },
        {
            id: 'lag',
            meta: { oneLine: true, phone: 'under' },
            header: s.lag,
            enableSorting: false,
            cell: ({ row }) =>
                row.original.lag_seconds === undefined ? (
                    <span className="text-muted-foreground">{s.notMeasured}</span>
                ) : (
                    <span className="tabular-nums">{format.duration(row.original.lag_seconds)}</span>
                ),
        },
        {
            id: 'health',
            meta: { oneLine: true, phone: 'under' },
            header: s.health,
            enableSorting: false,
            cell: ({ row }) => (
                <StatusBadge tone={healthTone[row.original.health]}>{s.healths[row.original.health]}</StatusBadge>
            ),
        },
    ];

    return (
        <>
            <Head title={s.title} />
            <PageHeader
                title={s.title}
                description={
                    <span className="flex flex-wrap items-center gap-2">
                        <SettingSourceBadge source="file" />
                        {s.description}
                    </span>
                }
                secondary={
                    <AppLink href="/settings" className={buttonVariants({ variant: 'outline' })}>
                        {s.configuration}
                    </AppLink>
                }
            />
            <p className="text-sm text-muted-foreground">
                {s.summary(all.length, n(all.length), n(messages), n(rejected))}
                {worst?.lag_seconds !== undefined
                    ? ` · ${s.worst(format.duration(worst.lag_seconds), worst.name)}`
                    : ''}
            </p>
            <DataTable
                caption={s.caption(n(shown.length))}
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
                    onChange: (value) => {
                        setText(value);
                        setPage({ ...page, index: 0 });
                    },
                    placeholder: s.filter,
                }}
                rowActions={(row) => [{ id: 'open', label: s.open, href: `/sources/${encodeURIComponent(row.id)}` }]}
                empty={
                    <div className="flex flex-col items-center gap-2 py-8 text-center">
                        <NetworkIcon aria-hidden="true" className="size-6 text-muted-foreground" />
                        <p className="font-medium">{all.length === 0 ? s.empty : s.noneFound}</p>
                    </div>
                }
                filters={
                    <div className="flex flex-wrap items-center gap-2">
                        <DataTableFacet
                            title={s.channel}
                            options={channels.map((value) => ({ value, label: t.channels[value] }))}
                            selected={channel ? [channel] : []}
                            onChange={(selected) => {
                                setChannel(selected.at(-1) as Channel | undefined);
                                setPage({ ...page, index: 0 });
                            }}
                            clearLabel={s.clear}
                        />
                        <DataTableFacet
                            title={s.health}
                            options={healths.map((value) => ({ value, label: s.healths[value] }))}
                            selected={health ? [health] : []}
                            onChange={(selected) => {
                                setHealth(selected.at(-1) as Health | undefined);
                                setPage({ ...page, index: 0 });
                            }}
                            clearLabel={s.clear}
                        />
                    </div>
                }
            />
        </>
    );
}
