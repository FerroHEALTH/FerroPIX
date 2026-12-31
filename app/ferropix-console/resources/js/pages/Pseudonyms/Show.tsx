// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Button,
    Card,
    CardContent,
    CardHeader,
    CardTitle,
    DefinitionList,
    PageHeader,
    SettingSourceBadge,
    StatCards,
    StatusBadge,
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow,
    useFormat,
} from '@ferrohealth/ui';
import { Head, setLayoutProps, usePage } from '@inertiajs/react';
import { useState } from 'react';

import { ChangeSheet } from '@/components/pseudonym/change';
import { ResolveDialog } from '@/components/pseudonym/resolve';
import { useConsoleMessages } from '@/lang';
import { systemText } from '@/lib/registry';
import type { PseudonymDomainPage } from '@/types/pseudonym';

/** One pseudonymisation domain: its counts, its details and its latest resolutions, never a pseudonym. */
export default function PseudonymShow({ page }: Readonly<{ page: PseudonymDomainPage }>) {
    const t = useConsoleMessages();
    const p = t.pseudonymDomain;
    const format = useFormat();
    const n = format.number;
    const domain = page.domain;
    const [resolving, setResolving] = useState(false);
    const [changing, setChanging] = useState(false);
    const changeable = usePage().props.operator?.role === 'admin' && !domain.retired_at;
    setLayoutProps({ crumbs: [{ title: t.pseudonyms.title, href: '/pseudonym-domains' }, { title: domain.name }] });

    return (
        <>
            <Head title={domain.name} />
            <PageHeader
                title={domain.name}
                description={
                    <span className="flex flex-wrap items-center gap-2">
                        {domain.retired_at ? (
                            <StatusBadge tone="neutral">{t.pseudonyms.states.closed}</StatusBadge>
                        ) : (
                            <StatusBadge tone="ok">{t.pseudonyms.states.active}</StatusBadge>
                        )}
                        {domain.created_by === undefined ? <SettingSourceBadge source="file" /> : null}
                        {domain.consumer_client_ids.length > 0
                            ? p.line(domain.consumer_client_ids.join(', '))
                            : p.noRecipientLine}
                    </span>
                }
                secondary={
                    changeable ? (
                        <Button variant="outline" onClick={() => setChanging(true)}>
                            {p.change}
                        </Button>
                    ) : undefined
                }
                primary={
                    domain.retired_at ? undefined : (
                        <Button variant="outline" onClick={() => setResolving(true)}>
                            {t.pseudonyms.resolve}
                        </Button>
                    )
                }
            />
            <StatCards
                stats={[
                    {
                        id: 'pseudonyms',
                        label: p.pseudonyms,
                        value: n(domain.pseudonyms),
                        line: p.added(n(page.added_this_month)),
                    },
                    {
                        id: 'resolutions',
                        label: p.resolutions,
                        value: n(domain.resolutions_30d),
                        line: p.resolutionsLine,
                    },
                    {
                        id: 'repointed',
                        label: p.repointed,
                        value: n(page.repointed_this_month),
                        line: p.sinceMonth,
                    },
                ]}
            />
            <div className="grid gap-4 xl:grid-cols-[1fr_2fr]">
                <Card>
                    <CardHeader>
                        <CardTitle>{p.details}</CardTitle>
                    </CardHeader>
                    <CardContent>
                        <DefinitionList
                            items={[
                                {
                                    id: 'namespace',
                                    label: p.namespace,
                                    value: <span className="font-mono text-xs">{systemText(domain.namespace)}</span>,
                                },
                                {
                                    id: 'recipients',
                                    label: p.recipients,
                                    value: domain.consumer_client_ids.join(', ') || t.pseudonyms.noRecipient,
                                },
                                {
                                    id: 'readers',
                                    label: t.pseudonyms.readers,
                                    value: domain.reader_client_ids.join(', ') || t.pseudonyms.noRecipient,
                                },
                                {
                                    id: 'subscribers',
                                    label: t.pseudonyms.subscribers,
                                    value: domain.subscriber_client_ids.join(', ') || t.pseudonyms.noRecipient,
                                },
                                ...(page.subscribers_without.length > 0
                                    ? [
                                          {
                                              id: 'without',
                                              label: p.without,
                                              value: p.withoutValue(page.subscribers_without.join(', ')),
                                          },
                                      ]
                                    : []),
                                { id: 'form', label: p.form, value: p.formValue },
                                {
                                    id: 'created',
                                    label: p.created,
                                    value: domain.created_by
                                        ? p.createdBy(format.date(domain.created_at), domain.created_by)
                                        : format.date(domain.created_at),
                                },
                                { id: 'who', label: p.whoMayResolve, value: p.whoValue },
                            ]}
                        />
                    </CardContent>
                </Card>
                <Card>
                    <CardHeader>
                        <CardTitle>{p.latest}</CardTitle>
                    </CardHeader>
                    <CardContent className="flex flex-col gap-3">
                        {page.latest.length === 0 ? (
                            <p className="text-sm text-muted-foreground">{p.noResolutions}</p>
                        ) : (
                            <Table>
                                <TableHeader>
                                    <TableRow>
                                        <TableHead>{p.when}</TableHead>
                                        <TableHead>{p.by}</TableHead>
                                        <TableHead>{p.purpose}</TableHead>
                                    </TableRow>
                                </TableHeader>
                                <TableBody>
                                    {page.latest.map((entry, index) => (
                                        <TableRow key={`${entry.at}-${index}`}>
                                            <TableCell oneLine className="tabular-nums">
                                                {format.moment(entry.at)}
                                            </TableCell>
                                            <TableCell>{entry.actor}</TableCell>
                                            <TableCell>{entry.reason}</TableCell>
                                        </TableRow>
                                    ))}
                                </TableBody>
                            </Table>
                        )}
                        <AppLink href="/audit" className="text-sm underline">
                            {p.allInAudit}
                        </AppLink>
                    </CardContent>
                </Card>
            </div>
            {changeable ? <ChangeSheet domain={domain} open={changing} onOpenChange={setChanging} /> : null}
            <ResolveDialog domains={[domain]} open={resolving} onOpenChange={setResolving} />
        </>
    );
}
