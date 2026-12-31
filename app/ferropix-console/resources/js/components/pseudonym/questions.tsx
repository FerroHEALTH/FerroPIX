// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    AppLink,
    Button,
    Card,
    CardContent,
    CardDescription,
    CardHeader,
    CardTitle,
    ChoiceField,
    ConfirmDialog,
    Label,
    MaskedIdentifier,
    PersonSummary,
    Textarea,
    toast,
    useFormat,
} from '@ferrohealth/ui';
import { router, usePage } from '@inertiajs/react';
import { useState } from 'react';

import { useReveal } from '@/components/person/reveal';
import { Missing } from '@/components/pseudonym/whose';
import { useConsoleMessages } from '@/lang';
import { postJson, Refused } from '@/lib/fetch';
import { patientWords, sexWord } from '@/lib/words';
import type { Place, PseudonymQuestion, PseudonymQuestions, QuestionedPatient } from '@/types/pseudonym';

/** The pseudonyms nobody could tell the patient of, each with both patients and the answer; none draws nothing. */
export function WhoseQuestions({ questions }: Readonly<{ questions: PseudonymQuestions }>) {
    const w = useConsoleMessages().whose;
    const format = useFormat();
    const [asked, setAsked] = useState<PseudonymQuestion | null>(null);
    if (questions.rows.length === 0) return null;
    return (
        <Card>
            <CardHeader>
                <CardTitle>{w.title(format.number(questions.total))}</CardTitle>
                <CardDescription>{w.description}</CardDescription>
            </CardHeader>
            <CardContent>
                <ul className="divide-y">
                    {questions.rows.map((row) => (
                        <QuestionItem key={row.id} question={row} onAnswer={() => setAsked(row)} />
                    ))}
                </ul>
            </CardContent>
            {asked ? <AnswerDialog question={asked} onClose={() => setAsked(null)} /> : null}
        </Card>
    );
}

/** One question: both patients, the pseudonym with its reveal, which is logged, and where it is shown meanwhile. */
function QuestionItem({ question, onAnswer }: Readonly<{ question: PseudonymQuestion; onAnswer: () => void }>) {
    const t = useConsoleMessages();
    const w = t.whose;
    const format = useFormat();
    const seconds = usePage().props.preferences.revealSeconds;
    const { reveal, dialog } = useReveal((question.first ?? question.second)?.person ?? '', seconds);
    const patient = (one: QuestionedPatient | undefined) =>
        one ? (
            <AppLink href={`/persons/${one.person}`} className="min-w-0">
                <PersonSummary
                    name={one.summary.name ?? t.queue.unnamed}
                    birthDate={one.summary.birth_date ? format.date(one.summary.birth_date) : t.queue.noBirthDate}
                    sex={sexWord(t, one.summary.gender)}
                />
            </AppLink>
        ) : null;
    return (
        <li className="grid gap-3 py-3 first:pt-0 last:pb-0 md:grid-cols-[1fr_1fr_1fr_auto] md:items-center">
            {patient(question.first)}
            {patient(question.second)}
            <div className="min-w-0 text-sm text-muted-foreground">
                <p>
                    {question.name}{' '}
                    <MaskedIdentifier
                        last={question.last}
                        label={t.person.pseudonymOf(question.name)}
                        reveal={reveal({ kind: 'question', id: question.id })}
                        seconds={seconds}
                    />
                </p>
                <p>
                    {w.made(format.moment(question.made_at))}{' '}
                    {question.aside ? w.aside : w.current(question.first?.summary.name ?? t.queue.unnamed)}
                </p>
            </div>
            <Button variant="outline" onClick={onAnswer}>
                {w.answer}
            </Button>
            {dialog}
        </li>
    );
}

/** The answer to `question`: whose the pseudonym is, what that does to the results, and why. */
function AnswerDialog({ question, onClose }: Readonly<{ question: PseudonymQuestion; onClose: () => void }>) {
    const t = useConsoleMessages();
    const w = t.whose;
    const format = useFormat();
    const [place, setPlace] = useState<Place | ''>('');
    const [reason, setReason] = useState('');
    const [missing, setMissing] = useState(false);
    const [processing, setProcessing] = useState(false);

    const confirm = async () => {
        if (place === '' || reason.trim() === '') {
            setMissing(true);
            return;
        }
        setMissing(false);
        setProcessing(true);
        try {
            const fields = { whose: place, reason: reason.trim() };
            await postJson(`/questions/pseudonyms/${question.id}/answer`, fields);
            toast.success(w.saved);
            onClose();
            router.reload();
        } catch (error) {
            toast.error(error instanceof Refused && error.status === 409 ? w.changed : w.refused);
        } finally {
            setProcessing(false);
        }
    };
    const choice = (value: Place, one: QuestionedPatient | undefined) =>
        one
            ? [
                  {
                      value,
                      title: patientWords(t, format.date, one.summary),
                      description: value === 'first' && !question.aside ? w.stays : w.given,
                  },
              ]
            : [];

    return (
        <ConfirmDialog
            open
            onOpenChange={(open) => (open ? undefined : onClose())}
            title={w.question}
            description={w.look(question.name)}
            confirmLabel={w.answer}
            onConfirm={() => void confirm()}
            processing={processing}
        >
            <div className="grid gap-4">
                <ChoiceField
                    legend={w.of}
                    name="whose"
                    value={place}
                    onChange={(next) => setPlace(next as Place)}
                    choices={[
                        ...choice('first', question.first),
                        ...choice('second', question.second),
                        { value: 'neither', title: w.neither, description: w.neitherLine(question.name) },
                    ]}
                />
                <p className="text-sm text-muted-foreground">{w.notYet}</p>
                {missing ? <Missing /> : null}
                <div className="grid gap-2">
                    <Label htmlFor="whose-reason">{w.reason}</Label>
                    <Textarea
                        id="whose-reason"
                        value={reason}
                        maxLength={500}
                        required
                        onChange={(event) => setReason(event.target.value)}
                    />
                </div>
            </div>
        </ConfirmDialog>
    );
}
