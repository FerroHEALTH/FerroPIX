// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { Grade } from '@/types/overview';
import type { Demographics, DomainRef, IdentifierConflict, IdentifierRow, PersonStatus, Summary } from '@/types/person';
import type { Death } from '@/types/question';

/** Where a pair stands, as `ferropix_operator_api::candidate::Status` writes it. */
export type PairStatus = 'open' | 'linked' | 'not-a-match' | 'deferred' | 'withdrawn';

/** A steward's decision on a pair. */
export type Verdict = 'link' | 'not-a-match' | 'defer';

/** One side of a pair in the queue. */
export interface Side {
    domain: DomainRef;
    summary: Summary;
    /** The death the record states now. */
    death?: Death;
}

/** One row of the queue. */
export interface PairRow {
    id: string;
    a: Side;
    b: Side;
    score: number;
    grade: Grade;
    status: PairStatus;
    /** Whether a record states something else than what was scored; the row shows the current one. */
    changed: boolean;
    created_at: string;
    deferred_until?: string;
}

/** `ferropix_operator_api::candidate::Candidates`, one page of the queue. */
export interface Pairs {
    total: number;
    offset: number;
    next?: number;
    rows: PairRow[];
    last_decision_at?: string;
}

/** How the two records agree on one field. */
export type Agreement = 'absent' | 'disagree' | 'partial' | 'agree';

/** The scorer's reading of one field. */
export interface FieldEvidence {
    field: string;
    comparator: string;
    a?: string;
    b?: string;
    agreement: Agreement;
    reading?: number;
    weight: number;
}

/** Why a pair scored as it did. */
export interface Evidence {
    conflicts?: string[];
    blocking_key?: string | null;
    total: number;
    score: number;
    grade: Grade;
    fields: FieldEvidence[];
}

/** An identifier of a person, masked to its last characters. */
export interface PersonIdentifier {
    domain: DomainRef;
    last: string;
}

/** What a record states of a multiple birth, as `ferropix_operator_api::candidate::Birth` writes it. */
export type Birth = 'not_stated' | 'unread' | 'single' | 'several' | { order: number };

/** A name a record does not state any more, with when its source first and last did. */
export interface FormerName {
    name: string;
    first: string;
    last: string;
}

/** One record of a pair, with the person it is in. */
export interface PairRecord {
    id: string;
    version: number;
    head_version: number;
    domain: DomainRef;
    demographics: Demographics;
    birth: Birth;
    death?: Death;
    /** The names it had before that the other record of the pair has now. */
    before?: FormerName[];
    /** When its source first told of the patient. */
    began_at: string;
    person: string;
    person_status: PersonStatus;
    identifiers: IdentifierRow[];
    records: number;
}

/** Another pair that waits, a deferred one too, and holds one of this pair's records. */
export interface OtherPair {
    id: string;
    shares: 'a' | 'b';
    person: string;
    domain: DomainRef;
    summary: Summary;
    death?: Death;
    before?: FormerName[];
    score: number;
    grade: Grade;
    differs: string[];
    created_at: string;
    deferred_until?: string;
}

/** What linking the pair does. */
export interface LinkEffect {
    survivor: string;
    moves: PersonIdentifier[];
    shared: DomainRef[];
    authoritative: PersonIdentifier[];
    conflicts: IdentifierConflict[];
}

/** `ferropix_operator_api::candidate::Candidate`, one pair with its evidence. */
export interface Pair {
    id: string;
    status: PairStatus;
    /** Whether a record of a waiting pair changed since it was found; everything shown is current. */
    changed: boolean;
    /** Whether a source removed a record of a waiting pair, which then is never linked. */
    gone: boolean;
    score: number;
    grade: Grade;
    evidence: Evidence;
    a: PairRecord;
    b: PairRecord;
    thresholds: { certain: number; probable: number; possible: number };
    merges: boolean;
    link: LinkEffect;
    others: OtherPair[];
    /** A child no pair leads to who had the name of the two before, and whether a death of it is known. */
    another_child?: { died: boolean };
    created_at: string;
    decided_by?: string;
    decided_at?: string;
    reason?: string;
    deferred_until?: string;
    next?: string;
    previous?: string;
}

/** Whether a steward can decide `pair`: it is open, or deferred, which can be decided on any day. */
export function isWaiting(pair: Pair): boolean {
    return pair.status === 'open' || pair.status === 'deferred';
}

/** What a decision answers. */
export interface Decided {
    candidate: string;
    status: PairStatus;
    action: string;
    merge?: string;
    person?: string;
    next?: string;
}
