// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    Card,
    CardContent,
    CardHeader,
    DefinitionList,
    PageHeader,
    SettingSourceBadge,
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow,
    useFormat,
} from '@ferrohealth/ui';
import { Head, setLayoutProps } from '@inertiajs/react';
import type { ReactNode } from 'react';

import { useFieldName } from '@/components/pair/compare';
import { useConsoleMessages } from '@/lang';
import type { Matching as Document, Partial } from '@/types/console';

/** A card titled `title` around `children`. */
function Section({ title, children }: Readonly<{ title: string; children: ReactNode }>) {
    return (
        <Card>
            <CardHeader>
                <h2 className="text-base font-semibold">{title}</h2>
            </CardHeader>
            <CardContent>{children}</CardContent>
        </Card>
    );
}

/** The thresholds, the field weights and the blocking keys the server matches with, read-only. */
export default function Matching({ matching }: Readonly<{ matching: Document }>) {
    const t = useConsoleMessages();
    const m = t.matching;
    const name = useFieldName();
    const format = useFormat();
    setLayoutProps({ crumbs: [{ title: m.title }] });
    const score = (value: number) => format.number(Math.round(value * 100));
    const signed = (weight: number) => `${weight >= 0 ? '+' : '−'}${Math.abs(weight).toFixed(1)}`;
    const share = (value: number) => format.number(Number(value.toFixed(2)));
    const partial = (part: Partial | null) => {
        switch (part?.kind) {
            case 'similarity':
                return m.similarity(share(part.from), share(part.to));
            case 'similarity-or-initials':
                return m.initials(share(part.from), share(part.to));
            case 'transposed':
                return m.transposed;
            case 'prefix':
                return m.prefix(format.number(part.characters));
            default:
                return <span className="text-muted-foreground">{m.none}</span>;
        }
    };
    const threshold = (value: ReactNode, origin: Document['origins']['link_at']) => (
        <span className="flex items-center gap-2">
            <span className="tabular-nums">{value}</span>
            <SettingSourceBadge source={origin} />
        </span>
    );

    return (
        <>
            <Head title={m.title} />
            <PageHeader title={m.title} description={`${m.description} ${m.readOnly}`} />
            <div className="flex flex-col gap-4">
                <Section title={m.thresholds}>
                    <p className="mb-3 text-sm text-muted-foreground">
                        {m.bands(score(matching.possible_at), score(matching.review_at), score(matching.link_at))}
                    </p>
                    <DefinitionList
                        items={[
                            {
                                id: 'possible',
                                label: m.possibleAt,
                                value: threshold(score(matching.possible_at), matching.origins.possible_at),
                            },
                            {
                                id: 'review',
                                label: m.reviewAt,
                                value: threshold(score(matching.review_at), matching.origins.review_at),
                            },
                            {
                                id: 'link',
                                label: m.linkAt,
                                value: threshold(score(matching.link_at), matching.origins.link_at),
                            },
                            {
                                id: 'auto-link',
                                label: m.autoLink,
                                value: threshold(matching.auto_link ? m.on : m.off, matching.origins.auto_link),
                            },
                        ]}
                    />
                </Section>
                <Section title={m.fields}>
                    <Table>
                        <TableHeader>
                            <TableRow>
                                <TableHead>{m.field}</TableHead>
                                <TableHead>{m.comparator}</TableHead>
                                <TableHead className="text-right">{m.agree}</TableHead>
                                <TableHead className="text-right">{m.differ}</TableHead>
                                <TableHead>{m.partial}</TableHead>
                                <TableHead>{m.origin}</TableHead>
                            </TableRow>
                        </TableHeader>
                        <TableBody>
                            {matching.fields.map((field) => (
                                <TableRow key={field.field}>
                                    <TableCell className="font-medium">{name(field.field)}</TableCell>
                                    <TableCell>{m.comparators[field.comparator] ?? field.comparator}</TableCell>
                                    <TableCell oneLine className="text-right tabular-nums">
                                        {signed(field.agree)}
                                    </TableCell>
                                    <TableCell oneLine className="text-right tabular-nums">
                                        {signed(field.disagree)}
                                    </TableCell>
                                    <TableCell>{partial(field.partial)}</TableCell>
                                    <TableCell oneLine>
                                        <SettingSourceBadge source={field.origin} />
                                    </TableCell>
                                </TableRow>
                            ))}
                        </TableBody>
                    </Table>
                </Section>
                <Section title={m.blocking}>
                    <Table>
                        <TableHeader>
                            <TableRow>
                                <TableHead>{m.key}</TableHead>
                                <TableHead>{m.normalised}</TableHead>
                                <TableHead className="text-right">{m.pairs}</TableHead>
                                <TableHead>{m.origin}</TableHead>
                            </TableRow>
                        </TableHeader>
                        <TableBody>
                            {matching.blocking_keys.map((key) => (
                                <TableRow key={key.key}>
                                    <TableCell className="font-medium">{m.keys[key.key] ?? key.key}</TableCell>
                                    <TableCell>{m.normalisation[key.key] ?? key.key}</TableCell>
                                    <TableCell oneLine className="text-right tabular-nums">
                                        {format.number(key.pairs)}
                                    </TableCell>
                                    <TableCell oneLine>
                                        <SettingSourceBadge source={matching.origins.blocking_keys} />
                                    </TableCell>
                                </TableRow>
                            ))}
                        </TableBody>
                    </Table>
                </Section>
            </div>
        </>
    );
}
