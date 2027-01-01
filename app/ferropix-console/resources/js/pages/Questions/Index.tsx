// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Card,
    CardContent,
    CardHeader,
    CardTitle,
    DataTable,
    DataTableFacet,
    EmptyState,
    PageHeader,
    PersonSummary,
    StatusBadge,
    useFormat,
    type DataTableColumn,
    type PageSize,
} from '@ferrohealth/ui';
import { Head, router, setLayoutProps } from '@inertiajs/react';
import { CheckCheckIcon, UserSearchIcon } from 'lucide-react';

import { shortId } from '@/components/pair/decide';
import { AnsweredWhose, WhoseQuestions } from '@/components/pseudonym/questions';
import { DeathBadge, LivesBadge } from '@/components/question/death';
import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import type { Summary } from '@/types/person';
import type { PseudonymQuestions } from '@/types/pseudonym';
import type { QuestionRow, Questions } from '@/types/question';

type Filters = { answered: boolean; page: number; size: PageSize };

/** The query string of `filters`. */
function queryOf(filters: Filters): Record<string, string> {
    const query: Record<string, string> = {};
    if (filters.answered) query.answered = 'true';
    if (filters.page > 1) query.page = String(filters.page);
    if (filters.size !== 50) query.size = String(filters.size);
    return query;
}

/**
 * The messages that may be about another patient: the open ones, oldest first, or the answered ones. The open
 * questions about whose results are filed under a pseudonym stand above them, below the deaths alone.
 */
export default function Index({
    questions,
    pseudonyms,
    filters,
}: Readonly<{ questions: Questions; pseudonyms: PseudonymQuestions; filters: Filters & { asked: boolean } }>) {
    const t = useConsoleMessages();
    const q = t.questions;
    const format = useFormat();
    setLayoutProps({ crumbs: [{ title: q.title }] });

    const visit = (next: Partial<Filters>) =>
        router.get('/questions', queryOf({ ...filters, ...next }), { preserveState: true });
    const person = (summary: Summary) => (
        <PersonSummary
            name={summary.name ?? t.queue.unnamed}
            birthDate={summary.birth_date ? format.date(summary.birth_date) : t.queue.noBirthDate}
            sex={sexWord(t, summary.gender)}
        />
    );
    const said: DataTableColumn<QuestionRow> = {
        id: 'said',
        meta: { phone: 'under' },
        header: q.said,
        enableSorting: false,
        cell: ({ row }) =>
            row.original.said ? (
                <span className="flex flex-col items-start gap-1">
                    {person(row.original.said)}
                    <DeathBadge death={row.original.death} />
                    <LivesBadge lives={row.original.lives} />
                    {row.original.whose ? <StatusBadge tone="neutral">{q.whose}</StatusBadge> : null}
                    {row.original.joined ? <StatusBadge tone="neutral">{q.joined}</StatusBadge> : null}
                    {row.original.passed ? <StatusBadge tone="neutral">{q.passed}</StatusBadge> : null}
                </span>
            ) : null,
    };
    const state: DataTableColumn<QuestionRow> = {
        id: 'state',
        meta: { oneLine: true, phone: 'under' },
        header: q.state,
        enableSorting: false,
        cell: ({ row }) => <StatusBadge tone="neutral">{q.states[row.original.state]}</StatusBadge>,
    };
    const columns: DataTableColumn<QuestionRow>[] = [
        {
            id: 'question',
            header: q.question,
            enableSorting: false,
            meta: { oneLine: true },
            cell: ({ row }) => (
                <AppLink href={`/questions/${row.original.id}`} className="font-mono underline">
                    {shortId(row.original.id)}
                </AppLink>
            ),
        },
        {
            id: 'held',
            meta: { phone: 'under' },
            header: q.held,
            enableSorting: false,
            cell: ({ row }) => person(row.original.held),
        },
        filters.answered ? state : said,
        {
            id: 'source',
            meta: { phone: 'under' },
            header: q.source,
            enableSorting: false,
            cell: ({ row }) => row.original.domain.name,
        },
        {
            id: 'asked',
            meta: { oneLine: true, phone: 'hide' },
            header: filters.answered ? q.answered : q.asked,
            enableSorting: false,
            cell: ({ row }) => format.moment(row.original.answered_at ?? row.original.asked_at),
        },
        {
            id: 'times',
            meta: { oneLine: true, phone: 'hide' },
            header: q.times,
            enableSorting: false,
            cell: ({ row }) => <span className="tabular-nums">{format.number(row.original.times)}</span>,
        },
    ];

    const description = filters.answered ? q.answeredDescription : q.description;
    const deaths = pseudonyms.rows.length > 0 ? <Deaths rows={questions.rows.filter((row) => row.death)} /> : null;
    // The question an act has just left comes first, with its answer in sight on a phone too.
    return (
        <>
            <Head title={q.title} />
            <PageHeader title={q.title} description={filters.asked ? undefined : description} />
            {filters.asked ? null : deaths}
            <WhoseQuestions questions={pseudonyms} asked={filters.asked} />
            {filters.asked ? deaths : null}
            <AnsweredWhose rows={filters.answered ? pseudonyms.answered : []} />
            <DataTable
                caption={q.caption(format.number(questions.total))}
                columns={columns}
                rows={questions.rows}
                rowId={(row) => row.id}
                page={{ index: filters.page - 1, size: filters.size, total: questions.total }}
                sorting={[]}
                onSortingChange={() => undefined}
                onPageChange={({ index, size }) => visit({ page: index + 1, size })}
                empty={
                    filters.answered ? (
                        <div className="flex flex-col items-center gap-2 py-8 text-center">
                            <UserSearchIcon aria-hidden="true" className="size-6 text-muted-foreground" />
                            <p className="font-medium">{q.noneFound}</p>
                        </div>
                    ) : (
                        <EmptyState
                            icon={<CheckCheckIcon aria-hidden="true" />}
                            title={q.emptyTitle}
                            description={q.emptyText}
                        />
                    )
                }
                filters={
                    <DataTableFacet
                        title={q.show}
                        options={[
                            { value: 'open', label: q.open },
                            { value: 'answered', label: q.answered },
                        ]}
                        selected={[filters.answered ? 'answered' : 'open']}
                        onChange={(selected) => visit({ answered: selected.at(-1) === 'answered', page: 1 })}
                        clearLabel={q.clear}
                    />
                }
            />
        </>
    );
}

/** The messages that report a death, above the questions about pseudonyms; none draws nothing. */
function Deaths({ rows }: Readonly<{ rows: QuestionRow[] }>) {
    const t = useConsoleMessages();
    if (rows.length === 0) return null;
    return (
        <Card>
            <CardHeader>
                <CardTitle>{t.whose.deaths}</CardTitle>
            </CardHeader>
            <CardContent>
                <ul className="divide-y">
                    {rows.map((row) => (
                        <li key={row.id} className="flex flex-wrap items-center gap-3 py-3 first:pt-0 last:pb-0">
                            <AppLink href={`/questions/${row.id}`} className="underline">
                                {row.said?.name ?? t.queue.unnamed}
                            </AppLink>
                            <DeathBadge death={row.death} />
                        </li>
                    ))}
                </ul>
            </CardContent>
        </Card>
    );
}
