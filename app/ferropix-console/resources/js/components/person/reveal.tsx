// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { ConfirmDialog, Label, Textarea, toast } from '@ferrohealth/ui';
import { useState } from 'react';

import { useConsoleMessages } from '@/lang';
import { postJson } from '@/lib/fetch';
import type { Revealed } from '@/types/person';

/** What a reveal names: the kind of handle and its id. */
export type Handle = { kind: 'record' | 'carried' | 'pseudonym' | 'question'; id: string };

type Asking = { handle: Handle; resolve: (value: string | null) => void };

/**
 * The reveal of one masked value: asks the steward's reason, posts it, and hands the value to the
 * `MaskedIdentifier` that asked. The value stays in that component's state for its seconds.
 */
export function useReveal(person: string, seconds: number) {
    const t = useConsoleMessages().reveal;
    const [asking, setAsking] = useState<Asking | null>(null);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);

    const reveal = (handle: Handle) => () =>
        new Promise<string | null>((resolve) => {
            setReason('');
            setAsking({ handle, resolve });
        });

    const close = () => {
        asking?.resolve(null);
        setAsking(null);
    };
    const confirm = async () => {
        if (!asking || reason.trim() === '') {
            return;
        }
        setProcessing(true);
        try {
            const revealed = await postJson<Revealed>(`/persons/${person}/reveal`, {
                kind: asking.handle.kind,
                id: asking.handle.id,
                reason: reason.trim(),
            });
            asking.resolve(revealed.value);
        } catch {
            toast.error(t.refused);
            asking.resolve(null);
        } finally {
            setProcessing(false);
            setAsking(null);
        }
    };

    const dialog = (
        <ConfirmDialog
            open={asking !== null}
            onOpenChange={(open) => (open ? undefined : close())}
            title={t.title}
            description={t.description(seconds)}
            confirmLabel={t.confirm}
            onConfirm={confirm}
            processing={processing}
        >
            <div className="grid gap-2">
                <Label htmlFor="reveal-reason">{t.reason}</Label>
                <Textarea
                    id="reveal-reason"
                    value={reason}
                    maxLength={500}
                    required
                    onChange={(event) => setReason(event.target.value)}
                />
            </div>
        </ConfirmDialog>
    );
    return { reveal, dialog };
}
