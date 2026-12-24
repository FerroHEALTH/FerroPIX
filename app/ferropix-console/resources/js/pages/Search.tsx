// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    Alert,
    AlertDescription,
    AlertTitle,
    AppLink,
    Button,
    Input,
    Label,
    LoggedNote,
    PageHeader,
    PersonSummary,
    Select,
    SelectContent,
    SelectItem,
    SelectTrigger,
    SelectValue,
    Table,
    TableBody,
    TableCell,
    TableHead,
    TableHeader,
    TableRow,
    Tabs,
    TabsContent,
    TabsList,
    TabsTrigger,
    useFormat,
} from '@ferrohealth/ui';
import { Head, router, setLayoutProps } from '@inertiajs/react';
import { TriangleAlertIcon } from 'lucide-react';
import { useState, type FormEvent } from 'react';

import { useConsoleMessages } from '@/lang';
import { masked, sexWord } from '@/lib/words';
import type { Domains } from '@/types/domain';
import { leadingName, type Results } from '@/types/person';

type Tab = 'demographics' | 'identifier';

const genders = ['female', 'male', 'other', 'unknown'] as const;

/** Find a person by demographics or by an identifier; every field travels in a post. */
export default function Search({
    domains,
    tab,
    results,
    size = 25,
    refusal,
}: Readonly<{ domains: Domains; tab: Tab; results?: Results; size?: number; refusal?: 'too-few-fields' }>) {
    const t = useConsoleMessages();
    const s = t.search;
    const format = useFormat();
    const [fields, setFields] = useState({ family: '', given: '', birth_date: '', gender: '', postal_code: '' });
    const [identifier, setIdentifier] = useState({ system: '', value: '' });
    const [processing, setProcessing] = useState(false);
    // The search the results answer: its next page asks for the same, whatever is typed since.
    const [asked, setAsked] = useState<{ url: string; data: Record<string, string> } | null>(null);
    setLayoutProps({ crumbs: [{ title: s.title }] });

    const options = { preserveState: true, onStart: () => setProcessing(true), onFinish: () => setProcessing(false) };
    const find = (url: string, data: Record<string, string>) => {
        setAsked({ url, data });
        router.post(url, data, options);
    };
    const turn = (by: 1 | -1) => {
        if (asked && results) {
            const page = results.offset / size + 1 + by;
            router.post(asked.url, { ...asked.data, page: String(page) }, options);
        }
    };
    const byDemographics = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        find('/search/demographics', fields);
    };
    const byIdentifier = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        find('/search/identifier', identifier);
    };
    const field = (name: keyof typeof fields, label: string, type = 'text') => (
        <div className="grid gap-2">
            <Label htmlFor={`search-${name}`}>{label}</Label>
            <Input
                id={`search-${name}`}
                type={type}
                value={fields[name]}
                autoComplete="off"
                onChange={(event) => setFields({ ...fields, [name]: event.target.value })}
            />
        </div>
    );

    return (
        <>
            <Head title={s.title} />
            <PageHeader title={s.heading} description={s.description} />
            <LoggedNote>{s.logged}</LoggedNote>
            <Tabs defaultValue={tab}>
                <TabsList>
                    <TabsTrigger value="demographics">{s.demographics}</TabsTrigger>
                    <TabsTrigger value="identifier">{s.identifier}</TabsTrigger>
                </TabsList>
                <TabsContent value="demographics">
                    <form onSubmit={byDemographics} className="grid max-w-3xl gap-4 sm:grid-cols-2">
                        {field('family', s.family)}
                        {field('given', s.given)}
                        {field('birth_date', s.birthDate, 'date')}
                        <div className="grid gap-2">
                            <Label htmlFor="search-gender">{s.gender}</Label>
                            <Select
                                value={fields.gender}
                                onValueChange={(gender) => setFields({ ...fields, gender: String(gender ?? '') })}
                            >
                                <SelectTrigger id="search-gender" className="w-full">
                                    <SelectValue placeholder={s.any} />
                                </SelectTrigger>
                                <SelectContent>
                                    {genders.map((gender) => (
                                        <SelectItem key={gender} value={gender}>
                                            {t.sex[gender]}
                                        </SelectItem>
                                    ))}
                                </SelectContent>
                            </Select>
                        </div>
                        {field('postal_code', s.postcode)}
                        <div className="flex items-end">
                            <Button type="submit" disabled={processing}>
                                {s.submit}
                            </Button>
                        </div>
                    </form>
                </TabsContent>
                <TabsContent value="identifier">
                    <form onSubmit={byIdentifier} className="grid max-w-3xl gap-4 sm:grid-cols-2">
                        <div className="grid gap-2">
                            <Label htmlFor="search-system">{s.domain}</Label>
                            <Select
                                value={identifier.system}
                                onValueChange={(system) =>
                                    setIdentifier({ ...identifier, system: String(system ?? '') })
                                }
                            >
                                <SelectTrigger id="search-system" className="w-full data-placeholder:text-foreground">
                                    <SelectValue>
                                        {domains.domains.find((domain) => domain.system === identifier.system)?.name ??
                                            s.everyDomain}
                                    </SelectValue>
                                </SelectTrigger>
                                <SelectContent>
                                    <SelectItem value="">{s.everyDomain}</SelectItem>
                                    {domains.domains
                                        .filter((domain) => !domain.retired_at)
                                        .map((domain) => (
                                            <SelectItem key={domain.id} value={domain.system}>
                                                {domain.name}
                                            </SelectItem>
                                        ))}
                                </SelectContent>
                            </Select>
                        </div>
                        <div className="grid gap-2">
                            <Label htmlFor="search-value">{s.value}</Label>
                            <Input
                                id="search-value"
                                value={identifier.value}
                                autoComplete="off"
                                required
                                onChange={(event) => setIdentifier({ ...identifier, value: event.target.value })}
                            />
                        </div>
                        <div className="flex items-end">
                            <Button type="submit" disabled={processing}>
                                {s.submit}
                            </Button>
                        </div>
                    </form>
                </TabsContent>
            </Tabs>
            {refusal ? (
                <Alert variant="destructive">
                    <TriangleAlertIcon aria-hidden="true" />
                    <AlertTitle>{s.tooFewTitle}</AlertTitle>
                    <AlertDescription>
                        <p>{s.tooFew}</p>
                        <AppLink href="/persons" className="underline">
                            {s.byName}
                        </AppLink>
                    </AlertDescription>
                </Alert>
            ) : null}
            {results ? (
                <section className="flex flex-col gap-2">
                    <h2 className="text-base font-semibold">{s.found(format.number(results.total))}</h2>
                    {results.few_fields ? <p className="text-sm">{s.fewFields}</p> : null}
                    {results.persons.length === 0 ? (
                        <p className="text-sm text-muted-foreground">{s.none}</p>
                    ) : (
                        <Table>
                            <TableHeader>
                                <TableRow>
                                    <TableHead>{s.person}</TableHead>
                                    {tab === 'identifier' ? (
                                        <TableHead>{s.foundIn}</TableHead>
                                    ) : (
                                        <TableHead className="text-right">{s.score}</TableHead>
                                    )}
                                    <TableHead>{s.identifiers}</TableHead>
                                </TableRow>
                            </TableHeader>
                            <TableBody>
                                {results.persons.map((hit) => (
                                    <TableRow key={hit.id}>
                                        <TableCell>
                                            <PersonSummary
                                                name={leadingName(hit.leading) ?? t.persons.unnamed}
                                                birthDate={
                                                    hit.leading?.birth_date
                                                        ? format.date(hit.leading.birth_date)
                                                        : t.persons.noBirthDate
                                                }
                                                sex={sexWord(t, hit.leading?.gender)}
                                                id={hit.id}
                                                href={`/persons/${hit.id}`}
                                            />
                                        </TableCell>
                                        {tab === 'identifier' ? (
                                            <TableCell>
                                                {hit.found_in?.map((domain) => domain.name).join(', ')}
                                            </TableCell>
                                        ) : (
                                            <TableCell oneLine className="text-right tabular-nums">
                                                {hit.score === undefined
                                                    ? null
                                                    : `${format.number(Math.round(hit.score * 100))} ${hit.grade ? t.grades[hit.grade] : ''}`}
                                            </TableCell>
                                        )}
                                        <TableCell>
                                            <ul className="flex flex-col gap-0.5 text-sm">
                                                {hit.identifiers.map((row) => (
                                                    <li key={`${row.domain.id}-${row.last}`}>
                                                        <span className="text-muted-foreground">{row.domain.name}</span>{' '}
                                                        <span className="font-mono">{masked(row.last)}</span>
                                                    </li>
                                                ))}
                                            </ul>
                                        </TableCell>
                                    </TableRow>
                                ))}
                            </TableBody>
                        </Table>
                    )}
                    {asked && results.total > size ? (
                        <div className="flex flex-wrap items-center justify-between gap-4 px-2">
                            <p className="text-sm text-muted-foreground tabular-nums">
                                {s.range(
                                    format.number(results.offset + 1),
                                    format.number(results.offset + results.persons.length),
                                    format.number(results.total),
                                )}
                            </p>
                            <div className="flex gap-2">
                                <Button
                                    variant="outline"
                                    size="sm"
                                    disabled={processing || results.offset === 0}
                                    onClick={() => turn(-1)}
                                >
                                    {s.previous}
                                </Button>
                                <Button
                                    variant="outline"
                                    size="sm"
                                    disabled={processing || results.next === undefined}
                                    onClick={() => turn(1)}
                                >
                                    {s.next}
                                </Button>
                            </div>
                        </div>
                    ) : null}
                </section>
            ) : null}
        </>
    );
}
