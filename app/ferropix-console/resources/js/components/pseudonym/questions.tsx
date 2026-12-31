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
    PersonSummary,
    Textarea,
    toast,
    useFormat,
} from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useState } from 'react';

import { useConsoleMessages } from '@/lang';
import { postJson, Refused } from '@/lib/fetch';
import { masked, sexWord } from '@/lib/words';
import type { Place, PseudonymQuestion, PseudonymQuestions, QuestionedPatient } from '@/types/pseudonym';

/** The pseudonyms nobody could tell the patient of, each with both patients and the answer; none draws nothing. */
export function WhoseQuestions({ questions }: Readonly<{ questions: PseudonymQuestions }>) {
    const t = useConsoleMessages();
    const w = t.whose;
    const format = useFormat();
    const [asked, setAsked] = useState<PseudonymQuestion | null>(null);
    if (questions.rows.length === 0) return null;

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
        <Card>
            <CardHeader>
                <CardTitle>
                    <h2>{w.title(format.number(questions.total))}</h2>
                </CardTitle>
                <CardDescription>{w.description}</CardDescription>
            </CardHeader>
            <CardContent>
                <ul className="divide-y">
                    {questions.rows.map((row) => (
                        <li
                            key={row.id}
                            className="grid gap-3 py-3 first:pt-0 last:pb-0 md:grid-cols-[1fr_1fr_1fr_auto] md:items-center"
                        >
                            {patient(row.first)}
                            {patient(row.second)}
                            <p className="text-sm text-muted-foreground">
                                {w.made(`${row.name} ${masked(row.last)}`, format.moment(row.made_at))}{' '}
                                {row.aside ? w.aside : w.current(row.first?.summary.name ?? t.queue.unnamed)}
                            </p>
                            <Button variant="outline" onClick={() => setAsked(row)}>
                                {w.answer}
                            </Button>
                        </li>
                    ))}
                </ul>
            </CardContent>
            {asked ? <AnswerDialog question={asked} onClose={() => setAsked(null)} /> : null}
        </Card>
    );
}

/** The answer to `question`: whose the pseudonym is, what that does to the results, and why. */
function AnswerDialog({ question, onClose }: Readonly<{ question: PseudonymQuestion; onClose: () => void }>) {
    const t = useConsoleMessages();
    const w = t.whose;
    const format = useFormat();
    const [place, setPlace] = useState<Place | ''>('');
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);

    const confirm = async () => {
        if (place === '' || reason.trim() === '') {
            toast.error(w.choose);
            return;
        }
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
                      title: [
                          one.summary.name ?? t.queue.unnamed,
                          one.summary.birth_date ? format.date(one.summary.birth_date) : t.queue.noBirthDate,
                      ].join(', '),
                      description: w.given,
                  },
              ]
            : [];

    return (
        <ConfirmDialog
            open
            onOpenChange={(open) => (open ? undefined : onClose())}
            title={w.question}
            description={w.look(`${question.name} ${masked(question.last)}`)}
            confirmLabel={w.answer}
            onConfirm={() => void confirm()}
            processing={processing}
        >
            <div className="grid gap-4">
                <ChoiceField
                    legend={w.question}
                    name="whose"
                    value={place}
                    onChange={(next) => setPlace(next as Place)}
                    choices={[
                        ...choice('first', question.first),
                        ...choice('second', question.second),
                        { value: 'neither', title: w.neither, description: w.neitherLine },
                    ]}
                />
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
