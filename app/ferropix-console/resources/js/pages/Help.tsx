// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    HelpPage,
    JsonBlock,
    useFormat,
    useRecentRequests,
    type AboutSection,
    type Dependency,
    type Tone,
} from '@ferrohealth/ui';
import { Head, setLayoutProps, usePage } from '@inertiajs/react';
import { GitCompareIcon, NetworkIcon, SearchIcon } from 'lucide-react';

import { useConsoleMessages } from '@/lang';
import { everyShortcut } from '@/lib/shortcuts';
import type { Capability, Dependencies, HealthState } from '@/types/console';

import packageJson from '../../../package.json';

/** The book every guide links into. */
const BOOK = 'https://ferropix.eu/docs/';

const tones: Record<HealthState, Tone> = { up: 'ok', degraded: 'warn', down: 'bad' };

/** The book, the shortcuts, what is new, the diagnostic and About, read from this build and from the server. */
export default function Help({
    dependencies,
    capability,
    console: consoleVersion,
}: Readonly<{ dependencies: Dependencies; capability: Capability; console: string }>) {
    const t = useConsoleMessages();
    const h = t.help;
    const format = useFormat();
    const { requestId } = usePage().props;
    const requestIds = useRecentRequests(requestId ?? null);
    setLayoutProps({ crumbs: [{ title: h.title }] });
    const server = dependencies.server;
    const commit = server.commit ? server.commit.slice(0, 10) : h.unnamed;
    const ui = packageJson.dependencies['@ferrohealth/ui'];
    const react = packageJson.dependencies.react;
    const text = [
        `FerroPIX ${server.version} (${commit})`,
        `ferropix-console ${consoleVersion}`,
        `@ferrohealth/ui ${ui}`,
        ...dependencies.readiness.indicators.map((indicator) => `${indicator.name}: ${indicator.state}`),
        ...dependencies.upstreams.map((upstream) => `${upstream.kind}: ${upstream.last?.state ?? '-'}`),
    ].join('\n');
    const sections: AboutSection[] = [
        {
            id: 'server',
            title: h.server,
            facts: [
                { id: 'product', label: h.product, value: `FerroPIX ${server.version}` },
                { id: 'commit', label: h.commit, value: <code>{commit}</code> },
                { id: 'built', label: h.built, value: server.built_at ? format.date(server.built_at) : h.unnamed },
                { id: 'console', label: h.console, value: `ferropix-console ${consoleVersion}` },
                { id: 'licence', label: h.licence, value: 'Business Source License 1.1' },
                { id: 'manufacturer', label: h.manufacturer, value: 'Cadasto B.V.' },
                { id: 'started', label: h.started, value: format.moment(server.started_at) },
            ],
        },
        {
            id: 'components',
            title: h.components,
            facts: [
                { id: 'ui', label: '@ferrohealth/ui', value: <code>{ui}</code> },
                { id: 'react', label: 'React', value: <code>{react}</code> },
            ],
        },
        {
            id: 'specifications',
            title: h.specifications,
            facts: h.specificationList.map(([label, value]) => ({ id: label, label, value })),
        },
    ];
    const deps: Dependency[] = [
        ...dependencies.readiness.indicators.map((indicator) => ({
            id: indicator.name,
            name: h.indicators[indicator.name] ?? indicator.name,
            tone: tones[indicator.state],
            state: h.states[indicator.state],
            detail: indicator.detail,
        })),
        ...dependencies.upstreams.map((upstream) => ({
            id: `${upstream.kind}-${upstream.endpoint}`,
            name: h.upstreams[upstream.kind],
            tone: upstream.last ? tones[upstream.last.state] : ('neutral' as Tone),
            state: upstream.last ? h.states[upstream.last.state] : h.notYet,
            detail: <code className="text-xs">{upstream.endpoint}</code>,
        })),
    ];
    const statement =
        capability.state === 'read' ? (
            <JsonBlock label={h.capability} text={JSON.stringify(capability.statement, null, 2)} maxHeight="24rem" />
        ) : (
            <p className="text-sm text-destructive">{h.capabilityFailed(String(capability.status))}</p>
        );
    return (
        <>
            <Head title={h.title} />
            <HelpPage
                docsSearch={{ action: BOOK, param: 'search' }}
                tasks={[
                    {
                        id: 'queue',
                        title: h.tasks.queue.title,
                        description: h.tasks.queue.description,
                        href: '/queue',
                        icon: <GitCompareIcon aria-hidden="true" />,
                    },
                    {
                        id: 'search',
                        title: h.tasks.search.title,
                        description: h.tasks.search.description,
                        href: '/search',
                        icon: <SearchIcon aria-hidden="true" />,
                    },
                    {
                        id: 'domains',
                        title: h.tasks.domains.title,
                        description: h.tasks.domains.description,
                        href: '/domains/new',
                        icon: <NetworkIcon aria-hidden="true" />,
                    },
                ]}
                guides={[
                    { id: 'book', title: h.guides.book, href: BOOK },
                    { id: 'stewardship', title: h.guides.stewardship, href: `${BOOK}operate/steward-guide.html` },
                    { id: 'operate', title: h.guides.operate, href: `${BOOK}operate/operations.html` },
                    { id: 'api', title: h.guides.api, href: `${BOOK}operate/operator-api.html` },
                ]}
                shortcuts={everyShortcut(t.shortcuts)}
                release={{ version: server.version, notes: [h.noNotes], allHref: `${BOOK}changelog.html` }}
                diagnostic={{
                    text,
                    requestIds,
                    supportHref: 'https://github.com/FerroHEALTH/FerroPIX/issues/new/choose',
                }}
                about={{ sections, dependencies: deps, text, extra: statement }}
            />
        </>
    );
}
