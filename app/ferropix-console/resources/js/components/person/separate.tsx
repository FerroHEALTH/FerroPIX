// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { ConfirmDialog, Label, Textarea, toast, useFormat } from '@ferrohealth/ui';
import { router } from '@inertiajs/react';
import { useState } from 'react';

import { WhoseField } from '@/components/pseudonym/whose';
import { useConsoleMessages } from '@/lang';
import { postJson, Refused } from '@/lib/fetch';
import { patientWords, recordSummary } from '@/lib/words';
import type { SourceRecord } from '@/types/person';
import type { Whose } from '@/types/pseudonym';

/**
 * Takes one record of `records` out of `person` into a person of its own: asks the steward's reason, posts it with the version
 * the page shows, and opens the person the record got. When results were filed while both were one patient, it asks
 * whose they are before anything changes.
 */
export function useSeparate(person: string, records: readonly SourceRecord[]) {
    const messages = useConsoleMessages();
    const t = messages.separate;
    const format = useFormat();
    const [record, setRecord] = useState<SourceRecord | null>(null);
    const [reason, setReason] = useState('');
    const [processing, setProcessing] = useState(false);
    // Whose the results are: `null` until the server asks, empty until the steward says.
    const [whose, setWhose] = useState<Whose | '' | null>(null);
    const [missing, setMissing] = useState(false);

    const separate = (asked: SourceRecord) => {
        setReason('');
        setWhose(null);
        setMissing(false);
        setRecord(asked);
    };
    const confirm = async () => {
        if (!record || reason.trim() === '') {
            return;
        }
        if (whose === '') {
            setMissing(true);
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

    const others = records.filter((one) => one.id !== record?.id && one.state === 'active');
    const words = (one?: SourceRecord) => patientWords(messages, format.date, recordSummary(one));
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
                    staying={t.staying(words(others[0]))}
                    leaving={t.leaving(words(record ?? undefined), record?.domain.name ?? '')}
                    value={whose}
                    missing={missing}
                    onChange={(chosen) => {
                        setWhose(chosen);
                        setMissing(false);
                    }}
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
