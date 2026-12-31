// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { ConsoleMessages } from '@/lang/en';
import type { SourceRecord, Summary } from '@/types/person';

/** The word for the administrative gender `gender` in `t`'s language; an unknown code reads as unknown. */
export function sexWord(t: ConsoleMessages, gender?: string): string {
    return gender !== undefined && gender in t.sex ? t.sex[gender as keyof ConsoleMessages['sex']] : t.sex.unknown;
}

/** An identifier shown without a reveal: the dots `MaskedIdentifier` draws and its `last` characters, kept on one line. */
export function masked(last: string): string {
    return `••••\u00a0${last}`;
}

/** A patient told from another in a sentence: the name and the birth date, as `t` and `date` write them. */
export function patientWords(t: ConsoleMessages, date: (value: string) => string, patient: Summary): string {
    return [patient.name ?? t.queue.unnamed, patient.birth_date ? date(patient.birth_date) : t.queue.noBirthDate].join(
        ', ',
    );
}

/** What `record` states of its patient: the leading name and the birth date. */
export function recordSummary(record?: SourceRecord): Summary {
    const name = record?.demographics.names?.[0];
    return {
        name: [...(name?.given ?? []), name?.family].filter(Boolean).join(' ') || undefined,
        birth_date: record?.demographics.birth_date,
    };
}

/** The tone the health of a source is drawn in. */
export const healthTone = {
    healthy: 'ok',
    slow: 'warn',
    quiet: 'warn',
    too_little_history: 'neutral',
    no_messages: 'neutral',
} as const;
