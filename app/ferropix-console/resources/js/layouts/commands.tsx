// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { useFormat, type CommandEntry, type CommandSection, type NavGroup } from '@ferrohealth/ui';
import { CircleHelpIcon, GitCompareIcon, KeyboardIcon, Settings2Icon, UserIcon } from 'lucide-react';
import { useEffect, useState } from 'react';

import { useConsoleMessages } from '@/lang';
import { postJson } from '@/lib/fetch';
import { sexWord } from '@/lib/words';
import type { PersonRow } from '@/types/person';

/** What the menu's person search holds: nothing asked, the persons found, or that it failed. */
type Found = { state: 'idle' } | { state: 'found'; text: string; rows: PersonRow[] } | { state: 'failed' };

/** Whether `entry` reads as `query` in its title or keywords. */
function matches(entry: CommandEntry, query: string): boolean {
    const wanted = query.trim().toLowerCase();
    return [entry.action === 'shortcuts' ? '' : entry.title, ...(entry.keywords ?? [])].some((word) =>
        word.toLowerCase().includes(wanted),
    );
}

/**
 * The ⌘K menu: the persons the typed text finds, which the server records as a read, the sidebar's
 * pages and the console's actions. The menu shows what it is sent, so the pages are filtered here.
 */
export function useCommands(nav: readonly NavGroup[]): {
    sections: CommandSection[];
    query: string;
    setQuery: (query: string) => void;
} {
    const t = useConsoleMessages();
    const c = t.commands;
    const format = useFormat();
    const [query, setQuery] = useState('');
    const [found, setFound] = useState<Found>({ state: 'idle' });
    useEffect(() => {
        const text = query.trim();
        if (text.length < 2) {
            setFound({ state: 'idle' });
            return;
        }
        let current = true;
        const timer = window.setTimeout(() => {
            postJson<PersonRow[]>('/commands/persons', { text })
                .then((rows) => current && setFound({ state: 'found', text, rows }))
                .catch(() => current && setFound({ state: 'failed' }));
        }, 250);
        return () => {
            current = false;
            window.clearTimeout(timer);
        };
    }, [query]);

    const pages: CommandEntry[] = nav.flatMap((group) =>
        group.items.flatMap((item) =>
            item.items
                ? item.items.map((sub) => ({ id: sub.href, title: sub.title, href: sub.href, icon: item.icon }))
                : [{ id: item.href, title: item.title, href: item.href, icon: item.icon }],
        ),
    );
    const actions: CommandEntry[] = [
        { id: 'next-pair', title: c.nextPair, href: '/queue', icon: <GitCompareIcon aria-hidden="true" /> },
        { id: 'preferences', title: c.preferences, href: '/preferences', icon: <Settings2Icon aria-hidden="true" /> },
        { id: 'settings', title: c.settings, href: '/settings', icon: <Settings2Icon aria-hidden="true" /> },
        { id: 'help', title: c.help, href: '/help', icon: <CircleHelpIcon aria-hidden="true" /> },
        { id: 'shortcuts', action: 'shortcuts', keywords: [c.shortcuts], icon: <KeyboardIcon aria-hidden="true" /> },
    ];
    const wanted = (entries: CommandEntry[]) =>
        query.trim() === '' ? entries : entries.filter((entry) => matches(entry, query));
    const persons: CommandSection[] = [];
    if (found.state === 'found' && found.rows.length > 0) {
        persons.push({
            heading: c.find(found.text),
            note: c.logged,
            entries: found.rows.map((row) => ({
                id: row.id,
                title: row.summary.name ?? row.id,
                description: [
                    row.summary.birth_date ? format.date(row.summary.birth_date) : null,
                    sexWord(t, row.summary.gender),
                    `${row.id.slice(0, 13)}…`,
                ]
                    .filter((part) => part !== null)
                    .join(' · '),
                href: `/persons/${row.id}`,
                icon: <UserIcon aria-hidden="true" />,
            })),
        });
    } else if (found.state === 'failed') {
        persons.push({ heading: c.persons, note: c.failed, entries: [] });
    }
    const sections: CommandSection[] = [
        ...persons,
        { heading: c.goTo, entries: wanted(pages) },
        { heading: c.actions, entries: wanted(actions) },
    ].filter((section) => section.entries.length > 0 || section.note !== undefined);
    return { sections, query, setQuery };
}
