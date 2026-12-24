// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AuditTrail,
    Button,
    DataTableDateRange,
    DataTableFacet,
    Input,
    PageHeader,
    useFormat,
    type AuditEntry,
    type PageSize,
} from '@ferrohealth/ui';
import { Head, router, setLayoutProps, usePage } from '@inertiajs/react';
import { DownloadIcon, HistoryIcon } from 'lucide-react';
import { useEffect, useState, type FormEvent } from 'react';

import { shortId } from '@/components/pair/decide';
import { useConsoleMessages } from '@/lang';
import { csrfToken } from '@/lib/session';
import { shownZone } from '@/lib/zone';
import type { Action, Actions } from '@/types/console';

type Filters = {
    actor: string | null;
    kind: string | null;
    from: string | null;
    to: string | null;
    /** The time zone the server read the days in. */
    zone: string;
    page: number;
    size: PageSize;
};

/** The address fields of `filters`, each one it sets. */
function fields(filters: Filters): Record<string, string> {
    const set = Object.entries(filters).filter(([, value]) => value !== null && value !== '');
    return Object.fromEntries(set.map(([name, value]) => [name, String(value)]));
}

/** Every steward and system action, newest first, filtered and paged by the server. */
export default function Audit({
    actions,
    filters,
    filtered,
}: Readonly<{ actions: Actions; filters: Filters; filtered: boolean }>) {
    const t = useConsoleMessages();
    const a = t.audit;
    const format = useFormat();
    const zone = shownZone(usePage().props.preferences?.timeZone);
    const [person, setPerson] = useState('');
    setLayoutProps({ crumbs: [{ title: a.title }] });

    // The person id is posted, so it stays out of the address; the form keeps what was typed.
    const go = (wanted: Filters, typed: string) =>
        typed.trim() === ''
            ? router.get('/audit', fields({ ...wanted, zone }), { preserveState: true })
            : router.post('/audit', { ...fields({ ...wanted, zone }), person: typed.trim() }, { preserveState: true });
    // An address made in another time zone names other days than the ones shown here.
    const elsewhere = !filtered && filters.zone !== zone && Boolean(filters.from ?? filters.to);
    useEffect(() => {
        if (elsewhere) {
            router.get('/audit', fields({ ...filters, zone }), { preserveState: true, replace: true });
        }
    }, [elsewhere, filters, zone]);
    const visit = (next: Partial<Filters>) => go({ ...filters, page: 1, ...next }, filtered ? person : '');
    const submit = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        go({ ...filters, page: 1 }, person);
    };
    const subjects = (action: Action) =>
        [
            action.person ? { id: 'person', label: a.subject, value: <code>{action.person}</code> } : null,
            action.second_person
                ? { id: 'second-person', label: a.secondPerson, value: <code>{action.second_person}</code> }
                : null,
            action.record ? { id: 'record', label: a.record, value: <code>{action.record}</code> } : null,
            action.candidate ? { id: 'candidate', label: a.candidate, value: <code>{action.candidate}</code> } : null,
            action.merge ? { id: 'merge', label: a.merge, value: <code>{action.merge}</code> } : null,
            action.domain ? { id: 'domain', label: a.domain, value: <code>{action.domain}</code> } : null,
            action.pseudonym_domain
                ? { id: 'pseudonym-domain', label: a.pseudonymDomain, value: <code>{action.pseudonym_domain}</code> }
                : null,
        ].filter((detail) => detail !== null);
    // A link and a merge are a steward's or FerroPIX's own, so the trail says when it was FerroPIX.
    const actionWord = (action: Action) => {
        const word = t.actionKinds[action.kind] ?? action.kind;
        return action.by === 'system' ? a.bySystem(word) : word;
    };
    const entries: AuditEntry[] = actions.actions.map((action) => ({
        id: action.id,
        at: format.moment(action.at),
        actor: action.actor,
        action: actionWord(action),
        subject: action.person ? shortId(action.person) : undefined,
        subjectHref: action.person ? `/persons/${action.person}` : undefined,
        reason: action.reason,
        requestId: action.request_id ?? a.noRequest,
        details: subjects(action),
    }));
    const kinds = Object.keys(t.actionKinds);
    const actors = [...new Set(actions.actions.map((action) => action.actor))].sort();

    return (
        <>
            <Head title={a.title} />
            <PageHeader
                title={a.title}
                description={a.description}
                secondary={
                    <form method="post" action="/audit/export">
                        <input type="hidden" name="_token" value={csrfToken()} />
                        {filtered && person.trim() !== '' ? (
                            <input type="hidden" name="person" value={person.trim()} />
                        ) : null}
                        {Object.entries(fields({ ...filters, zone, page: 1 }))
                            .filter(([name]) => ['actor', 'kind', 'from', 'to', 'zone'].includes(name))
                            .map(([name, value]) => (
                                <input key={name} type="hidden" name={name} value={value} />
                            ))}
                        <Button type="submit" variant="outline">
                            <DownloadIcon aria-hidden="true" />
                            {a.export}
                        </Button>
                    </form>
                }
            />
            <AuditTrail
                entries={entries}
                page={{ index: filters.page - 1, size: filters.size, total: actions.total }}
                sorting={[]}
                onSortingChange={() => undefined}
                onPageChange={({ index, size }) => visit({ page: index + 1, size })}
                subjectLabel={a.subject}
                empty={
                    <div className="flex flex-col items-center gap-2 py-8 text-center">
                        <HistoryIcon aria-hidden="true" className="size-6 text-muted-foreground" />
                        <p className="font-medium">{a.empty}</p>
                    </div>
                }
                filters={
                    <div className="flex flex-wrap items-center gap-2">
                        <form onSubmit={submit} className="flex items-center gap-2" role="search">
                            <Input
                                aria-label={a.person}
                                placeholder={a.person}
                                value={person}
                                onChange={(event) => setPerson(event.target.value)}
                                className="w-72 font-mono"
                                autoComplete="off"
                            />
                            <Button type="submit" variant="outline" size="sm">
                                {a.apply}
                            </Button>
                        </form>
                        <DataTableFacet
                            title={a.actor}
                            options={(filters.actor && !actors.includes(filters.actor)
                                ? [filters.actor, ...actors]
                                : actors
                            ).map((actor) => ({ value: actor, label: actor }))}
                            selected={filters.actor ? [filters.actor] : []}
                            onChange={(selected) => visit({ actor: selected.at(-1) ?? null })}
                            clearLabel={a.clear}
                        />
                        <DataTableFacet
                            title={a.action}
                            options={kinds.map((kind) => ({ value: kind, label: t.actionKinds[kind] ?? kind }))}
                            selected={filters.kind ? [filters.kind] : []}
                            onChange={(selected) => visit({ kind: selected.at(-1) ?? null })}
                            clearLabel={a.clear}
                        />
                        <DataTableDateRange
                            title={a.days}
                            value={filters.from && filters.to ? { from: filters.from, to: filters.to } : null}
                            onChange={(range) => visit({ from: range?.from ?? null, to: range?.to ?? null })}
                            clearLabel={a.clear}
                        />
                    </div>
                }
            />
        </>
    );
}
