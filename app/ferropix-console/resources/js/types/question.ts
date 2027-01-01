// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { PairRecord } from '@/types/pair';
import type { Channel, Demographics, DomainRef, Summary } from '@/types/person';

/** Where a question stands, as `ferropix_operator_api::question::State` writes it. */
export type QuestionState = 'open' | 'one-patient' | 'another-patient' | 'neither';

/** Whether both are one patient, or what waits is of neither. */
export type QuestionVerdict = Exclude<QuestionState, 'open'>;

/** A death that waiting messages report. */
export interface Death {
    /** The day it states, when it states one. */
    date?: string;
}

/** A kind of change a waiting message states, as `ferropix_operator_api::question::Kind` writes it. */
export type Kind = 'death' | 'lives' | 'correction' | 'address' | 'other';

/** The national numbers of two patients in one domain, masked. */
export interface NumberPair {
    domain: DomainRef;
    first: string[];
    second: string[];
    /** Whether they are the same; absent when one of the two states none. */
    same?: boolean;
}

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
    /** Whether the number was merged into another one, so that only another patient can be answered. */
    joined: boolean;
    /** Whether the number passed on to another patient, with the same one answer left. */
    passed: boolean;
    /** Whether it asks whose the number is, which another patient had before or which was removed once. */
    whose: boolean;
    /** The death that waits, when one does. */
    death?: Death;
    /** Whether all it asks is whether the patient lives. */
    lives: boolean;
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
    /** The death it reports itself. */
    death?: Death;
    demographics: Demographics;
}

/** The other persons who have a national number of the message, whom "one patient" can join. */
export interface Joins {
    /** The domains their records are in. */
    sources: string[];
    records: number;
    /** Whether both persons have a pseudonym in one domain. */
    pseudonyms: boolean;
}

/** `ferropix_operator_api::question::Question`, with both persons. */
export interface Question {
    id: string;
    state: QuestionState;
    asked_at: string;
    last_at: string;
    times: number;
    /** Whether the number was merged into another one, so that only another patient can be answered. */
    joined: boolean;
    /** Whether the number passed on to another patient, with the same one answer left. */
    passed: boolean;
    /** The death that waits, when one does. */
    death?: Death;
    /** The death each answer stores while one waits; without it the patient is stored as living. */
    stores?: { one?: Death; another?: Death };
    answered_at?: string;
    record: PairRecord;
    held_death?: Death;
    numbers: NumberPair[];
    said?: Demographics;
    /** Whether "another patient" gives the number to a new record with what waits, and "neither" can be answered. */
    passes_on: boolean;
    /** Whether all that is asked is whether the patient lives whose death an answer kept. */
    lives: boolean;
    messages: WaitingMessage[];
    /** Whom an undo brings back. */
    before?: Demographics;
    before_death?: Death;
    /** Whether the record changed since the answer, so that it cannot be undone. */
    changed: boolean;
    /** Whom "one patient" can join, when there is somebody. */
    joins?: Joins;
}
