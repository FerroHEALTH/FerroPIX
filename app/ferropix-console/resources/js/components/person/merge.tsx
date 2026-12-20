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
import { useEffect, useState, type FormEvent } from 'react';

import { useConsoleMessages } from '@/lang';
import { postJson } from '@/lib/fetch';
import { masked } from '@/lib/words';
import type { Preview } from '@/types/person';

/** The change table of a preview: who survives, what moves and who is told. */
function Effect({ preview }: Readonly<{ preview: Preview }>) {
    const m = useConsoleMessages().merge;
    const format = useFormat();
    const moves = preview.identifiers.map((row) => `${row.domain.name} ${masked(row.last)}`).join(', ');
    return (
        <DefinitionList
            items={[
                {
                    id: 'survivor',
                    label: m.survivor,
                    value: `${preview.survivor.name ?? m.unnamed} · ${preview.survivor.id}`,
                },
                { id: 'merged', label: m.merged, value: `${preview.merged.name ?? m.unnamed} · ${preview.merged.id}` },
                { id: 'moves', label: m.moves, value: moves === '' ? m.nothing : moves },
                {
                    id: 'pseudonyms',
                    label: m.pseudonyms,
                    value:
                        preview.pseudonyms.length === 0
                            ? m.nothing
                            : preview.pseudonyms.map((row) => `${row.name} ${masked(row.last)}`).join(', '),
                },
                { id: 'told', label: m.told, value: m.subscriptions(format.number(preview.subscriptions)) },
                {
                    id: 'closed',
                    label: m.closed,
                    value: preview.candidates.length === 0 ? m.nothing : format.number(preview.candidates.length),
                },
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
    const [refused, setRefused] = useState(false);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);

    const ask = async (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        setRefused(false);
        setPreview(null);
        try {
            setPreview(await postJson<Preview>(`/persons/${person}/merge/preview`, { other: other.trim(), keep }));
        } catch {
            setRefused(true);
        }
    };
    const merge = () => {
        if (!preview || reason.trim() === '') {
            return;
        }
        router.post(
            `/persons/${person}/merge`,
            {
                other: other.trim(),
                keep,
                survivor_version: preview.survivor.version,
                merged_version: preview.merged.version,
                reason: reason.trim(),
            },
            { onStart: () => setProcessing(true), onFinish: () => setProcessing(false) },
        );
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
                                onChange={(event) => setOther(event.target.value)}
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
                                setPreview(null);
                            }}
                        />
                        <Button type="submit" variant="outline" className="self-start">
                            {m.preview}
                        </Button>
                    </form>
                    {refused ? <ErrorState title={m.refused} /> : null}
                    {preview ? (
                        <>
                            <Effect preview={preview} />
                            <Reason value={reason} onChange={setReason} />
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
    const m = useConsoleMessages().merge;
    const [preview, setPreview] = useState<Preview | null>(null);
    const [refused, setRefused] = useState(false);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);

    useEffect(() => {
        if (!open || preview || refused) {
            return;
        }
        postJson<Preview>(`/persons/${person}/undo/preview`, { merge })
            .then(setPreview)
            .catch(() => setRefused(true));
    }, [open, preview, refused, person, merge]);
    const undo = () => {
        if (!preview || reason.trim() === '') {
            return;
        }
        router.post(
            `/persons/${person}/undo`,
            { merge, survivor_version: preview.survivor.version, reason: reason.trim() },
            { onStart: () => setProcessing(true), onFinish: () => setProcessing(false) },
        );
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
            {refused ? <ErrorState title={m.refused} /> : null}
            {preview ? (
                <div className="grid gap-4">
                    <Effect preview={preview} />
                    <Reason value={reason} onChange={setReason} />
                </div>
            ) : null}
        </ConfirmDialog>
    );
}
