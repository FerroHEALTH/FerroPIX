// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    Button,
    ChoiceField,
    ConfirmDialog,
    DefinitionList,
    ErrorState,
    Input,
    Label,
    PersonSummary,
    Sheet,
    SheetContent,
    SheetDescription,
    SheetFooter,
    SheetHeader,
    SheetTitle,
    Textarea,
    useFormat,
} from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useEffect, useRef, useState, type FormEvent } from 'react';

import { WhoseField } from '@/components/pseudonym/whose';
import { ConflictAlert } from '@/components/identifier-conflict';
import { shortId } from '@/components/pair/decide';
import { useConsoleMessages } from '@/lang';
import { postJson, Refused } from '@/lib/fetch';
import { masked, patientWords, sexWord } from '@/lib/words';
import type { Outcome, Party, Preview } from '@/types/person';
import type { Whose } from '@/types/pseudonym';

/** One person of a preview: what tells it from the other, down to its identifiers. */
function PartyFacts({ party }: Readonly<{ party: Party }>) {
    const t = useConsoleMessages();
    const m = t.merge;
    const format = useFormat();
    const { name, birth_date, gender } = party.summary;
    return (
        <div className="flex min-w-0 flex-col gap-1">
            <PersonSummary
                name={name ?? m.unnamed}
                birthDate={birth_date ? format.date(birth_date) : m.noBirthDate}
                sex={sexWord(t, gender)}
            />
            <span className="font-mono text-xs break-all text-muted-foreground">{party.id}</span>
            {party.identifiers.length === 0 ? null : (
                <ul className="text-sm" aria-label={m.identifiers}>
                    {party.identifiers.map((row, at) => (
                        // Two numbers of one domain may be masked alike, so a row's place tells them apart.
                        <li key={`${row.domain.system}-${at}`}>
                            {row.domain.name} <span className="font-mono">{masked(row.last)}</span>
                        </li>
                    ))}
                </ul>
            )}
        </div>
    );
}

/** The change table of a preview: who survives, what moves and who is told. */
function Effect({ preview }: Readonly<{ preview: Preview }>) {
    const m = useConsoleMessages().merge;
    const format = useFormat();
    const listed = (rows: Preview['identifiers']) =>
        rows.map((row) => `${row.domain.name} ${masked(row.last)}`).join(', ');
    const moves = listed(preview.identifiers);
    const stays = listed(preview.stays ?? []);
    const removes = listed(preview.removes ?? []);
    return (
        <DefinitionList
            items={[
                { id: 'survivor', label: m.survivor, value: <PartyFacts party={preview.survivor} /> },
                {
                    id: 'merged',
                    label: m.merged,
                    value: preview.merged ? <PartyFacts party={preview.merged} /> : m.noSecond,
                },
                { id: 'moves', label: m.moves, value: moves === '' ? m.nothing : moves },
                ...(stays === '' ? [] : [{ id: 'stays', label: m.stays, value: stays }]),
                ...(removes === '' ? [] : [{ id: 'removes', label: m.removes, value: removes }]),
                {
                    id: 'pseudonyms',
                    label: m.pseudonyms,
                    value:
                        preview.pseudonyms.length === 0
                            ? m.nothing
                            : preview.pseudonyms.map((row) => `${row.name} ${masked(row.last)}`).join(', '),
                },
                { id: 'told', label: m.told, value: m.subscriptions(format.number(preview.subscriptions)) },
                // An undo leaves the pairs the merge closed as they are.
                ...(preview.revert
                    ? []
                    : [
                          {
                              id: 'closed',
                              label: m.closed,
                              value:
                                  preview.candidates.length === 0
                                      ? m.nothing
                                      : format.number(preview.candidates.length),
                          },
                      ]),
            ]}
        />
    );
}

/** The reason field every merge and undo asks for. */
function Reason({ value, onChange }: Readonly<{ value: string; onChange: (value: string) => void }>) {
    const m = useConsoleMessages().merge;
    return (
        <div className="grid gap-2">
            <Label htmlFor="merge-reason">{m.reason}</Label>
            <Textarea
                id="merge-reason"
                value={value}
                maxLength={500}
                required
                onChange={(event) => onChange(event.target.value)}
            />
        </div>
    );
}

/** Why a preview, a merge or an undo did not happen, as its words are keyed. */
type Failure = 'refused' | 'unreachable' | 'stale' | 'laterMerge' | 'identifierConflict' | 'rejected' | 'unconfirmed';

/** Whether the server refused the request itself; anything else is a server that did not answer. */
function isRefusal(error: unknown): error is Refused {
    return error instanceof Refused && error.status < 500;
}

/** Why there is no preview. */
function previewFailure(error: unknown): Failure {
    return isRefusal(error) ? 'refused' : 'unreachable';
}

/** Why the change was not made; without an answer nobody knows whether it was. */
function changeFailure(error: unknown): Failure {
    if (!isRefusal(error)) return 'unconfirmed';
    if (error.refusal === 'later-merge') return 'laterMerge';
    if (error.refusal === 'identifier-conflict') return 'identifierConflict';
    return error.status === 409 ? 'stale' : 'rejected';
}

/** "Merge into…": a side sheet that previews merging this person into another, then merges. */
export function MergeSheet({
    person,
    open,
    onOpenChange,
}: Readonly<{ person: string; open: boolean; onOpenChange: (open: boolean) => void }>) {
    const m = useConsoleMessages().merge;
    const [other, setOther] = useState('');
    const [keep, setKeep] = useState<'this' | 'other'>('this');
    const [preview, setPreview] = useState<Preview | null>(null);
    const [failure, setFailure] = useState<Failure | null>(null);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);
    // The preview last asked for. Every change of the form moves on, so a late answer to an earlier
    // form never shows beside the changed one.
    const asked = useRef(0);

    const clear = () => {
        asked.current += 1;
        setPreview(null);
        setFailure(null);
        setReason('');
    };
    const ask = async (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        clear();
        const mine = asked.current;
        try {
            const read = await postJson<Preview>(`/persons/${person}/merge/preview`, { other: other.trim(), keep });
            if (mine === asked.current) setPreview(read);
        } catch (error) {
            if (mine === asked.current) setFailure(previewFailure(error));
        }
    };
    const merge = async () => {
        if (!preview?.merged || preview.conflicts.length > 0 || reason.trim() === '') {
            return;
        }
        setProcessing(true);
        try {
            // The merge names the two persons the steward saw, never the form's.
            const made = await postJson<Outcome>(`/persons/${person}/merge`, {
                survivor: preview.survivor.id,
                survivor_version: preview.survivor.version,
                merged: preview.merged.id,
                merged_version: preview.merged.version,
                reason: reason.trim(),
            });
            router.visit(`/persons/${made.survivor}`);
        } catch (error) {
            clear();
            setFailure(changeFailure(error));
        } finally {
            setProcessing(false);
        }
    };

    return (
        <Sheet open={open} onOpenChange={onOpenChange}>
            <SheetContent size="lg" className="flex flex-col gap-4">
                <SheetHeader>
                    <SheetTitle>{m.title}</SheetTitle>
                    <SheetDescription>{m.description}</SheetDescription>
                </SheetHeader>
                <div className="flex flex-col gap-4 overflow-y-auto px-4">
                    <form onSubmit={ask} className="flex flex-col gap-4">
                        <div className="grid gap-2">
                            <Label htmlFor="merge-other">{m.into}</Label>
                            <Input
                                id="merge-other"
                                value={other}
                                disabled={processing}
                                onChange={(event) => {
                                    setOther(event.target.value);
                                    clear();
                                }}
                                placeholder={m.intoPlaceholder}
                                autoComplete="off"
                                required
                            />
                        </div>
                        <ChoiceField
                            legend={m.keep}
                            name="keep"
                            choices={[
                                { value: 'this', title: m.keepThis },
                                { value: 'other', title: m.keepOther },
                            ]}
                            value={keep}
                            onChange={(value) => {
                                setKeep(value === 'other' ? 'other' : 'this');
                                clear();
                            }}
                        />
                        <Button type="submit" variant="outline" className="self-start" disabled={processing}>
                            {m.preview}
                        </Button>
                    </form>
                    {failure ? <ErrorState title={m[failure]} /> : null}
                    {preview ? (
                        <>
                            <ConflictAlert conflicts={preview.conflicts} />
                            <Effect preview={preview} />
                            {preview.conflicts.length > 0 ? null : <Reason value={reason} onChange={setReason} />}
                        </>
                    ) : null}
                </div>
                <SheetFooter>
                    <Button
                        variant="destructive"
                        disabled={!preview || reason.trim() === '' || processing}
                        onClick={merge}
                    >
                        {m.confirm}
                    </Button>
                </SheetFooter>
            </SheetContent>
        </Sheet>
    );
}

/** "Undo latest merge": a dialog that previews what undoing `merge` restores, then undoes it. */
export function UndoDialog({
    person,
    merge,
    open,
    onOpenChange,
}: Readonly<{ person: string; merge: string; open: boolean; onOpenChange: (open: boolean) => void }>) {
    const t = useConsoleMessages();
    const m = t.merge;
    const format = useFormat();
    const [preview, setPreview] = useState<Preview | null>(null);
    const [failure, setFailure] = useState<Failure | null>(null);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);
    // Whose the results are: `null` until the server asks, empty until the steward says.
    const [whose, setWhose] = useState<Whose | '' | null>(null);
    const [missing, setMissing] = useState(false);
    // Raised to read the preview again after a failure.
    const [round, setRound] = useState(0);

    useEffect(() => {
        if (!open) {
            return;
        }
        let shown = true;
        postJson<Preview>(`/persons/${person}/undo/preview`, { merge })
            .then((read) => shown && setPreview(read))
            .catch((error: unknown) => shown && setFailure(previewFailure(error)));
        return () => {
            shown = false;
            setPreview(null);
            setFailure(null);
            setWhose(null);
            setMissing(false);
        };
    }, [open, person, merge, round]);
    const undo = async () => {
        if (!preview?.revert || preview.first_revert || reason.trim() === '') {
            return;
        }
        if (whose === '') {
            setMissing(true);
            return;
        }
        setProcessing(true);
        try {
            // The undo names the merge the steward saw.
            await postJson<Outcome>(`/persons/${person}/undo`, {
                merge: preview.revert,
                survivor_version: preview.survivor.version,
                reason: reason.trim(),
                ...(whose ? { pseudonyms: whose } : {}),
            });
            router.visit(`/persons/${person}`);
        } catch (error) {
            if (isRefusal(error) && error.refusal === 'whose-pseudonym') {
                setWhose('');
            } else {
                setPreview(null);
                setFailure(changeFailure(error));
            }
        } finally {
            setProcessing(false);
        }
    };

    return (
        <ConfirmDialog
            open={open}
            onOpenChange={onOpenChange}
            title={m.undoTitle}
            description={m.undoDescription}
            confirmLabel={m.undo}
            onConfirm={undo}
            destructive
            processing={processing}
        >
            {failure ? (
                <ErrorState
                    title={failure === 'refused' ? m.undoRefused : m[failure]}
                    onRetry={() => setRound((before) => before + 1)}
                />
            ) : null}
            {preview ? (
                <div className="grid gap-4">
                    <Effect preview={preview} />
                    {preview.first_revert ? (
                        <p>{m.undoFirst(shortId(preview.first_revert))}</p>
                    ) : (
                        <>
                            {whose === null ? null : (
                                <WhoseField
                                    staying={m.staying(patientWords(t, format.date, preview.survivor.summary))}
                                    leaving={m.leaving(patientWords(t, format.date, preview.merged?.summary ?? {}))}
                                    value={whose}
                                    missing={missing}
                                    onChange={(chosen) => {
                                        setWhose(chosen);
                                        setMissing(false);
                                    }}
                                />
                            )}
                            <Reason value={reason} onChange={setReason} />
                        </>
                    )}
                </div>
            ) : null}
        </ConfirmDialog>
    );
}
