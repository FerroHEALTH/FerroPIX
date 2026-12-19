// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { GoTo, Shortcut, ShortcutGroup } from '@ferrohealth/ui';

import type { ConsoleMessages } from '@/lang/en';

type Words = ConsoleMessages['shortcuts'];

/** The pages `G` then a letter opens, which the shell answers and its dialog lists under "Go to". */
export function goToKeys(k: Words): GoTo[] {
    return [
        { key: 'o', href: '/', label: k.goOverview },
        { key: 'q', href: '/queue', label: k.goQueue },
        { key: 'm', href: '/merges', label: k.goMerges },
        { key: 's', href: '/search', label: k.goSearch },
        { key: 'p', href: '/persons', label: k.goPersons },
        { key: 'a', href: '/audit', label: k.goAudit },
    ];
}

/** The console's shortcuts by where they hold, beside the shell's go-to keys. */
export function shortcutGroups(k: Words): ShortcutGroup[] {
    return [
        {
            heading: k.everywhere,
            shortcuts: [
                { label: k.commandMenu, keys: ['⌘', 'K'] },
                { label: k.list, keys: ['?'] },
                { label: k.sidebar, keys: ['⌘', 'B'] },
                { label: k.closeDialog, keys: ['Esc'] },
            ],
        },
        {
            heading: k.queue,
            shortcuts: [
                { label: k.nextRow, keys: ['j'] },
                { label: k.previousRow, keys: ['k'] },
                { label: k.open, keys: ['Enter'] },
                { label: k.close, keys: ['x'] },
            ],
        },
        {
            heading: k.pair,
            shortcuts: [
                { label: k.link, keys: ['l'] },
                { label: k.notAMatch, keys: ['n'] },
                { label: k.defer, keys: ['d'] },
                { label: k.previousPair, keys: ['['] },
                { label: k.nextPair, keys: [']'] },
            ],
        },
    ];
}

/** Every shortcut in one list, as Help and Preferences show them. */
export function everyShortcut(k: Words): Shortcut[] {
    return [
        ...shortcutGroups(k).flatMap((group) => group.shortcuts),
        ...goToKeys(k).map(({ key, label }) => ({ label, keys: ['G', key.toUpperCase()] })),
    ];
}
