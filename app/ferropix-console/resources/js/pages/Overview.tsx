// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    ChartCard,
    PageHeader,
    StatCards,
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow,
    buttonVariants,
    useFormat,
} from '@ferrohealth/ui';
import { Head, setLayoutProps } from '@inertiajs/react';

import { useConsoleMessages } from '@/lang';
import type { Overview as OverviewDocument } from '@/types/overview';

/** Days since `iso`, at least zero. */
function daysSince(iso: string): number {
    return Math.max(0, Math.floor((Date.now() - Date.parse(iso)) / 86_400_000));
}

/** The overview: the queue, the feeds and the oldest open pairs. */
export default function Overview({ overview }: Readonly<{ overview: OverviewDocument }>) {
    const t = useConsoleMessages();
    const o = t.overview;
    const format = useFormat();
    setLayoutProps({ crumbs: [{ title: o.title }] });
    return (
        <>
            <Head title={o.title} />
            <PageHeader title={o.title} />
            <StatCards
                stats={[
                    { id: 'open', label: o.open, value: format.number(overview.queue.open) },
                    { id: 'waiting', label: o.waiting, value: format.number(overview.queue.waiting_over_week) },
                    { id: 'linked', label: o.linked, value: format.number(overview.records_linked_24h) },
                    { id: 'fed', label: o.fed, value: format.number(overview.versions_fed_today) },
                ]}
            />
            <div className="grid gap-4 lg:grid-cols-2">
                <ChartCard
                    title={o.queueDepth}
                    data={overview.queue_depth}
                    xKey="day"
                    series={[{ key: 'open', label: o.open }]}
                    summary={`${o.open}: ${format.number(overview.queue.open)}`}
                    formatX={format.date}
                />
                <ChartCard
                    title={o.feeds}
                    data={overview.feeds_per_hour}
                    xKey="hour"
                    series={[
                        { key: 'fhir', label: 'FHIR' },
                        { key: 'v2', label: 'HL7 v2' },
                        { key: 'pmir', label: 'PMIR' },
                    ]}
                    summary={`${o.fed}: ${format.number(overview.versions_fed_today)}`}
                    formatX={(hour) => hour.slice(11, 16)}
                />
            </div>
            <section className="flex flex-col gap-3">
                <div className="flex items-center gap-2">
                    <h2 className="mr-auto text-base font-semibold">{o.oldest}</h2>
                    <AppLink href="/queue" className={buttonVariants({ variant: 'outline', size: 'sm' })}>
                        {o.openQueue}
                    </AppLink>
                </div>
                {overview.oldest.length === 0 ? (
                    <p className="text-sm text-muted-foreground">{o.noPairs}</p>
                ) : (
                    <Table>
                        <TableHeader>
                            <TableRow>
                                <TableHead>{o.pair}</TableHead>
                                <TableHead>{o.grade}</TableHead>
                                <TableHead className="text-right">{o.score}</TableHead>
                                <TableHead className="text-right">{o.queued}</TableHead>
                            </TableRow>
                        </TableHeader>
                        <TableBody>
                            {overview.oldest.map((pair) => (
                                <TableRow key={pair.candidate}>
                                    <TableCell className="font-mono text-xs">{pair.candidate}</TableCell>
                                    <TableCell>{t.grades[pair.grade]}</TableCell>
                                    <TableCell className="text-right tabular-nums">
                                        {format.number(Math.round(pair.score * 100))}
                                    </TableCell>
                                    <TableCell className="text-right tabular-nums">
                                        {`${format.number(daysSince(pair.created_at))} d`}
                                    </TableCell>
                                </TableRow>
                            ))}
                        </TableBody>
                    </Table>
                )}
            </section>
        </>
    );
}
