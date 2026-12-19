// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { AppLink, PageHeader, SettingsSection } from '@ferrohealth/ui';
import { Head, setLayoutProps } from '@inertiajs/react';

import { useConsoleMessages } from '@/lang';
import type { Configuration } from '@/types/console';

/** How the server runs: every running setting by its table, where each value came from, read-only. */
export default function Settings({ configuration }: Readonly<{ configuration: Configuration }>) {
    const t = useConsoleMessages();
    const s = t.settings;
    setLayoutProps({ crumbs: [{ title: s.title }] });
    return (
        <>
            <Head title={s.title} />
            <PageHeader
                title={s.title}
                description={`${s.description} ${configuration.file ? s.readOnly(configuration.file) : s.noFile}`}
            />
            <p className="text-sm text-muted-foreground">
                {s.elsewhere}{' '}
                <AppLink href="/matching" className="underline">
                    {t.nav.matching}
                </AppLink>
                {' · '}
                <AppLink href="/domains" className="underline">
                    {t.nav.domains}
                </AppLink>
                {' · '}
                <AppLink href="/preferences" className="underline">
                    {t.preferences.title}
                </AppLink>
            </p>
            <div className="flex flex-col gap-4">
                {configuration.sections.map((section) => (
                    <SettingsSection
                        key={section.table ?? ''}
                        title={section.table ? (s.tables[section.table] ?? section.table) : s.general}
                        section={section.table ? `[${section.table}]` : undefined}
                        settings={section.settings.map((setting) => ({
                            id: setting.key,
                            label: setting.key,
                            value: setting.value,
                            source: setting.origin,
                        }))}
                    />
                ))}
            </div>
        </>
    );
}
