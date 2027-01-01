// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { AppLink, LoggedNote, PageHeader, StatusBadge, buttonVariants, useFormat } from '@ferrohealth/ui';
import { Head, setLayoutProps } from '@inertiajs/react';

import { shortId } from '@/components/pair/decide';
import { AnswerBar } from '@/components/question/answer';
import { PersonsTable, namesOf } from '@/components/question/compare';
import { DeathAlert, LivesAlert, useReported, useStored } from '@/components/question/death';
import { JoinsAlert } from '@/components/question/joins';
import { useConsoleMessages } from '@/lang';
import { handleKey } from '@/lib/person';
import { masked } from '@/lib/words';
import type { Question } from '@/types/question';

/** One question: the patient who has the number and the person of the message side by side, and the answer. */
export default function Show({ question }: Readonly<{ question: Question }>) {
    const q = useConsoleMessages().questions;
    const format = useFormat();
    const reported = useReported();
    const stored = useStored(question);
    const { record, messages } = question;
    const title = question.lives ? q.livesTitle : question.passes_on ? q.whose : q.title;
    setLayoutProps({ crumbs: [{ title: q.title, href: '/questions' }, { title: shortId(question.id) }] });

    return (
        <>
            <Head title={title} />
            <PageHeader
                title={title}
                description={q.line(record.domain.name, format.moment(question.asked_at), question.times)}
                primary={
                    <AppLink href={`/persons/${record.person}`} className={buttonVariants({ variant: 'outline' })}>
                        {q.person}
                    </AppLink>
                }
            />
            <LoggedNote>{q.logged}</LoggedNote>
            <DeathAlert question={question} />
            <LivesAlert lives={question.lives} />
            <JoinsAlert joins={question.joins} />
            {question.passes_on && question.state === 'open' ? <p className="text-sm">{q.whoseText}</p> : null}
            {question.passes_on && question.state === 'open' && !question.lives ? (
                <dl className="grid gap-x-4 gap-y-1 text-sm sm:grid-cols-[max-content_1fr]">
                    {[
                        [q.one, q.oneLine, stored('one')],
                        [q.another, q.anotherLine, stored('another')],
                        [q.neither, q.neitherLine],
                    ].map(([answer, ...lines]) => (
                        <div key={answer} className="sm:contents">
                            <dt className="font-medium">{answer}</dt>
                            <dd className="text-muted-foreground">{lines.filter(Boolean).join(' ')}</dd>
                        </div>
                    ))}
                </dl>
            ) : null}
            {question.joined ? <p className="text-sm">{q.joinedText(question.lives ? q.died : q.another)}</p> : null}
            {question.passed ? <p className="text-sm">{q.passedText(question.lives ? q.died : q.another)}</p> : null}
            {question.changed ? <p className="text-sm">{q.changedText}</p> : null}
            {question.state === 'open' ? (
                <PersonsTable
                    first={{
                        id: 'held',
                        title: question.passed ? q.had : q.held,
                        demographics: record.demographics,
                        death: question.held_death,
                    }}
                    others={messages.map((message) => ({
                        id: message.id,
                        title: messages.length > 1 ? q.saidAt(format.moment(message.received_at)) : q.said,
                        demographics: message.demographics,
                        death: message.death,
                        lives: message.kinds.includes('lives'),
                    }))}
                    numbers={question.numbers}
                />
            ) : (
                <>
                    <p className="flex flex-wrap items-center gap-2 text-sm">
                        <StatusBadge tone="neutral">{q.states[question.state]}</StatusBadge>
                        {question.answered_at ? format.moment(question.answered_at) : null}
                    </p>
                    {question.before ? (
                        <PersonsTable
                            first={{
                                id: 'before',
                                title: q.before,
                                demographics: question.before,
                                death: question.before_death,
                            }}
                            others={[
                                {
                                    id: 'now',
                                    title: q.now,
                                    demographics: record.demographics,
                                    death: question.held_death,
                                },
                            ]}
                            numbers={question.numbers}
                        />
                    ) : null}
                </>
            )}
            <div className="grid gap-6 sm:grid-cols-2">
                <section className="flex flex-col gap-1" aria-labelledby="linked">
                    <h2 id="linked" className="text-base font-semibold">
                        {q.linked}
                    </h2>
                    <ul className="flex flex-col gap-1 text-sm">
                        {record.identifiers.map((identifier) => (
                            <li key={handleKey(identifier.handle)} className="flex gap-3">
                                <span className="mr-auto">{identifier.domain.name}</span>
                                <span className="font-mono">{masked(identifier.last)}</span>
                            </li>
                        ))}
                    </ul>
                </section>
                {messages.length > 0 ? (
                    <section className="flex flex-col gap-1" aria-labelledby="messages">
                        <h2 id="messages" className="text-base font-semibold">
                            {q.messages}
                        </h2>
                        <ul className="flex flex-col gap-1 text-sm">
                            {messages.map((message) => (
                                <li key={message.id} className="flex gap-3">
                                    <span className="mr-auto flex flex-col">
                                        {format.moment(message.received_at)}
                                        {message.death ? (
                                            <span className="text-destructive">{reported(message.death)}</span>
                                        ) : null}
                                        <span>{namesOf(message.demographics)}</span>
                                        <span className="text-muted-foreground">
                                            {message.kinds
                                                .filter((kind) => kind !== 'death')
                                                .map((kind) => q.kinds[kind])
                                                .join(' · ')}
                                        </span>
                                    </span>
                                    <span className="shrink-0 text-muted-foreground">
                                        {q.channels[message.channel]}
                                    </span>
                                </li>
                            ))}
                        </ul>
                    </section>
                ) : null}
            </div>
            {/* On a phone it would cover half the screen, and what waits behind it. */}
            <div className="-mx-4 border-t bg-background px-4 py-3 md:sticky md:bottom-0 md:z-5 md:-mx-6 md:px-6">
                <AnswerBar question={question} />
            </div>
        </>
    );
}
