// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { AppLink, Button, ConfirmDialog, ErrorState, Label, Textarea, buttonVariants, toast } from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useRef, useState } from 'react';

import { useJoins } from '@/components/question/joins';
import { useConsoleMessages } from '@/lang';
import { postJson, Refused } from '@/lib/fetch';
import type { Question, QuestionVerdict } from '@/types/question';

type Act = QuestionVerdict | 'undo';

/** Which sentence says why the answer was refused. */
function failure(refusal: Refused): 'stillOnePerson' | 'messageRefused' | 'retired' | 'changed' | 'refused' {
    if (refusal.refusal === 'still-one-person') return 'stillOnePerson';
    if (refusal.refusal === 'message-refused') return 'messageRefused';
    if (refusal.refusal === 'retired') return 'retired';
    return refusal.status === 409 ? 'changed' : 'refused';
}

/**
 * The reason and what a steward says: one patient or another patient while the question is open, and the undo once
 * it is answered. Each names its effect before it is confirmed, and a refusal shows in place.
 */
export function AnswerBar({ question }: Readonly<{ question: Question }>) {
    const q = useConsoleMessages().questions;
    const joins = useJoins();
    const [reason, setReason] = useState('');
    const [asking, setAsking] = useState<Act | null>(null);
    const [refusal, setRefusal] = useState<Refused | null>(null);
    const [processing, setProcessing] = useState(false);
    const why = refusal && failure(refusal);
    const field = useRef<HTMLTextAreaElement>(null);
    const last = question.messages.at(-1);
    // A FHIR message states the whole patient, so what it leaves out goes.
    const whole = question.messages.some((message) => message.channel === 'fhir');

    // The same two answers say whether the patient lives when that is all that is asked.
    const one = question.lives ? q.lives : q.one;
    const another = question.lives ? q.died : q.another;

    // "One patient" keeps a death, so one that went was answered with "the patient lives".
    const revived = Boolean(question.before_death) && !question.held_death;

    // What "another patient" deletes can be of the former patient once the number passed on.
    const apart = question.death ? q.anotherDeathText : q.anotherText;
    const kept = question.passes_on ? q.anotherNextText : apart;
    const deleted = question.lives ? q.diedText : question.passed ? q.anotherPassedText : kept;

    // The next patient keeps the number they were given.
    const given = question.passes_on && question.state === 'another-patient';

    const words: Record<Act, { title: string; text: string; confirm: string; saved: string }> = {
        'one-patient': {
            title: question.lives ? q.livesTitle : q.oneTitle,
            text: [
                question.lives ? q.livesText : q.oneText,
                whole && q.oneWholeText,
                question.joins && joins(question.joins),
            ]
                .filter(Boolean)
                .join(' '),
            confirm: one,
            saved: question.lives ? q.savedLives : q.savedOne,
        },
        'another-patient': {
            title: question.lives ? q.diedTitle : q.anotherTitle,
            text: deleted,
            confirm: another,
            saved: question.lives ? q.savedDied : q.savedAnother,
        },
        undo: {
            title: q.undoTitle,
            text: question.state === 'one-patient' ? (revived ? q.undoLivesText : q.undoOneText) : q.undoAnotherText,
            confirm: q.undo,
            saved: q.undone,
        },
    };
    const start = (act: Act) => (reason.trim() === '' ? field.current?.focus() : setAsking(act));
    const confirm = async (act: Act) => {
        setProcessing(true);
        setRefusal(null);
        const read = { version: String(question.record.head_version), reason: reason.trim() };
        try {
            const made: { written: boolean } = await (act === 'undo'
                ? postJson(`/questions/${question.id}/undo`, read)
                : postJson(`/questions/${question.id}/answer`, { ...read, verdict: act, message: last?.id ?? '' }));
            toast.success(made.written ? words[act].saved : q.savedNothing);
            router.visit('/questions');
        } catch (error) {
            setRefusal(error instanceof Refused ? error : new Refused(503));
        } finally {
            setAsking(null);
            setProcessing(false);
        }
    };

    return (
        <div className="flex flex-col gap-3">
            {refusal === null || why === null ? null : (
                <ErrorState
                    status={refusal.status}
                    title={q[why]}
                    description={why === 'stillOnePerson' ? q.stillOnePersonText : undefined}
                    onRetry={why === 'changed' ? () => router.reload() : undefined}
                />
            )}
            {why === 'stillOnePerson' ? (
                <AppLink
                    href={`/persons/${question.record.person}?tab=history`}
                    className={buttonVariants({ variant: 'outline', className: 'self-center' })}
                >
                    {q.personHistory}
                </AppLink>
            ) : null}
            <div className="grid gap-2">
                <Label htmlFor="question-reason">{q.reason}</Label>
                <Textarea
                    id="question-reason"
                    ref={field}
                    value={reason}
                    onChange={(event) => setReason(event.target.value)}
                    maxLength={500}
                    rows={2}
                    aria-describedby="question-reason-hint"
                />
                <p id="question-reason-hint" className="text-sm text-muted-foreground">
                    {q.reasonHint}
                </p>
            </div>
            <div className="flex flex-wrap justify-end gap-2">
                {question.state === 'open' ? (
                    <>
                        <Button variant="outline" disabled={processing} onClick={() => start('another-patient')}>
                            {another}
                        </Button>
                        <Button
                            variant="outline"
                            disabled={processing || question.joined || question.passed}
                            onClick={() => start('one-patient')}
                        >
                            {one}
                        </Button>
                    </>
                ) : (
                    <Button
                        variant="outline"
                        disabled={processing || question.changed || given}
                        onClick={() => start('undo')}
                    >
                        {q.undo}
                    </Button>
                )}
            </div>
            <ConfirmDialog
                open={asking !== null}
                onOpenChange={(open) => (open ? undefined : setAsking(null))}
                title={asking ? words[asking].title : ''}
                description={asking ? words[asking].text : ''}
                confirmLabel={asking ? words[asking].confirm : ''}
                onConfirm={() => (asking ? void confirm(asking) : undefined)}
                processing={processing}
            />
        </div>
    );
}
