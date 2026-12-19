// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { ChoiceField, PreferencesPage, useFormat, useTheme, type PreferenceValues } from '@ferrohealth/ui';
import { Head, router, setLayoutProps, usePage } from '@inertiajs/react';
import { useState } from 'react';

import { languages, useConsoleMessages } from '@/lang';
import { everyShortcut } from '@/lib/shortcuts';
import type { Preferences as Chosen } from '@/types/console';

/** The browser's own time zone, which dates follow until the steward names one. */
const browserZone = Intl.DateTimeFormat().resolvedOptions().timeZone;

/** The reveal times the console offers; the server caps a reveal at 30 seconds. */
const revealTimes: readonly Chosen['revealSeconds'][] = [10, 15, 30];

/** The steward's choices, kept in this browser; the theme stays with the browser's own storage. */
export default function Preferences() {
    const t = useConsoleMessages();
    const p = t.preferences;
    const format = useFormat();
    const { locale, preferences } = usePage().props;
    const { theme, setTheme } = useTheme();
    const [reveal, setReveal] = useState<Chosen['revealSeconds']>(preferences.revealSeconds);
    const [processing, setProcessing] = useState(false);
    setLayoutProps({ crumbs: [{ title: p.title }] });
    const zones = Intl.supportedValuesOf('timeZone');
    const initial: PreferenceValues = {
        theme,
        density: preferences.density,
        language: locale,
        dateFormat: preferences.dateFormat,
        timeZone: preferences.timeZone ?? browserZone,
        singleKeyShortcuts: preferences.singleKeyShortcuts,
    };
    const submit = (values: PreferenceValues) => {
        setTheme(values.theme);
        router.put(
            '/preferences',
            {
                language: values.language,
                density: values.density,
                dateFormat: values.dateFormat,
                timeZone: values.timeZone === browserZone ? null : values.timeZone,
                singleKeyShortcuts: values.singleKeyShortcuts,
                revealSeconds: reveal,
            },
            {
                preserveScroll: true,
                onStart: () => setProcessing(true),
                onFinish: () => setProcessing(false),
            },
        );
    };
    return (
        <>
            <Head title={p.title} />
            <PreferencesPage
                initial={initial}
                kept="browser"
                onSubmit={submit}
                cancelHref="/"
                languages={languages}
                timeZones={[
                    { value: browserZone, label: p.browserZone(browserZone) },
                    ...zones.filter((zone) => zone !== browserZone).map((zone) => ({ value: zone, label: zone })),
                ]}
                shortcuts={everyShortcut(t.shortcuts)}
                processing={processing}
                sections={[
                    {
                        id: 'privacy',
                        legend: p.privacy,
                        content: (
                            <div className="flex flex-col gap-2">
                                <ChoiceField
                                    legend={p.reveal}
                                    name="revealSeconds"
                                    choices={revealTimes.map((seconds) => ({
                                        value: String(seconds),
                                        title: p.seconds(format.number(seconds)),
                                    }))}
                                    value={String(reveal)}
                                    onChange={(next) => {
                                        const chosen = revealTimes.find((seconds) => String(seconds) === next);
                                        if (chosen) setReveal(chosen);
                                    }}
                                />
                                <p className="text-sm text-muted-foreground">{p.revealHint}</p>
                            </div>
                        ),
                    },
                ]}
            />
        </>
    );
}
