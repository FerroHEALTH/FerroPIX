// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { AppShell, LinkProvider, useSessionWatch, type Crumb, type LinkProps, type NavGroup } from '@ferrohealth/ui';
import { Link, router, usePage } from '@inertiajs/react';
import {
    Building2Icon,
    GitCompareIcon,
    HistoryIcon,
    LayoutGridIcon,
    MergeIcon,
    NetworkIcon,
    SearchIcon,
    TargetIcon,
    UserSearchIcon,
    UsersIcon,
} from 'lucide-react';
import type { ReactNode } from 'react';

import { useConsoleMessages, languages } from '@/lang';
import { useCommands } from '@/layouts/commands';
import { product, siblings } from '@/lib/brand';
import { changeLanguage, csrfToken, isSignedIn } from '@/lib/session';
import { goToKeys, shortcutGroups } from '@/lib/shortcuts';

/** An Inertia visit for every link the shell draws. Prefetch stays off: a hover is no audited read. */
function InertiaLink(props: Readonly<LinkProps>) {
    return <Link {...props} />;
}

/** Whether `href` is the page `url` shows, or a page under it. */
function within(url: string, href: string): boolean {
    const path = url.split('?')[0] ?? url;
    return href === '/' ? path === '/' : path === href || path.startsWith(`${href}/`);
}

/** The sidebar of NAV.md: Work, Patients, Registry, Trail and Console. */
function useNav(url: string): NavGroup[] {
    const t = useConsoleMessages().nav;
    const item = (title: string, href: string, icon: ReactNode) => ({ title, href, icon, isActive: within(url, href) });
    const domains = within(url, '/domains') || within(url, '/pseudonym-domains');
    return [
        {
            label: t.work,
            items: [
                item(t.overview, '/', <LayoutGridIcon aria-hidden="true" />),
                item(t.reviewQueue, '/queue', <GitCompareIcon aria-hidden="true" />),
                item(t.questions, '/questions', <UserSearchIcon aria-hidden="true" />),
                item(t.merges, '/merges', <MergeIcon aria-hidden="true" />),
            ],
        },
        {
            label: t.patients,
            items: [
                item(t.search, '/search', <SearchIcon aria-hidden="true" />),
                item(t.persons, '/persons', <UsersIcon aria-hidden="true" />),
            ],
        },
        {
            label: t.registry,
            items: [
                item(t.sources, '/sources', <NetworkIcon aria-hidden="true" />),
                {
                    title: t.domains,
                    icon: <Building2Icon aria-hidden="true" />,
                    isActive: domains,
                    defaultOpen: true,
                    items: [
                        { title: t.identifierDomains, href: '/domains', isActive: within(url, '/domains') },
                        {
                            title: t.pseudonymDomains,
                            href: '/pseudonym-domains',
                            isActive: within(url, '/pseudonym-domains'),
                        },
                    ],
                },
            ],
        },
        { label: t.trail, items: [item(t.audit, '/audit', <HistoryIcon aria-hidden="true" />)] },
        { label: t.console, items: [item(t.matching, '/matching', <TargetIcon aria-hidden="true" />)] },
    ];
}

/** The console frame around every signed-in page. */
export function ConsoleLayout({ crumbs = [], children }: Readonly<{ crumbs?: Crumb[]; children: ReactNode }>) {
    const page = usePage();
    const { operator, session, site, locale, preferences } = page.props;
    const t = useConsoleMessages();
    const nav = useNav(page.url);
    const k = t.shortcuts;
    const commands = useCommands(nav);
    useSessionWatch({
        session: session ?? null,
        isSignedIn,
        onEnded: () => window.location.assign('/session-expired'),
    });
    return (
        <LinkProvider link={InertiaLink}>
            <AppShell
                product={product}
                products={siblings(site?.products ?? [])}
                organisation={site?.organisation ?? ''}
                nav={nav}
                links={{
                    settingsHref: '/settings',
                    helpHref: '/help',
                    active: within(page.url, '/settings') ? 'settings' : within(page.url, '/help') ? 'help' : undefined,
                }}
                account={{
                    viewer: {
                        kind: 'person',
                        user: {
                            name: operator?.name ?? t.roles[operator?.role ?? 'steward'],
                            role: t.roles[operator?.role ?? 'steward'],
                        },
                        profileHref: site?.profile_url ?? '/preferences',
                        signOut: { action: '/logout', fields: { _token: csrfToken() } },
                    },
                    preferencesHref: '/preferences',
                    languages,
                    language: locale ?? 'en',
                    onLanguageChange: changeLanguage,
                }}
                crumbs={crumbs}
                commands={commands.sections}
                commandQuery={commands.query}
                onCommandQueryChange={commands.setQuery}
                shortcuts={shortcutGroups(k)}
                singleKeyShortcuts={preferences?.singleKeyShortcuts ?? true}
                goTo={goToKeys(k)}
                onNavigate={(href) => router.visit(href)}
            >
                {children}
            </AppShell>
        </LinkProvider>
    );
}
