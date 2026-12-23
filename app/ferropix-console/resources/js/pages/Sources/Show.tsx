// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Card,
    CardContent,
    CardHeader,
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
    type Definition,
} from '@ferrohealth/ui';
import { Head, setLayoutProps } from '@inertiajs/react';

import { shortId } from '@/components/pair/decide';
import { useConsoleMessages } from '@/lang';
import { healthTone } from '@/lib/words';
import type { Domain } from '@/types/domain';
import type { SourceMessage, SourcePage } from '@/types/source';

/** The tone of a message's outcome. */
function outcomeTone(message: SourceMessage) {
    if (message.outcome === 'applied' || message.outcome === 'AA' || message.outcome === 'CA') {
        return 'ok' as const;
    }
    return message.outcome === 'AE' || message.outcome === 'CE' ? ('warn' as const) : ('bad' as const);
}

/** One source: its state, its day, its last messages, its admission and its checks. */
export default function SourceShow({ page, domains: fed }: Readonly<{ page: SourcePage; domains: Domain[] }>) {
    const t = useConsoleMessages();
    const s = t.source;
    const format = useFormat();
    const n = format.number;
    const clock = format.moment;
    const { source, today } = page;
    const v2 = source.channel === 'v2';
    setLayoutProps({ crumbs: [{ title: t.sources.title, href: '/sources' }, { title: source.name }] });

    const domains = source.domains.length === 0 ? s.noDomain : source.domains.join(', ');
    const line =
        source.admission.kind === 'registered_sender'
            ? s.lineV2(source.admission.facility, domains)
            : s.lineFhir(source.admission.issuer, domains);
    const lag = source.lag_seconds === undefined ? null : format.duration(source.lag_seconds);
    const note = [
        source.last_activity === undefined
            ? s.noMessage[source.channel]
            : source.health === 'slow' && lag !== null
              ? s.behindNote(lag, clock(source.last_activity))
              : source.health === 'quiet'
                ? s.silentNote(clock(source.last_activity))
                : s.lastNote(clock(source.last_activity)),
        ...(v2 ? [today.last_rejected ? s.rejectedAt(clock(today.last_rejected)) : s.nothingRejected] : []),
    ].join(' ');
    const total = today.hours.reduce((sum, hour) => sum + hour.accepted + (hour.rejected ?? 0), 0);
    const mix = today.events.map((event) => `${event.event} ${n(event.messages)}`).join(', ');
    const facts = [
        s.today(n(total)) + (mix === '' ? '' : ` ${s.events(mix)}`),
        ...(source.rejected_today === undefined ? [] : [s.rejectedToday(n(source.rejected_today))]),
        ...(today.usual_lag_seconds === undefined ? [] : [s.usualLag(format.duration(today.usual_lag_seconds))]),
    ].join(' · ');

    const admission: Definition[] = page.admission.map((setting) => ({
        id: setting.key,
        label: s.keys[setting.key] ?? setting.key,
        value: <span className="font-mono text-sm">{setting.value}</span>,
        aside: <SettingSourceBadge source={setting.origin} />,
    }));
    const checks: Definition[] = v2
        ? [
              {
                  id: 'acknowledgements',
                  label: s.acknowledgements,
                  value: lag ?? t.sources.none,
                  aside:
                      source.lag_seconds === undefined ? (
                          <StatusBadge tone="neutral">{t.sources.notMeasured}</StatusBadge>
                      ) : source.health === 'slow' ? (
                          <StatusBadge tone="warn">{s.delayed}</StatusBadge>
                      ) : (
                          <StatusBadge tone="ok">{s.onTime}</StatusBadge>
                      ),
              },
              {
                  id: 'unknown',
                  label: s.unknownIdentifiers,
                  value: today.unknown_identifiers ? s.countToday(n(today.unknown_identifiers)) : s.noneToday,
              },
              {
                  id: 'refusal',
                  label: s.lastRefusal,
                  value: today.last_rejected ? clock(today.last_rejected) : s.noRefusal,
              },
          ]
        : [{ id: 'kept', label: s.lastRefusal, value: s.notKept }];

    return (
        <>
            <Head title={source.name} />
            <PageHeader
                title={source.name}
                description={
                    <span className="flex flex-wrap items-center gap-2">
                        {source.health === 'slow' && lag !== null ? (
                            <StatusBadge tone="warn">{s.behind(lag)}</StatusBadge>
                        ) : (
                            <StatusBadge tone={healthTone[source.health]}>
                                {t.sources.healths[source.health]}
                            </StatusBadge>
                        )}
                        {line}
                    </span>
                }
                secondary={
                    fed.length === 0 ? undefined : (
                        <AppLink
                            href={fed.length === 1 ? `/domains/${fed[0]?.id}` : '/domains'}
                            className={buttonVariants({ variant: 'outline' })}
                        >
                            {fed.length === 1 ? s.openDomain : s.openDomains}
                        </AppLink>
                    )
                }
            />
            <div className="flex flex-col gap-1 text-sm">
                <p>{note}</p>
                <p className="text-muted-foreground">{facts}</p>
            </div>
            <ChartCard
                title={s.perHour}
                data={today.hours.map((hour) => ({
                    hour: hour.hour,
                    accepted: hour.accepted,
                    ...(v2 ? { rejected: hour.rejected ?? 0 } : {}),
                }))}
                xKey="hour"
                series={[
                    { key: 'accepted', label: s.accepted },
                    ...(v2 ? [{ key: 'rejected', label: s.rejected }] : []),
                ]}
                summary={s.perHourSummary(n(total))}
                formatX={format.shortTime}
            />
            <div className="grid gap-4 xl:grid-cols-[2fr_1fr]">
                <Card>
                    <CardHeader>
                        <h2 className="text-base font-semibold">{s.recent}</h2>
                    </CardHeader>
                    <CardContent>
                        {page.messages.length === 0 ? (
                            <p className="text-sm text-muted-foreground">{s.noMessages}</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>{s.time}</TableHead>
                                        <TableHead>{v2 ? s.event : s.action}</TableHead>
                                        {v2 ? <TableHead>{s.controlId}</TableHead> : null}
                                        <TableHead>{s.outcome}</TableHead>
                                        <TableHead>{s.person}</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {page.messages.map((message, index) => (
                                        <TableRow key={`${message.at}-${message.control_id ?? index}`}>
                                            <TableCell oneLine className="tabular-nums">
                                                {format.time(message.at)}
                                            </TableCell>
                                            <TableCell>
                                                {v2
                                                    ? (message.event ?? t.sources.none)
                                                    : (s.actions[message.action] ?? message.action)}
                                            </TableCell>
                                            {v2 ? (
                                                <TableCell className="font-mono text-xs">
                                                    {message.control_id}
                                                </TableCell>
                                            ) : null}
                                            <TableCell>
                                                <div className="flex flex-col gap-0.5">
                                                    <StatusBadge tone={outcomeTone(message)}>
                                                        {s.outcomes[message.outcome] ?? message.outcome}
                                                    </StatusBadge>
                                                    {message.error ? (
                                                        <span className="text-xs text-muted-foreground">
                                                            {s.errors[message.error] ?? s.errorCode(message.error)}
                                                        </span>
                                                    ) : null}
                                                </div>
                                            </TableCell>
                                            <TableCell oneLine>
                                                {message.person ? (
                                                    <AppLink
                                                        href={`/persons/${message.person}`}
                                                        className="font-mono text-xs underline"
                                                    >
                                                        {shortId(message.person)}
                                                    </AppLink>
                                                ) : (
                                                    <span className="text-muted-foreground">{s.noPerson}</span>
                                                )}
                                            </TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                    </CardContent>
                </Card>
                <div className="flex flex-col gap-4">
                    <Card>
                        <CardHeader>
                            <h2 className="text-base font-semibold">{s.admission}</h2>
                        </CardHeader>
                        <CardContent>
                            <DefinitionList items={admission} />
                        </CardContent>
                    </Card>
                    <Card>
                        <CardHeader>
                            <h2 className="text-base font-semibold">{s.checks}</h2>
                        </CardHeader>
                        <CardContent>
                            <DefinitionList items={checks} />
                        </CardContent>
                    </Card>
                </div>
            </div>
        </>
    );
}
