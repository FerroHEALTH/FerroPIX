// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Button,
    DataTable,
    FieldError,
    Input,
    Label,
    PageHeader,
    Sheet,
    SheetContent,
    SheetDescription,
    SheetFooter,
    SheetHeader,
    SheetTitle,
    StatusBadge,
    Textarea,
    useFormat,
    type DataTableColumn,
    type PageSize,
} from '@ferrohealth/ui';
import { Head, router, setLayoutProps, usePage } from '@inertiajs/react';
import { KeyRoundIcon, PlusIcon } from 'lucide-react';
import { useState, type FormEvent } from 'react';

import { ResolveDialog } from '@/components/pseudonym/resolve';
import { useConsoleMessages } from '@/lang';
import { useRefusal } from '@/lib/refusal';
import type { PseudonymDomain } from '@/types/pseudonym';

/** "New pseudonym domain": a side sheet that adds a domain; the server takes it from an administrator alone. */
function NewDomainSheet({ open, onOpenChange }: Readonly<{ open: boolean; onOpenChange: (open: boolean) => void }>) {
    const p = useConsoleMessages().pseudonyms;
    const refusal = useRefusal();
    const [name, setName] = useState('');
    const [recipients, setRecipients] = useState('');
    const [readers, setReaders] = useState('');
    const [subscribers, setSubscribers] = useState('');
    const [namespace, setNamespace] = useState('');
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);
    const ready = name.trim() !== '' && namespace.trim() !== '' && !processing;
    const send = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (ready) {
            router.post(
                '/pseudonym-domains',
                { name, recipients, readers, subscribers, namespace, reason },
                { onStart: () => setProcessing(true), onFinish: () => setProcessing(false) },
            );
        }
    };
    return (
        <Sheet open={open} onOpenChange={onOpenChange}>
            <SheetContent size="lg" className="flex flex-col gap-4">
                <form onSubmit={send} className="flex h-full flex-col gap-4">
                    <SheetHeader>
                        <SheetTitle>{p.newTitle}</SheetTitle>
                        <SheetDescription>{p.newLine}</SheetDescription>
                    </SheetHeader>
                    <div className="flex flex-col gap-4 px-4">
                        <div className="grid gap-2">
                            <Label htmlFor="pseudonym-domain-name">{p.name}</Label>
                            <Input
                                id="pseudonym-domain-name"
                                value={name}
                                onChange={(event) => setName(event.target.value)}
                                autoComplete="off"
                                required
                            />
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="pseudonym-domain-recipients">{p.recipients}</Label>
                            <Textarea
                                id="pseudonym-domain-recipients"
                                value={recipients}
                                onChange={(event) => setRecipients(event.target.value)}
                                autoComplete="off"
                                aria-describedby="pseudonym-domain-recipients-hint"
                            />
                            <p id="pseudonym-domain-recipients-hint" className="text-sm text-muted-foreground">
                                {p.recipientsHint}
                            </p>
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="pseudonym-domain-readers">{p.readers}</Label>
                            <Textarea
                                id="pseudonym-domain-readers"
                                value={readers}
                                onChange={(event) => setReaders(event.target.value)}
                                autoComplete="off"
                                aria-describedby="pseudonym-domain-readers-hint"
                            />
                            <p id="pseudonym-domain-readers-hint" className="text-sm text-muted-foreground">
                                {p.readersHint}
                            </p>
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="pseudonym-domain-subscribers">{p.subscribers}</Label>
                            <Textarea
                                id="pseudonym-domain-subscribers"
                                value={subscribers}
                                onChange={(event) => setSubscribers(event.target.value)}
                                autoComplete="off"
                                aria-describedby="pseudonym-domain-subscribers-hint"
                            />
                            <p id="pseudonym-domain-subscribers-hint" className="text-sm text-muted-foreground">
                                {p.subscribersHint}
                            </p>
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="pseudonym-domain-namespace">{p.namespace}</Label>
                            <Input
                                id="pseudonym-domain-namespace"
                                value={namespace}
                                onChange={(event) => setNamespace(event.target.value)}
                                className="font-mono"
                                autoComplete="off"
                                required
                                aria-invalid={refusal('namespace') ? true : undefined}
                                aria-describedby="pseudonym-domain-namespace-refusal"
                            />
                            <p className="text-sm text-muted-foreground">{p.namespaceHint}</p>
                            <FieldError id="pseudonym-domain-namespace-refusal">{refusal('namespace')}</FieldError>
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="pseudonym-domain-reason">{p.reasonOptional}</Label>
                            <Textarea
                                id="pseudonym-domain-reason"
                                value={reason}
                                maxLength={500}
                                onChange={(event) => setReason(event.target.value)}
                                aria-invalid={refusal('reason') ? true : undefined}
                                aria-describedby="pseudonym-domain-reason-refusal"
                            />
                            <FieldError id="pseudonym-domain-reason-refusal">{refusal('reason')}</FieldError>
                        </div>
                        <FieldError>{refusal('form')}</FieldError>
                    </div>
                    <SheetFooter className="mt-auto">
                        <Button type="submit" disabled={!ready}>
                            {p.createDomain}
                        </Button>
                        <Button type="button" variant="outline" onClick={() => onOpenChange(false)}>
                            {p.cancel}
                        </Button>
                    </SheetFooter>
                </form>
            </SheetContent>
        </Sheet>
    );
}

/** Every pseudonymisation domain with its counts, and the way in to resolve a pseudonym. */
export default function PseudonymsIndex({ domains }: Readonly<{ domains: PseudonymDomain[] }>) {
    const t = useConsoleMessages();
    const p = t.pseudonyms;
    const format = useFormat();
    const n = format.number;
    const admin = usePage().props.operator?.role === 'admin';
    const [creating, setCreating] = useState(false);
    const [resolving, setResolving] = useState(false);
    const [page, setPage] = useState<{ index: number; size: PageSize }>({ index: 0, size: 25 });
    setLayoutProps({ crumbs: [{ title: p.title }] });
    const rows = domains.slice(page.index * page.size, (page.index + 1) * page.size);

    const columns: DataTableColumn<PseudonymDomain>[] = [
        {
            id: 'namespace',
            header: p.namespace,
            enableSorting: false,
            cell: ({ row }) => (
                <AppLink href={`/pseudonym-domains/${row.original.id}`} className="font-medium underline">
                    {row.original.name}
                </AppLink>
            ),
        },
        {
            id: 'recipients',
            meta: { phone: 'hide' },
            header: p.recipients,
            enableSorting: false,
            cell: ({ row }) =>
                row.original.consumer_client_ids.length === 0 ? (
                    <span className="text-muted-foreground">{p.noRecipient}</span>
                ) : (
                    row.original.consumer_client_ids.join(', ')
                ),
        },
        {
            id: 'pseudonyms',
            meta: { oneLine: true, phone: 'under' },
            header: p.pseudonyms,
            enableSorting: false,
            cell: ({ row }) => <span className="tabular-nums">{n(row.original.pseudonyms)}</span>,
        },
        {
            id: 'resolutions',
            meta: { oneLine: true, phone: 'hide' },
            header: p.resolutions,
            enableSorting: false,
            cell: ({ row }) => <span className="tabular-nums">{n(row.original.resolutions_30d)}</span>,
        },
        {
            id: 'created',
            meta: { oneLine: true, phone: 'hide' },
            header: p.created,
            enableSorting: false,
            cell: ({ row }) => format.date(row.original.created_at),
        },
        {
            id: 'state',
            meta: { oneLine: true, phone: 'under' },
            header: p.state,
            enableSorting: false,
            cell: ({ row }) =>
                row.original.retired_at ? (
                    <StatusBadge tone="neutral">{p.states.closed}</StatusBadge>
                ) : (
                    <StatusBadge tone="ok">{p.states.active}</StatusBadge>
                ),
        },
    ];

    return (
        <>
            <Head title={p.title} />
            <PageHeader
                title={p.title}
                description={p.description}
                primary={
                    admin ? (
                        <Button onClick={() => setCreating(true)}>
                            <PlusIcon aria-hidden="true" />
                            {p.create}
                        </Button>
                    ) : undefined
                }
                secondary={
                    <Button variant="outline" onClick={() => setResolving(true)} disabled={domains.length === 0}>
                        {p.resolve}
                    </Button>
                }
            />
            <DataTable
                caption={p.title}
                columns={columns}
                rows={rows}
                rowId={(row) => row.id}
                page={{ ...page, total: domains.length }}
                sorting={[]}
                onSortingChange={() => undefined}
                onPageChange={setPage}
                rowActions={(row) => [{ id: 'open', label: p.open, href: `/pseudonym-domains/${row.id}` }]}
                empty={
                    <div className="flex flex-col items-center gap-2 py-8 text-center">
                        <KeyRoundIcon aria-hidden="true" className="size-6 text-muted-foreground" />
                        <p className="font-medium">{p.empty}</p>
                    </div>
                }
            />
            {admin ? <NewDomainSheet open={creating} onOpenChange={setCreating} /> : null}
            <ResolveDialog domains={domains} open={resolving} onOpenChange={setResolving} />
        </>
    );
}
