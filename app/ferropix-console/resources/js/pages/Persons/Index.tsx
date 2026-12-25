// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Button,
    DataTable,
    DataTableFacet,
    Input,
    PageHeader,
    PersonSummary,
    StatusBadge,
    buttonVariants,
    useFormat,
    type DataTableColumn,
    type PageSize,
} from '@ferrohealth/ui';
import { Head, router, setLayoutProps } from '@inertiajs/react';
import { SearchIcon, UsersIcon } from 'lucide-react';
import { useState, type FormEvent } from 'react';
import { personIdPrefix } from '@/lib/person';

import { useConsoleMessages } from '@/lang';
import { sexWord } from '@/lib/words';
import type { Domains } from '@/types/domain';
import type { PersonRow, PersonState, Persons } from '@/types/person';

type Filters = {
    state?: PersonState;
    domain?: string;
    two_numbers: boolean;
    shared_number?: string;
    page: number;
    size: PageSize;
};

const tones = { active: 'ok', inactive: 'neutral', merged: 'info' } as const;

/** Every person FerroPIX knows, latest change first; a typed name or id prefix posts. */
export default function PersonsIndex({
    persons,
    filters,
    filtered,
    domains,
}: Readonly<{ persons: Persons; filters: Filters; filtered: boolean; domains: Domains }>) {
    const t = useConsoleMessages();
    const p = t.persons;
    const format = useFormat();
    const [text, setText] = useState('');
    setLayoutProps({ crumbs: [{ title: p.title }] });

    const narrowed =
        filtered || filters.two_numbers || Boolean(filters.state ?? filters.domain ?? filters.shared_number);
    const visit = (next: Partial<Filters>) => {
        const wanted = { ...filters, ...next };
        const data = {
            state: wanted.state ?? '',
            domain: wanted.domain ?? '',
            two_numbers: String(wanted.two_numbers),
            shared_number: wanted.shared_number ?? '',
            page: String(wanted.page),
            size: String(wanted.size),
        };
        if (filtered && text.trim() !== '') {
            router.post('/persons', { ...data, text }, { preserveState: true });
        } else {
            router.get('/persons', data, { preserveState: true });
        }
    };
    const submit = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (text.trim() === '') {
            router.get('/persons');
        } else {
            router.post(
                '/persons',
                {
                    text,
                    state: filters.state ?? '',
                    domain: filters.domain ?? '',
                    two_numbers: String(filters.two_numbers),
                    shared_number: filters.shared_number ?? '',
                    page: '1',
                    size: String(filters.size),
                },
                { preserveState: true },
            );
        }
    };

    const columns: DataTableColumn<PersonRow>[] = [
        {
            id: 'person',
            header: p.person,
            enableSorting: false,
            cell: ({ row }) => (
                <PersonSummary
                    name={row.original.summary.name ?? p.unnamed}
                    birthDate={
                        row.original.summary.birth_date ? format.date(row.original.summary.birth_date) : p.noBirthDate
                    }
                    sex={sexWord(t, row.original.summary.gender)}
                    id={personIdPrefix(row.original.id)}
                    href={`/persons/${row.original.id}`}
                />
            ),
        },
        {
            id: 'records',
            meta: { oneLine: true, phone: 'hide' },
            header: p.records,
            enableSorting: false,
            cell: ({ row }) => <span className="tabular-nums">{format.number(row.original.records)}</span>,
        },
        {
            id: 'sources',
            meta: { phone: 'hide' },
            header: p.sources,
            enableSorting: false,
            cell: ({ row }) =>
                row.original.domains.length === 0 ? (
                    <span className="text-muted-foreground">{p.none}</span>
                ) : (
                    row.original.domains.map((domain) => domain.name).join(', ')
                ),
        },
        {
            id: 'state',
            meta: { oneLine: true, phone: 'under' },
            header: p.state,
            enableSorting: false,
            cell: ({ row }) => (
                <StatusBadge tone={tones[row.original.state]}>{p.states[row.original.state]}</StatusBadge>
            ),
        },
        {
            id: 'changed',
            meta: { oneLine: true, phone: 'hide' },
            header: p.changed,
            enableSorting: false,
            cell: ({ row }) => format.moment(row.original.changed_at),
        },
    ];

    return (
        <>
            <Head title={p.title} />
            <PageHeader
                title={p.title}
                description={p.description}
                primary={
                    <AppLink href="/search" className={buttonVariants()}>
                        <SearchIcon aria-hidden="true" />
                        {p.find}
                    </AppLink>
                }
            />
            <DataTable
                caption={p.caption(format.number(persons.total))}
                columns={columns}
                rows={persons.rows}
                rowId={(row) => row.id}
                page={{ index: filters.page - 1, size: filters.size, total: persons.total }}
                sorting={[]}
                onSortingChange={() => undefined}
                onPageChange={({ index, size }) => visit({ page: index + 1, size })}
                empty={
                    <div className="flex flex-col items-center gap-2 py-8 text-center">
                        <UsersIcon aria-hidden="true" className="size-6 text-muted-foreground" />
                        <p className="font-medium">{narrowed ? p.noneFound : p.empty}</p>
                    </div>
                }
                filters={
                    <div className="flex flex-wrap items-center gap-2">
                        <form onSubmit={submit} className="flex items-center gap-2" role="search">
                            <Input
                                aria-label={p.filter}
                                placeholder={p.filter}
                                value={text}
                                onChange={(event) => setText(event.target.value)}
                                className="w-72"
                                autoComplete="off"
                            />
                            <Button type="submit" variant="outline" size="sm">
                                {p.apply}
                            </Button>
                        </form>
                        <DataTableFacet
                            title={p.source}
                            options={domains.domains
                                .filter((domain) => !domain.retired_at)
                                .map((domain) => ({ value: domain.system, label: domain.name }))}
                            selected={filters.domain ? [filters.domain] : []}
                            onChange={(selected) => visit({ domain: selected.at(-1), page: 1 })}
                            clearLabel={p.clear}
                        />
                        <DataTableFacet
                            title={p.state}
                            options={(['active', 'inactive', 'merged'] as const).map((state) => ({
                                value: state,
                                label: p.states[state],
                            }))}
                            selected={filters.state ? [filters.state] : []}
                            onChange={(selected) =>
                                visit({ state: selected.at(-1) as PersonState | undefined, page: 1 })
                            }
                            clearLabel={p.clear}
                        />
                        <DataTableFacet
                            title={p.numbers}
                            options={[
                                { value: 'two', label: p.twoNumbers },
                                ...(filters.shared_number ? [{ value: 'shared', label: p.sharedNumber }] : []),
                            ]}
                            selected={[
                                ...(filters.two_numbers ? ['two'] : []),
                                ...(filters.shared_number ? ['shared'] : []),
                            ]}
                            onChange={(selected) =>
                                visit({
                                    two_numbers: selected.includes('two'),
                                    shared_number: selected.includes('shared') ? filters.shared_number : undefined,
                                    page: 1,
                                })
                            }
                            clearLabel={p.clear}
                        />
                    </div>
                }
            />
        </>
    );
}
