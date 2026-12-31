// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { ConfirmDialog, Label, Textarea, toast } from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useState } from 'react';

import { questionsLeft } from '@/components/pseudonym/whose';
import { useConsoleMessages } from '@/lang';
import { postJson, Refused } from '@/lib/fetch';
import type { SourceRecord } from '@/types/person';

/**
 * Takes one record out of `person` into a person of its own: asks the steward's reason, posts it with the version
 * the page shows, and opens the question whose the results are that were filed while both were one patient, or the person the
 * record got when there is none.
 */
export function useSeparate(person: string) {
    const messages = useConsoleMessages();
    const t = messages.separate;
    const [record, setRecord] = useState<SourceRecord | null>(null);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);

    const separate = (asked: SourceRecord) => {
        setReason('');
        setRecord(asked);
    };
    const confirm = async () => {
        if (!record || reason.trim() === '') {
            return;
        }
        setProcessing(true);
        try {
            const separated = await postJson<{ person: string; questions: string[] }>(`/persons/${person}/separate`, {
                record: record.id,
                version: String(record.version),
                reason: reason.trim(),
            });
            setRecord(null);
            router.visit(questionsLeft(separated.questions) ?? `/persons/${separated.person}`);
        } catch (error) {
            if (error instanceof Refused && error.refusal === 'later-merge') {
                toast.error(messages.merge.laterMerge);
            } else {
                toast.error(t.refused);
            }
        } finally {
            setProcessing(false);
        }
    };

    const dialog = (
        <ConfirmDialog
            open={record !== null}
            onOpenChange={(open) => (open ? undefined : setRecord(null))}
            title={t.title(record?.domain.name ?? '')}
            description={t.description}
            confirmLabel={t.confirm}
            onConfirm={confirm}
            processing={processing}
        >
            <div className="grid gap-2">
                <Label htmlFor="separate-reason">{t.reason}</Label>
                <Textarea
                    id="separate-reason"
                    value={reason}
                    maxLength={500}
                    required
                    onChange={(event) => setReason(event.target.value)}
                />
            </div>
        </ConfirmDialog>
    );
    return { separate, dialog };
}
