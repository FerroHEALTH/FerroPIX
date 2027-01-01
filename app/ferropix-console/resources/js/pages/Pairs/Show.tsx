// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { AppLink, LoggedNote, PageHeader, PageTabs, buttonVariants, isSingleKey, useFormat } from '@ferrohealth/ui';
import { Head, router, setLayoutProps } from '@inertiajs/react';
import { ChevronLeftIcon, ChevronRightIcon } from 'lucide-react';
import { useEffect } from 'react';

import { Compare } from '@/components/pair/compare';
import { DecisionBar, shortId } from '@/components/pair/decide';
import { PairNotices } from '@/components/pair/notices';
import { OtherPairs, PairIdentifiers } from '@/components/pair/persons';
import { useConsoleMessages } from '@/lang';
import { isWaiting, type Decided, type Pair } from '@/types/pair';

type Tab = 'compare' | 'identifiers' | 'others';

/** The line under a pair's title: its score and grade, when it was found and its blocking key. */
export function usePairLine(): (pair: Pair) => string {
    const t = useConsoleMessages();
    const format = useFormat();
    return (pair) => {
        const key = pair.evidence.blocking_key;
        return [
            t.pair.line(
                format.number(Math.round(pair.score * 100)),
                t.grades[pair.grade].toLowerCase(),
                format.moment(pair.created_at),
            ),
            key ? t.pair.blocking(t.evidence[key] ?? key) : t.pair.noBlocking,
        ].join(' · ');
    };
}

/** Compare and decide: one pair with its Compare, Identifiers and Other candidates tabs. */
export default function Show({ pair, tab }: Readonly<{ pair: Pair; tab: Tab }>) {
    const t = useConsoleMessages();
    const p = t.pair;
    const format = useFormat();
    const line = usePairLine();
    const name = shortId(pair.id);
    setLayoutProps({ crumbs: [{ title: t.queue.title, href: '/queue' }, { title: name }] });

    const href = (to: Tab) => (to === 'compare' ? `/pairs/${pair.id}` : `/pairs/${pair.id}?tab=${to}`);
    const onDecided = (decided: Decided) =>
        router.visit(decided.next ? `/pairs/${decided.next}` : '/queue', { preserveScroll: false });

    useEffect(() => {
        const onKey = (event: KeyboardEvent) => {
            if (!isSingleKey(event)) {
                return;
            }
            const to = event.key === '[' ? pair.previous : event.key === ']' ? pair.next : undefined;
            if (to) {
                event.preventDefault();
                router.visit(`/pairs/${to}`);
            }
        };
        window.addEventListener('keydown', onKey);
        return () => window.removeEventListener('keydown', onKey);
    }, [pair.previous, pair.next]);

    return (
        <>
            <Head title={p.title(name)} />
            <PageHeader
                title={p.title(name)}
                description={line(pair)}
                secondary={
                    pair.previous ? (
                        <AppLink href={`/pairs/${pair.previous}`} className={buttonVariants({ variant: 'outline' })}>
                            <ChevronLeftIcon aria-hidden="true" />
                            {p.previous}
                        </AppLink>
                    ) : undefined
                }
                primary={
                    pair.next ? (
                        <AppLink href={`/pairs/${pair.next}`} className={buttonVariants({ variant: 'outline' })}>
                            {p.next}
                            <ChevronRightIcon aria-hidden="true" />
                        </AppLink>
                    ) : undefined
                }
            />
            <LoggedNote>{p.logged}</LoggedNote>
            <PairNotices pair={pair} />
            <PageTabs
                label={p.title(name)}
                tabs={[
                    { title: p.compare, href: href('compare'), isActive: tab === 'compare' },
                    { title: p.identifiers, href: href('identifiers'), isActive: tab === 'identifiers' },
                    {
                        title: p.others(format.number(pair.others.length)),
                        href: href('others'),
                        isActive: tab === 'others',
                    },
                ]}
            />
            {tab === 'compare' ? <Compare pair={pair} /> : null}
            {tab === 'identifiers' ? <PairIdentifiers pair={pair} /> : null}
            {tab === 'others' ? <OtherPairs pair={pair} /> : null}
            {isWaiting(pair) ? (
                <div className="sticky bottom-0 z-5 -mx-4 border-t bg-background px-4 py-3 md:-mx-6 md:px-6">
                    <DecisionBar pair={pair} onDecided={onDecided} />
                </div>
            ) : pair.status === 'withdrawn' ? null : (
                <p className="text-sm">
                    {p.decided(
                        t.queue.statuses[pair.status],
                        pair.decided_by ?? t.history.system,
                        pair.decided_at ? format.moment(pair.decided_at) : '',
                    )}
                    {pair.reason ? ` ${pair.reason}` : null}
                </p>
            )}
        </>
    );
}
