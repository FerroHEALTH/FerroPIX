// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { AppLink, Button, DataTableFacet, buttonVariants, useFormat } from '@ferrohealth/ui';
import { useState } from 'react';

import { useConsoleMessages } from '@/lang';
import type { HistoryEntry, Person } from '@/types/person';

/** The merge into `person` that an undo may take back: its latest one, while it stands. */
export function latestMerge(person: Person): string | undefined {
    const undone = new Set<string>();
    for (const entry of person.history) {
        if ('unmerged' in entry.event) {
            undone.add(entry.event.unmerged.merge);
        } else if ('merged' in entry.event && entry.event.merged.survivor === person.id) {
            return undone.has(entry.event.merged.merge) ? undefined : entry.event.merged.merge;
        }
    }
    return undefined;
}

/** The kind of `entry`, as the filter names it. */
export function kindOf(entry: HistoryEntry): string {
    return 'action' in entry.event ? entry.event.action.kind : (Object.keys(entry.event)[0] ?? 'action');
}

/** One line that says what `entry` did. */
export function useTitle() {
    const t = useConsoleMessages();
    const h = t.history;
    return (entry: HistoryEntry, person: string): string => {
        const event = entry.event;
        if ('version' in event) {
            return h.version(event.version.version);
        }
        if ('linked' in event) {
            return h.linked(h.links[event.linked.kind]);
        }
        if ('unlinked' in event) {
            return h.unlinked;
        }
        if ('merged' in event) {
            return event.merged.survivor === person
                ? h.mergedHere(event.merged.merged)
                : h.mergedAway(event.merged.survivor);
        }
        if ('unmerged' in event) {
            return h.unmerged;
        }
        const { kind, by } = event.action;
        const words = by === 'system' ? h.bySystem : h.actions;
        return words[kind] ?? t.actionKinds[kind] ?? kind;
    };
}

/** The person's history, the newest first, filtered by kind and actor on the page. */
export function History({ person, onUndo }: Readonly<{ person: Person; onUndo: () => void }>) {
    const t = useConsoleMessages();
    const h = t.history;
    const format = useFormat();
    const title = useTitle();
    const [kinds, setKinds] = useState<string[]>([]);
    const [actors, setActors] = useState<string[]>([]);
    const latest = latestMerge(person);
    const count = (values: string[]) =>
        [...new Set(values)].sort().map((value) => ({
            value,
            label: t.actionKinds[value] ?? h.kinds[value] ?? value,
            count: values.filter((each) => each === value).length,
        }));
    const shown = person.history.filter(
        (entry) =>
            (kinds.length === 0 || kinds.includes(kindOf(entry))) &&
            (actors.length === 0 || actors.includes(entry.actor ?? '')),
    );
    return (
        <section className="flex flex-col gap-3">
            <div className="flex flex-wrap items-center gap-2">
                <DataTableFacet
                    title={h.kind}
                    options={count(person.history.map(kindOf))}
                    selected={kinds}
                    onChange={setKinds}
                    clearLabel={h.clear}
                />
                <DataTableFacet
                    title={h.actor}
                    options={count(person.history.flatMap((entry) => (entry.actor ? [entry.actor] : []))).map(
                        (option) => ({
                            ...option,
                            label: option.value,
                        }),
                    )}
                    selected={actors}
                    onChange={setActors}
                    clearLabel={h.clear}
                />
                <span className="ml-auto text-sm text-muted-foreground">{h.count(format.number(shown.length))}</span>
            </div>
            <ol className="flex flex-col divide-y rounded-lg border">
                {shown.map((entry, index) => (
                    <li key={`${entry.at}-${index}`} className="flex flex-wrap items-start gap-x-4 gap-y-1 p-3 text-sm">
                        <div className="flex min-w-0 flex-1 flex-col gap-1">
                            <span className="font-medium">{title(entry, person.id)}</span>
                            {entry.reason ? <span className="text-muted-foreground">{entry.reason}</span> : null}
                        </div>
                        <span className="text-muted-foreground">{entry.actor ?? h.system}</span>
                        <time dateTime={entry.at} className="whitespace-nowrap text-muted-foreground">
                            {format.moment(entry.at)}
                        </time>
                        {'merged' in entry.event ? (
                            <AppLink
                                href={`/merges/${entry.event.merged.merge}`}
                                className={buttonVariants({ variant: 'outline', size: 'sm' })}
                            >
                                {h.openMerge}
                            </AppLink>
                        ) : null}
                        {'merged' in entry.event && entry.event.merged.merge === latest ? (
                            <Button variant="outline" size="sm" onClick={onUndo}>
                                {h.undo}
                            </Button>
                        ) : null}
                    </li>
                ))}
            </ol>
            {person.history_truncated ? <p className="text-sm text-muted-foreground">{h.truncated}</p> : null}
        </section>
    );
}
