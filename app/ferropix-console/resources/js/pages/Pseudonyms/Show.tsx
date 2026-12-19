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
import { Head, setLayoutProps } from '@inertiajs/react';
import { useState } from 'react';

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
                        {domain.consumer_client_id ? p.line(domain.consumer_client_id) : p.noRecipientLine}
                    </span>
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
                                    id: 'recipient',
                                    label: p.recipient,
                                    value: domain.consumer_client_id ?? t.pseudonyms.noRecipient,
                                },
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
                                            <TableCell className="whitespace-nowrap tabular-nums">
                                                {format.moment(entry.at)}
                                            </TableCell>
                                            <TableCell>{entry.actor}</TableCell>
                                            <TableCell className="whitespace-normal">{entry.reason}</TableCell>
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
            <ResolveDialog domains={[domain]} open={resolving} onOpenChange={setResolving} />
        </>
    );
}
