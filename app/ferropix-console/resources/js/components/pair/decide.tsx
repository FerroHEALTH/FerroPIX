// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import {
    Button,
    ConfirmDialog,
    ErrorState,
    Input,
    Label,
    Textarea,
    isSingleKey,
    toast,
    useFormat,
} from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useEffect, useRef, useState } from 'react';

import { useConsoleMessages } from '@/lang';
import { postJson, Refused } from '@/lib/fetch';
import type { Decided, Pair, Verdict } from '@/types/pair';

/** A short name for a minted id: its last eight characters, which differ between ids minted together. */
export function shortId(id: string): string {
    return id.slice(-8);
}

/** The day a week from today, `YYYY-MM-DD`, the deferral's first offer. */
function weekAhead(): string {
    return new Date(Date.now() + 7 * 86_400_000).toISOString().slice(0, 10);
}

/**
 * The reason and the three decisions on a pair. A link that merges two
 * persons names its effect before it is confirmed, a deferral asks its day,
 * and a refusal, such as a record that changed, shows in place.
 * `l`, `n` and `d` start a decision.
 */
export function DecisionBar({ pair, onDecided }: Readonly<{ pair: Pair; onDecided: (decided: Decided) => void }>) {
    const t = useConsoleMessages();
    const d = t.decide;
    const format = useFormat();
    const [reason, setReason] = useState('');
    const [asking, setAsking] = useState<Verdict | null>(null);
    const [until, setUntil] = useState(weekAhead);
    const [refusal, setRefusal] = useState<number | null>(null);
    const [processing, setProcessing] = useState(false);
    const reasonField = useRef<HTMLTextAreaElement>(null);
    const blank = reason.trim() === '';

    const decide = async (verdict: Verdict) => {
        setProcessing(true);
        setRefusal(null);
        try {
            const decided = await postJson<Decided>(`/pairs/${pair.id}/decide`, {
                verdict,
                until: verdict === 'defer' ? until : '',
                a_version: String(pair.a.version),
                b_version: String(pair.b.version),
                reason: reason.trim(),
            });
            const name = shortId(pair.id);
            if (verdict === 'link') {
                toast.success(d.linked(name), {
                    description: pair.merges ? d.linkedMerge : undefined,
                    action: decided.merge
                        ? { label: d.undo, onClick: () => router.visit(`/merges/${decided.merge}`) }
                        : undefined,
                });
            } else if (verdict === 'defer') {
                toast.success(d.deferredUntil(name, format.date(until)));
            } else {
                toast.success(d.notMatched(name));
            }
            setAsking(null);
            setReason('');
            onDecided(decided);
        } catch (error) {
            setAsking(null);
            setRefusal(error instanceof Refused ? error.status : 503);
        } finally {
            setProcessing(false);
        }
    };
    const start = (verdict: Verdict) => {
        if (blank) {
            reasonField.current?.focus();
            return;
        }
        if (verdict === 'not-a-match') {
            void decide(verdict);
        } else {
            setAsking(verdict);
        }
    };

    useEffect(() => {
        const onKey = (event: KeyboardEvent) => {
            if (!isSingleKey(event) || asking) {
                return;
            }
            const verdict = ({ l: 'link', n: 'not-a-match', d: 'defer' } as const)[event.key];
            if (verdict) {
                event.preventDefault();
                start(verdict);
            }
        };
        window.addEventListener('keydown', onKey);
        return () => window.removeEventListener('keydown', onKey);
    });

    return (
        <div className="flex flex-col gap-3">
            {refusal === null ? null : (
                <ErrorState
                    status={refusal}
                    title={refusal === 409 ? d.changed : d.refused}
                    onRetry={refusal === 409 ? () => router.reload() : undefined}
                />
            )}
            <div className="grid gap-2">
                <Label htmlFor={`reason-${pair.id}`}>{d.reason}</Label>
                <Textarea
                    id={`reason-${pair.id}`}
                    ref={reasonField}
                    value={reason}
                    onChange={(event) => setReason(event.target.value)}
                    maxLength={500}
                    rows={2}
                    aria-describedby={`reason-${pair.id}-hint`}
                />
                <p id={`reason-${pair.id}-hint`} className="text-sm text-muted-foreground">
                    {d.reasonHint}
                </p>
            </div>
            <div className="flex flex-wrap justify-end gap-2">
                <Button variant="outline" disabled={processing} onClick={() => start('defer')}>
                    {d.defer}
                </Button>
                <Button variant="outline" disabled={processing} onClick={() => start('not-a-match')}>
                    {d.notAMatch}
                </Button>
                <Button disabled={processing} onClick={() => start('link')}>
                    {d.link}
                </Button>
            </div>
            <ConfirmDialog
                open={asking === 'link'}
                onOpenChange={(open) => setAsking(open ? 'link' : null)}
                title={d.linkTitle}
                description={
                    pair.merges
                        ? d.linkMerges(pair.link.moves.length, format.number(pair.link.moves.length))
                        : d.linkJoins
                }
                confirmLabel={d.link}
                onConfirm={() => void decide('link')}
                processing={processing}
            />
            <ConfirmDialog
                open={asking === 'defer'}
                onOpenChange={(open) => setAsking(open ? 'defer' : null)}
                title={d.deferTitle}
                description={d.deferDescription}
                confirmLabel={d.defer}
                onConfirm={() => void decide('defer')}
                processing={processing}
            >
                <div className="grid gap-2">
                    <Label htmlFor={`until-${pair.id}`}>{d.until}</Label>
                    <Input
                        id={`until-${pair.id}`}
                        type="date"
                        value={until}
                        min={new Date(Date.now() + 86_400_000).toISOString().slice(0, 10)}
                        onChange={(event) => setUntil(event.target.value)}
                    />
                </div>
            </ConfirmDialog>
        </div>
    );
}
