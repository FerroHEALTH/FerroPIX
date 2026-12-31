// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { ConfirmDialog, Label, Textarea, toast } from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useState } from 'react';

import { WhoseField } from '@/components/pseudonym/whose';
import { useConsoleMessages } from '@/lang';
import { postJson, Refused } from '@/lib/fetch';
import type { SourceRecord } from '@/types/person';
import type { Whose } from '@/types/pseudonym';

/**
 * Takes one record out of `person` into a person of its own: asks the steward's reason, posts it with the version
 * the page shows, and opens the person the record got. When results were filed while both were one patient, it asks
 * whose they are before anything changes.
 */
export function useSeparate(person: string) {
    const messages = useConsoleMessages();
    const t = messages.separate;
    const [record, setRecord] = useState<SourceRecord | null>(null);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);
    // Whose the results are: `null` until the server asks, empty until the steward says.
    const [whose, setWhose] = useState<Whose | '' | null>(null);

    const separate = (asked: SourceRecord) => {
        setReason('');
        setWhose(null);
        setRecord(asked);
    };
    const confirm = async () => {
        if (!record || reason.trim() === '') {
            return;
        }
        if (whose === '') {
            toast.error(messages.whose.choose);
            return;
        }
        setProcessing(true);
        try {
            const separated = await postJson<{ person: string }>(`/persons/${person}/separate`, {
                record: record.id,
                version: String(record.version),
                reason: reason.trim(),
                ...(whose ? { pseudonyms: whose } : {}),
            });
            setRecord(null);
            router.visit(`/persons/${separated.person}`);
        } catch (error) {
            if (error instanceof Refused && error.refusal === 'whose-pseudonym') {
                setWhose('');
            } else if (error instanceof Refused && error.refusal === 'later-merge') {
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
            {whose === null ? null : (
                <WhoseField
                    staying={t.staying}
                    leaving={t.leaving(record?.domain.name ?? '')}
                    value={whose}
                    onChange={setWhose}
                />
            )}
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
