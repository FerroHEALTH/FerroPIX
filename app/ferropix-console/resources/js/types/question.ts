// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { PairRecord } from '@/types/pair';
import type { Channel, Demographics, DomainRef, Summary } from '@/types/person';

/** Where a question stands, as `ferropix_operator_api::question::State` writes it. */
export type QuestionState = 'open' | 'one-patient' | 'another-patient';

/** Whether both are one patient. */
export type QuestionVerdict = Exclude<QuestionState, 'open'>;

/** A death that waiting messages report. */
export interface Death {
    /** The day it states, when it states one. */
    date?: string;
}

/** A kind of change a waiting message states, as `ferropix_operator_api::question::Kind` writes it. */
export type Kind = 'death' | 'correction' | 'address' | 'other';

/** One question of the list. */
export interface QuestionRow {
    id: string;
    state: QuestionState;
    domain: DomainRef;
    held: Summary;
    /** The person of the messages; absent once it is answered. */
    said?: Summary;
    asked_at: string;
    last_at: string;
    times: number;
    /** The death that waits, when one does. */
    death?: Death;
    answered_at?: string;
}

/** `ferropix_operator_api::question::Questions`, one page of them. */
export interface Questions {
    total: number;
    offset: number;
    next?: number;
    rows: QuestionRow[];
}

/** One message that waits. */
export interface WaitingMessage {
    id: string;
    received_at: string;
    channel: Channel;
    /** The kinds of change it states, a death first. */
    kinds: Kind[];
    demographics: Demographics;
}

/** `ferropix_operator_api::question::Question`, with both persons. */
export interface Question {
    id: string;
    state: QuestionState;
    asked_at: string;
    last_at: string;
    times: number;
    /** The death that waits, when one does. */
    death?: Death;
    answered_at?: string;
    record: PairRecord;
    said?: Demographics;
    messages: WaitingMessage[];
    /** Whom an undo brings back. */
    before?: Demographics;
}
