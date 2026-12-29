// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Card,
    CardContent,
    CardHeader,
    CardTitle,
    ChartCard,
    DefinitionList,
    PageHeader,
    SettingSourceBadge,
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
import { Head, setLayoutProps, usePage } from '@inertiajs/react';

import { shortId } from '@/components/pair/decide';
import { useConsoleMessages } from '@/lang';
import { systemText } from '@/lib/registry';
import type { DomainPage } from '@/types/domain';
import type { Source } from '@/types/source';

/** One identifier domain: its feeds per day, its last feeds and its definition. */
export default function DomainShow({ page, sources }: Readonly<{ page: DomainPage; sources: Source[] }>) {
    const t = useConsoleMessages();
    const d = t.domain;
    const format = useFormat();
    const n = format.number;
    const admin = usePage().props.operator?.role === 'admin';
    const domain = page.domain;
    setLayoutProps({ crumbs: [{ title: t.domains.title, href: '/domains' }, { title: domain.name }] });

    const fed = page.fed_per_day.reduce((sum, day) => sum + day.versions, 0);

    return (
        <>
            <Head title={domain.name} />
            <PageHeader
                title={domain.name}
                description={
                    <span className="flex flex-wrap items-center gap-2">
                        {domain.retired_at ? (
                            <StatusBadge tone="neutral">{t.domains.states.retired}</StatusBadge>
                        ) : (
                            <StatusBadge tone="ok">{t.domains.states.active}</StatusBadge>
                        )}
                        {domain.created_by === undefined ? <SettingSourceBadge source="file" /> : null}
                        {d.line(
                            d.kindLines[domain.kind] ?? domain.kind,
                            n(domain.records),
                            domain.last_fed ? format.moment(domain.last_fed) : d.neverFed,
                        )}
                    </span>
                }
                secondary={
                    admin && !domain.retired_at ? (
                        <AppLink href={`/domains/${domain.id}/edit`} className={buttonVariants({ variant: 'outline' })}>
                            {d.edit}
                        </AppLink>
                    ) : undefined
                }
            />
            <ChartCard
                kind="stacked-bars"
                title={d.perDay}
                data={page.fed_per_day}
                xKey="day"
                series={[{ key: 'versions', label: t.domains.records }]}
                summary={d.perDaySummary(n(fed))}
                formatX={format.dayMonth}
            />
            <div className="grid gap-4 xl:grid-cols-[2fr_1fr]">
                <Card>
                    <CardHeader>
                        <CardTitle>{d.feeds}</CardTitle>
                    </CardHeader>
                    <CardContent className="flex flex-col gap-3">
                        {page.feeds.length === 0 ? (
                            <p className="text-sm text-muted-foreground">{d.noFeeds}</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>{d.time}</TableHead>
                                        <TableHead>{d.channel}</TableHead>
                                        <TableHead>{d.outcome}</TableHead>
                                        <TableHead>{d.person}</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {page.feeds.map((feed, index) => (
                                        <TableRow key={`${feed.at}-${index}`}>
                                            <TableCell oneLine className="tabular-nums">
                                                {format.time(feed.at)}
                                            </TableCell>
                                            <TableCell>{t.channels[feed.channel]}</TableCell>
                                            <TableCell oneLine>
                                                <StatusBadge tone={feed.outcome === 'created' ? 'info' : 'neutral'}>
                                                    {d.outcomes[feed.outcome]}
                                                </StatusBadge>
                                            </TableCell>
                                            <TableCell oneLine>
                                                {feed.person ? (
                                                    <AppLink
                                                        href={`/persons/${feed.person}`}
                                                        className="font-mono text-xs underline"
                                                    >
                                                        {shortId(feed.person)}
                                                    </AppLink>
                                                ) : (
                                                    <span className="text-muted-foreground">{d.noPerson}</span>
                                                )}
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                        <p className="text-xs text-muted-foreground">{d.feedsNote}</p>
                    </CardContent>
                </Card>
                <Card>
                    <CardHeader>
                        <CardTitle>{d.definition}</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <DefinitionList
                            items={[
                                {
                                    id: 'system',
                                    label: t.domains.system,
                                    value: <span className="font-mono text-xs">{systemText(domain.system)}</span>,
                                },
                                { id: 'kind', label: d.kind, value: d.kindValues[domain.kind] ?? domain.kind },
                                {
                                    id: 'sensitive',
                                    label: d.sensitive,
                                    value: domain.sensitive ? d.sensitiveYes : d.sensitiveNo,
                                },
                                {
                                    id: 'unread',
                                    label: d.unread,
                                    value: d.unreadCounts(n(page.unread.births), n(page.unread.genders)),
                                },
                                {
                                    id: 'source',
                                    label: d.source,
                                    value:
                                        sources.length === 0 ? (
                                            domain.source_client_id
                                        ) : (
                                            <span className="flex flex-col gap-1">
                                                {sources.map((source) => (
                                                    <span key={source.id}>
                                                        <AppLink
                                                            href={`/sources/${encodeURIComponent(source.id)}`}
                                                            className="underline"
                                                        >
                                                            {source.name}
                                                        </AppLink>{' '}
                                                        <span className="text-muted-foreground">
                                                            {source.admission.kind === 'registered_sender'
                                                                ? t.sources.sender(source.admission.facility)
                                                                : t.sources.client(source.id)}
                                                        </span>
                                                    </span>
                                                ))}
                                            </span>
                                        ),
                                },
                                {
                                    id: 'match',
                                    label: d.matchExactly,
                                    value: domain.match_exactly ? t.domains.yes : t.domains.no,
                                },
                                {
                                    id: 'created',
                                    label: d.created,
                                    value: domain.created_by
                                        ? d.createdBy(format.date(domain.created_at), domain.created_by)
                                        : format.date(domain.created_at),
                                },
                                ...(domain.retired_at
                                    ? [{ id: 'retired', label: d.retired, value: format.date(domain.retired_at) }]
                                    : []),
                            ]}
                        />
                    </CardContent>
                </Card>
            </div>
        </>
    );
}
