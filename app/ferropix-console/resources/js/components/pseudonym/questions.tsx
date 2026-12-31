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
import { masked, patientWords, sexWord } from '@/lib/words';
import type { Place, PseudonymQuestion, PseudonymQuestions, QuestionedPatient } from '@/types/pseudonym';

/** The pseudonyms nobody could tell the patient of, each with its patients and the answer; `asked` when an act has just left them; none draws nothing. */
export function WhoseQuestions({ questions, asked }: Readonly<{ questions: PseudonymQuestions; asked: boolean }>) {
    const w = useConsoleMessages().whose;
    const format = useFormat();
    return (
        <QuestionCard
            title={w.title(format.number(questions.total))}
            description={asked ? w.left : w.description}
            action={w.answer}
            rows={questions.rows}
        />
    );
}

/** The pseudonyms a steward left at the patient who had them, each to be answered again; none draws nothing. */
export function AnsweredWhose({ rows }: Readonly<{ rows: PseudonymQuestion[] }>) {
    const w = useConsoleMessages().whose;
    return <QuestionCard title={w.answeredTitle} description={w.answeredText} action={w.again} rows={rows} answered />;
}

type CardProps = Readonly<{
    title: string;
    description: string;
    action: string;
    rows: PseudonymQuestion[];
    answered?: boolean;
}>;

function QuestionCard({ title, description, action, rows, answered = false }: CardProps) {
    const [asked, setAsked] = useState<PseudonymQuestion | null>(null);
    if (rows.length === 0) return null;
    return (
        <Card>
            <CardHeader>
                <CardTitle>{title}</CardTitle>
                <CardDescription>{description}</CardDescription>
            </CardHeader>
            <CardContent>
                <ul className="divide-y">
                    {rows.map((row) => (
                        <QuestionItem
                            key={row.id}
                            question={row}
                            action={action}
                            answered={answered}
                            onAnswer={() => setAsked(row)}
                        />
                    ))}
                </ul>
            </CardContent>
            {asked ? <AnswerDialog question={asked} answered={answered} onClose={() => setAsked(null)} /> : null}
        </Card>
    );
}

/** One question: its patients, the pseudonym with its reveal, which is logged, and where it is shown meanwhile. */
function QuestionItem({
    question,
    action,
    answered,
    onAnswer,
}: Readonly<{ question: PseudonymQuestion; action: string; answered: boolean; onAnswer: () => void }>) {
    const t = useConsoleMessages();
    const w = t.whose;
    const format = useFormat();
    const seconds = usePage().props.preferences.revealSeconds;
    const { reveal, dialog } = useReveal((question.first ?? question.others[0])?.person ?? '', seconds);
    const madeFor =
        question.made_for === 'first'
            ? question.first
            : question.others.find((one) => one.person === question.made_for);
    const patient = (one: QuestionedPatient | undefined) =>
        one ? (
            <AppLink key={one.person} href={`/persons/${one.person}`} className="min-w-0">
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
            <div className="grid min-w-0 gap-3">{question.others.map(patient)}</div>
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
                    {madeFor
                        ? w.madeFor(format.moment(question.made_at), madeFor.summary.name ?? t.queue.unnamed)
                        : w.made(format.moment(question.made_at))}{' '}
                    {answered
                        ? null
                        : question.aside
                          ? w.aside
                          : w.current(question.first?.summary.name ?? t.queue.unnamed)}
                </p>
            </div>
            <Button variant="outline" onClick={onAnswer}>
                {action}
            </Button>
            {dialog}
        </li>
    );
}

/** The answer to `question`: whose the pseudonym is, what that does to the results, and why. */
function AnswerDialog({
    question,
    answered,
    onClose,
}: Readonly<{ question: PseudonymQuestion; answered: boolean; onClose: () => void }>) {
    const t = useConsoleMessages();
    const w = t.whose;
    const format = useFormat();
    const [place, setPlace] = useState<Place>('');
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
    // Twins can share a name and a birth date, so the numbers tell the two apart.
    const numbers = (one: QuestionedPatient) =>
        (one.numbers ?? []).map(({ domain, last }) => `${domain.name} ${masked(last)}. `).join('');
    // The first patient's record is read by a current pseudonym, so another answer empties it.
    const loses = question.aside ? null : (question.first?.summary.name ?? t.queue.unnamed);
    const effect = (value: Place) => {
        if (loses === null) return w.given;
        return value === 'first' ? w.stays : w.givenFrom(loses);
    };
    const choice = (value: Place, one: QuestionedPatient | undefined) =>
        one
            ? [
                  {
                      value,
                      title: patientWords(t, format.date, one.summary),
                      description: `${numbers(one)}${effect(value)}`,
                  },
              ]
            : [];

    return (
        <ConfirmDialog
            open
            onOpenChange={(open) => (open ? undefined : onClose())}
            title={w.question}
            description={
                loses === null || answered
                    ? w.look(question.name)
                    : `${w.look(question.name)} ${w.mix(question.name, question.others.length)}`
            }
            confirmLabel={w.answer}
            onConfirm={() => void confirm()}
            processing={processing}
        >
            <div className="grid gap-4">
                <ChoiceField
                    legend={w.of}
                    name="whose"
                    value={place}
                    onChange={(next) => setPlace(next)}
                    choices={[
                        ...(answered ? [] : choice('first', question.first)),
                        ...question.others.flatMap((one) => choice(one.person, one)),
                        {
                            value: 'neither',
                            title: w.neither(question.others.length),
                            description:
                                loses === null
                                    ? w.neitherLine(question.name)
                                    : w.neitherEmpties(question.name, loses),
                        },
                    ]}
                />
                {answered ? null : <p className="text-sm text-muted-foreground">{w.notYet}</p>}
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
