// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Card,
    CardAction,
    CardContent,
    CardHeader,
    ChartCard,
    DefinitionList,
    NeedsAttention,
    PageHeader,
    PersonSummary,
    StatCards,
    StatusBadge,
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow,
    buttonVariants,
    useFormat,
    type AttentionItem,
} from '@ferrohealth/ui';
import { Head, setLayoutProps } from '@inertiajs/react';
import { GitCompareIcon } from 'lucide-react';
import { useState } from 'react';

import { shortId } from '@/components/pair/decide';
import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import type { Overview as OverviewDocument } from '@/types/overview';

/** Whole days since `iso`, at least zero. */
function daysSince(iso: string): number {
    return Math.max(0, Math.floor((Date.now() - Date.parse(iso)) / 86_400_000));
}

/** The periods the queue depth chart offers, in days. */
const PERIODS = { '30d': 30, '7d': 7 } as const;

/** The overview: the queue, what needs attention, the feeds, the listeners and the oldest pairs. */
export default function Overview({ overview }: Readonly<{ overview: OverviewDocument }>) {
    const t = useConsoleMessages();
    const o = t.overview;
    const format = useFormat();
    const [period, setPeriod] = useState<keyof typeof PERIODS>('30d');
    setLayoutProps({ crumbs: [{ title: o.title }] });
    const n = format.number;
    const rate =
        overview.records_created_24h === 0
            ? null
            : Math.round((overview.records_linked_24h / overview.records_created_24h) * 100);
    const attention: AttentionItem[] = [];
    if (overview.queue.waiting_over_week > 0) {
        attention.push({
            id: 'waiting',
            title: o.waitingItem(overview.queue.waiting_over_week, n(overview.queue.waiting_over_week)),
            tone: 'warn',
            state: o.waitingState,
            href: '/queue?days=7',
        });
    }
    for (const behind of overview.sources_behind) {
        attention.push({
            id: `behind-${behind.source}`,
            title: o.behindItem(behind.name, format.duration(behind.lag_seconds)),
            meta: o.behindMeta,
            tone: 'warn',
            state: o.behindState,
            href: `/sources/${encodeURIComponent(behind.source)}`,
        });
    }
    for (const backlog of overview.notifications.filter((b) => b.failing > 0 || b.abandoned_24h > 0)) {
        attention.push({
            id: `${backlog.channel}-${backlog.destination}`,
            title: o.failingItem(backlog.destination),
            meta: o.failingMeta(n(backlog.failing), n(backlog.abandoned_24h)),
            tone: 'bad',
            state: o.failingState,
            href: '/help',
        });
    }
    if (overview.subscriptions_in_error > 0) {
        attention.push({
            id: 'subscriptions',
            title: o.subscriptionsItem(overview.subscriptions_in_error, n(overview.subscriptions_in_error)),
            tone: 'bad',
            state: o.failingState,
            href: '/help',
        });
    }
    const waiting = overview.notifications.reduce((sum, b) => sum + b.waiting, 0);
    const mllp = overview.listeners.mllp;
    const depth = overview.queue_depth.slice(-PERIODS[period]);
    return (
        <>
            <Head title={o.title} />
            <PageHeader
                title={o.title}
                description={o.description(overview.sources, n(overview.sources))}
                primary={
                    <AppLink href="/queue" className={buttonVariants()}>
                        <GitCompareIcon aria-hidden="true" />
                        {o.openQueue}
                    </AppLink>
                }
            />
            <StatCards
                stats={[
                    {
                        id: 'open',
                        label: o.open,
                        value: n(overview.queue.open),
                        line: o.openLine(n(overview.queue.waiting_over_week)),
                    },
                    {
                        id: 'rate',
                        label: o.rate,
                        value: rate === null ? o.none : `${n(rate)}%`,
                        line: o.rateLine(n(overview.records_linked_24h), n(overview.records_created_24h)),
                    },
                    {
                        id: 'fed',
                        label: o.fed,
                        value: n(overview.versions_fed_today),
                        line: o.fedLine(
                            overview.sources_fed_today,
                            n(overview.sources_fed_today),
                            n(overview.v2_refused_today),
                        ),
                    },
                    {
                        id: 'merges',
                        label: o.merges,
                        value: n(overview.merges.made),
                        line: o.mergesLine(
                            overview.merges.stewards,
                            n(overview.merges.stewards),
                            n(overview.merges.undone),
                        ),
                    },
                ]}
            />
            <NeedsAttention items={attention} title={o.attention} />
            <div className="grid gap-4 lg:grid-cols-2">
                <ChartCard
                    title={o.queueDepth}
                    data={depth}
                    xKey="day"
                    series={[{ key: 'open', label: o.open }]}
                    summary={o.depthSummary(n(overview.queue.open))}
                    periods={[
                        { value: '30d', label: o.days(30, n(30)) },
                        { value: '7d', label: o.days(7, n(7)) },
                    ]}
                    period={period}
                    onPeriodChange={(value) => setPeriod(value === '7d' ? '7d' : '30d')}
                    formatX={format.date}
                />
                <ChartCard
                    kind="stacked-bars"
                    title={o.feeds}
                    data={overview.feeds_per_hour}
                    xKey="hour"
                    series={[
                        { key: 'fhir', label: 'FHIR' },
                        { key: 'v2', label: 'HL7 v2' },
                        { key: 'pmir', label: 'PMIR' },
                    ]}
                    summary={o.feedsSummary(n(overview.versions_fed_today))}
                    formatX={(hour) => hour.slice(11, 16)}
                />
            </div>
            <div className="grid gap-4 lg:grid-cols-[2fr_3fr]">
                <Card>
                    <CardHeader>
                        <h2 className="text-base font-semibold">{o.listeners}</h2>
                        <CardAction>
                            <AppLink href="/settings" className="text-sm text-muted-foreground hover:text-foreground">
                                {o.settings}
                            </AppLink>
                        </CardAction>
                    </CardHeader>
                    <CardContent>
                        <DefinitionList
                            items={[
                                {
                                    id: 'http',
                                    label: o.http,
                                    value: o.httpLine(
                                        String(overview.listeners.http.port),
                                        n(overview.listeners.http.requests_last_minute),
                                    ),
                                    aside: <StatusBadge tone="ok">{o.serving}</StatusBadge>,
                                },
                                {
                                    id: 'mllp',
                                    label: o.mllp,
                                    value: mllp
                                        ? o.mllpLine(
                                              String(mllp.port),
                                              mllp.last_message ? format.moment(mllp.last_message) : null,
                                          )
                                        : o.mllpOff,
                                    aside: mllp ? (
                                        <StatusBadge tone="ok">{o.listening}</StatusBadge>
                                    ) : (
                                        <StatusBadge tone="neutral">{o.off}</StatusBadge>
                                    ),
                                },
                                ...(mllp
                                    ? [
                                          {
                                              id: 'senders',
                                              label: o.senders,
                                              value: o.sendersLine(n(mllp.senders_seen_today), n(mllp.senders)),
                                          },
                                      ]
                                    : []),
                                {
                                    id: 'backlog',
                                    label: o.backlog,
                                    value: o.backlogLine(n(waiting)),
                                    aside:
                                        overview.notifications.length > 0 ? (
                                            <span className="text-sm text-muted-foreground">
                                                {o.backlogTo(
                                                    overview.notifications.map((b) => b.destination).join(', '),
                                                )}
                                            </span>
                                        ) : undefined,
                                },
                            ]}
                        />
                    </CardContent>
                </Card>
                <Card>
                    <CardHeader>
                        <h2 className="text-base font-semibold">{o.oldest}</h2>
                        <CardAction>
                            <AppLink href="/queue" className="text-sm text-muted-foreground hover:text-foreground">
                                {o.viewQueue}
                            </AppLink>
                        </CardAction>
                    </CardHeader>
                    <CardContent>
                        {overview.oldest.length === 0 ? (
                            <p className="text-sm text-muted-foreground">{o.noPairs}</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>{o.pair}</TableHead>
                                        <TableHead>{o.person}</TableHead>
                                        <TableHead>{o.sources}</TableHead>
                                        <TableHead className="text-right">{o.score}</TableHead>
                                        <TableHead className="text-right">{o.waited}</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {overview.oldest.map((pair) => (
                                        <TableRow key={pair.id}>
                                            <TableCell>
                                                <AppLink
                                                    href={`/pairs/${pair.id}`}
                                                    className="font-mono text-xs underline"
                                                >
                                                    {shortId(pair.id)}
                                                </AppLink>
                                            </TableCell>
                                            <TableCell>
                                                <PersonSummary
                                                    name={pair.a.summary.name ?? t.queue.unnamed}
                                                    birthDate={
                                                        pair.a.summary.birth_date
                                                            ? format.date(pair.a.summary.birth_date)
                                                            : t.queue.noBirthDate
                                                    }
                                                    sex={sexWord(t, pair.a.summary.gender)}
                                                />
                                            </TableCell>
                                            <TableCell className="text-muted-foreground">
                                                {`${pair.a.domain.name} · ${pair.b.domain.name}`}
                                            </TableCell>
                                            <TableCell className="text-right tabular-nums">
                                                {n(Math.round(pair.score * 100))}
                                            </TableCell>
                                            <TableCell className="text-right tabular-nums">
                                                {o.daysShort(n(daysSince(pair.created_at)))}
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                    </CardContent>
                </Card>
            </div>
        </>
    );
}
