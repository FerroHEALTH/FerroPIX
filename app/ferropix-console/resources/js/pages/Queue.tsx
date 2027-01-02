// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    DataTable,
    DataTableFacet,
    EmptyState,
    PageHeader,
    PersonSummary,
    Sheet,
    SheetContent,
    SheetDescription,
    SheetHeader,
    SheetTitle,
    StatusBadge,
    buttonVariants,
    isSingleKey,
    useFormat,
    type DataTableColumn,
    type PageSize,
} from '@ferrohealth/ui';
import { Head, router, setLayoutProps } from '@inertiajs/react';
import { CheckCheckIcon, GitCompareIcon } from 'lucide-react';
import { useEffect, useRef } from 'react';

import { FieldTable } from '@/components/pair/compare';
import { DecisionBar, shortId } from '@/components/pair/decide';
import { PairNotices } from '@/components/pair/notices';
import { RowDeaths } from '@/components/pair/past';
import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import type { Domains } from '@/types/domain';
import type { Grade } from '@/types/overview';
import { isWaiting, type Decided, type Pair, type PairRow, type Pairs } from '@/types/pair';

type Filters = { grade?: Grade; domain?: string; days?: number; deferred: boolean; page: number; size: PageSize };

const grades: readonly Grade[] = ['certain', 'probable', 'possible', 'certainly-not'];

const waits = [7, 14, 30] as const;

const statusTones = {
    open: 'info',
    linked: 'ok',
    'not-a-match': 'neutral',
    deferred: 'warn',
    withdrawn: 'neutral',
} as const;

/** The query string of `filters`, with the pair `pair` open beside the list. */
function queryOf(filters: Filters, pair?: string): Record<string, string> {
    const query: Record<string, string> = {};
    if (filters.grade) query.grade = filters.grade;
    if (filters.domain) query.domain = filters.domain;
    if (filters.days) query.days = String(filters.days);
    if (filters.deferred) query.deferred = 'true';
    if (filters.page > 1) query.page = String(filters.page);
    if (filters.size !== 50) query.size = String(filters.size);
    if (pair) query.pair = pair;
    return query;
}

/** The address of the queue under `filters`, with `pair` open. */
function queueHref(filters: Filters, pair?: string): string {
    const query = new URLSearchParams(queryOf(filters, pair)).toString();
    return query === '' ? '/queue' : `/queue?${query}`;
}

/** The pair open beside the list: its fields side by side and the decision. */
function Peek({ pair, filters }: Readonly<{ pair: Pair; filters: Filters }>) {
    const t = useConsoleMessages();
    const q = t.queue;
    const format = useFormat();
    // The first link stands under the fields, so a panel that focuses it opens past the notices on a phone.
    const title = useRef<HTMLHeadingElement>(null);
    const close = () => router.get('/queue', queryOf(filters), { preserveState: true, preserveScroll: true });
    const onDecided = (decided: Decided) =>
        router.get('/queue', queryOf(filters, decided.next), { preserveScroll: true });
    return (
        <Sheet open onOpenChange={(open) => (open ? undefined : close())}>
            <SheetContent size="xl" className="gap-0 data-[side=right]:w-full" initialFocus={title}>
                <SheetHeader>
                    <SheetTitle ref={title} tabIndex={-1} className="outline-none">
                        {q.peekTitle(shortId(pair.id))}
                    </SheetTitle>
                    <SheetDescription>
                        {q.peekLine(format.number(Math.round(pair.score * 100)), t.grades[pair.grade].toLowerCase())}
                    </SheetDescription>
                </SheetHeader>
                <div className="flex flex-col gap-4 overflow-y-auto px-4 pb-4 *:shrink-0">
                    <PairNotices pair={pair} />
                    <FieldTable pair={pair} compact />
                    <AppLink
                        href={`/pairs/${pair.id}`}
                        className={buttonVariants({ variant: 'outline', className: 'self-start' })}
                    >
                        <GitCompareIcon aria-hidden="true" />
                        {q.full}
                    </AppLink>
                    {isWaiting(pair) ? <DecisionBar pair={pair} onDecided={onDecided} /> : null}
                </div>
            </SheetContent>
        </Sheet>
    );
}

/** The pair links of the list, in the order the rows show them. */
function pairLinks(): HTMLAnchorElement[] {
    return [...document.querySelectorAll<HTMLAnchorElement>('a[data-pair]')];
}

/** `j` and `k` move along the list, Enter opens the pair, `x` closes it. */
function useQueueKeys(filters: Filters, open: boolean) {
    useEffect(() => {
        const onKey = (event: KeyboardEvent) => {
            if (!isSingleKey(event)) {
                return;
            }
            if (event.key === 'x' && open) {
                event.preventDefault();
                router.get('/queue', queryOf(filters), { preserveState: true, preserveScroll: true });
                return;
            }
            if ((event.key !== 'j' && event.key !== 'k') || open) {
                return;
            }
            event.preventDefault();
            const links = pairLinks();
            const at = links.findIndex((link) => link === document.activeElement);
            const step = event.key === 'j' ? 1 : -1;
            const next = at === -1 ? (step === 1 ? 0 : links.length - 1) : at + step;
            links[Math.min(Math.max(next, 0), links.length - 1)]?.focus();
        };
        window.addEventListener('keydown', onKey);
        return () => window.removeEventListener('keydown', onKey);
    }, [filters, open]);
}

/** The review queue: the open pairs, likeliest and oldest first, and one pair beside them. */
export default function Queue({
    candidates,
    filters,
    domains,
    pair,
}: Readonly<{ candidates: Pairs; filters: Filters; domains: Domains; pair: Pair | null }>) {
    const t = useConsoleMessages();
    const q = t.queue;
    const format = useFormat();
    setLayoutProps({ crumbs: [{ title: q.title }] });
    useQueueKeys(filters, pair !== null);

    const visit = (next: Partial<Filters>) =>
        router.get('/queue', queryOf({ ...filters, ...next }), { preserveState: true });
    const filtered = Boolean(filters.grade ?? filters.domain ?? filters.days) || filters.deferred;
    const first = candidates.rows[0];

    const columns: DataTableColumn<PairRow>[] = [
        {
            id: 'pair',
            header: q.pair,
            enableSorting: false,
            meta: { oneLine: true },
            cell: ({ row }) => (
                <AppLink
                    href={queueHref(filters, row.original.id)}
                    data-pair={row.original.id}
                    className="font-mono underline"
                >
                    {shortId(row.original.id)}
                </AppLink>
            ),
        },
        {
            id: 'person',
            meta: { phone: 'under' },
            header: q.person,
            enableSorting: false,
            cell: ({ row }) => {
                const summary = row.original.a.summary;
                return (
                    <>
                        <RowDeaths row={row.original} />
                        <PersonSummary
                            name={summary.name ?? q.unnamed}
                            birthDate={summary.birth_date ? format.date(summary.birth_date) : q.noBirthDate}
                            sex={sexWord(t, summary.gender)}
                        />
                    </>
                );
            },
        },
        {
            id: 'sources',
            meta: { phone: 'under' },
            header: q.sources,
            enableSorting: false,
            cell: ({ row }) => `${row.original.a.domain.name} · ${row.original.b.domain.name}`,
        },
        {
            id: 'score',
            meta: { oneLine: true, phone: 'under' },
            header: q.score,
            enableSorting: false,
            cell: ({ row }) => (
                <span className="flex items-center gap-2">
                    <span className="tabular-nums">{format.number(Math.round(row.original.score * 100))}</span>
                    <StatusBadge tone="neutral">{t.grades[row.original.grade]}</StatusBadge>
                </span>
            ),
        },
        {
            id: 'waiting',
            meta: { oneLine: true, phone: 'hide' },
            header: q.waiting,
            enableSorting: false,
            cell: ({ row }) => format.moment(row.original.created_at),
        },
        {
            id: 'status',
            meta: { oneLine: true, phone: 'hide' },
            header: q.status,
            enableSorting: false,
            cell: ({ row }) => (
                <span className="flex items-center gap-2">
                    <StatusBadge tone={statusTones[row.original.status]}>
                        {row.original.deferred_until
                            ? `${q.statuses[row.original.status]} ${q.until(format.date(row.original.deferred_until))}`
                            : q.statuses[row.original.status]}
                    </StatusBadge>
                    {row.original.changed ? <StatusBadge tone="warn">{q.changed}</StatusBadge> : null}
                </span>
            ),
        },
    ];

    const header = (
        <PageHeader
            title={q.title}
            description={filters.deferred ? q.deferredDescription : q.description}
            primary={
                first && !filters.deferred ? (
                    <AppLink href={`/pairs/${first.id}`} className={buttonVariants()}>
                        <GitCompareIcon aria-hidden="true" />
                        {q.next}
                    </AppLink>
                ) : undefined
            }
        />
    );

    if (candidates.total === 0 && !filtered) {
        return (
            <>
                <Head title={q.title} />
                {header}
                <EmptyState
                    icon={<CheckCheckIcon aria-hidden="true" />}
                    title={q.emptyTitle}
                    description={
                        candidates.last_decision_at
                            ? q.emptyLast(format.moment(candidates.last_decision_at))
                            : q.emptyNever
                    }
                    action={
                        <AppLink href="/" className={buttonVariants({ variant: 'outline' })}>
                            {q.overview}
                        </AppLink>
                    }
                />
            </>
        );
    }

    return (
        <>
            <Head title={q.title} />
            {header}
            <DataTable
                caption={q.caption(format.number(candidates.total))}
                columns={columns}
                rows={candidates.rows}
                rowId={(row) => row.id}
                page={{ index: filters.page - 1, size: filters.size, total: candidates.total }}
                sorting={[]}
                onSortingChange={() => undefined}
                onPageChange={({ index, size }) => visit({ page: index + 1, size })}
                empty={
                    <div className="flex flex-col items-center gap-2 py-8 text-center">
                        <GitCompareIcon aria-hidden="true" className="size-6 text-muted-foreground" />
                        <p className="font-medium">{q.noneFound}</p>
                    </div>
                }
                filters={
                    <div className="flex flex-wrap items-center gap-2">
                        <DataTableFacet
                            title={q.show}
                            options={[
                                { value: 'open', label: q.open },
                                { value: 'deferred', label: q.deferred },
                            ]}
                            selected={[filters.deferred ? 'deferred' : 'open']}
                            onChange={(selected) => visit({ deferred: selected.at(-1) === 'deferred', page: 1 })}
                            clearLabel={q.clear}
                        />
                        <DataTableFacet
                            title={q.grade}
                            options={grades.map((grade) => ({ value: grade, label: t.grades[grade] }))}
                            selected={filters.grade ? [filters.grade] : []}
                            onChange={(selected) => visit({ grade: selected.at(-1) as Grade | undefined, page: 1 })}
                            clearLabel={q.clear}
                        />
                        <DataTableFacet
                            title={q.source}
                            options={domains.domains
                                .filter((domain) => !domain.retired_at)
                                .map((domain) => ({ value: domain.system, label: domain.name }))}
                            selected={filters.domain ? [filters.domain] : []}
                            onChange={(selected) => visit({ domain: selected.at(-1), page: 1 })}
                            clearLabel={q.clear}
                        />
                        <DataTableFacet
                            title={q.waiting}
                            options={waits.map((days) => ({ value: String(days), label: q.days(days) }))}
                            selected={filters.days ? [String(filters.days)] : []}
                            onChange={(selected) => {
                                const days = selected.at(-1);
                                visit({ days: days ? Number(days) : undefined, page: 1 });
                            }}
                            clearLabel={q.clear}
                        />
                    </div>
                }
            />
            {pair ? <Peek pair={pair} filters={filters} /> : null}
        </>
    );
}
