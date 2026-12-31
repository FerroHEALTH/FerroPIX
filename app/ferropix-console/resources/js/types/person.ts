// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

// The operator API's person documents (`ferropix-operator-api`), as the console reads them.

import type { Grade } from '@/types/overview';

export type DomainKind = 'local' | 'authoritative' | 'master';
export type Channel = 'fhir' | 'v2' | 'pmir';
export type PersonStatus = 'active' | 'merged';
export type RecordState = 'active' | 'subsumed' | 'removed';
export type LinkKind = 'feed' | 'deterministic' | 'probabilistic' | 'steward' | 'source' | 'merge';

/** Whose doing an action is: someone at the operator API, or FerroPIX itself on a source's feed. */
export type ActedBy = 'person' | 'system';

export interface DomainRef {
    id: string;
    system: string;
    name: string;
    kind: DomainKind;
}

export interface Summary {
    name?: string;
    birth_date?: string;
    gender?: string;
}

export interface Name {
    family?: string;
    given?: string[];
}

export interface Demographics {
    names?: Name[];
    birth_date?: string;
    gender?: string;
    addresses?: { lines?: string[]; city?: string; postal_code?: string; country?: string }[];
    telecom?: { system?: string; value: string }[];
}

export type IdentifierHandle = { record: string } | { carried: string };

export interface IdentifierRow {
    handle: IdentifierHandle;
    domain: DomainRef;
    last: string;
    state: RecordState;
    /** Whether its domain is retired, so no query answers it any more. */
    retired: boolean;
    last_fed?: string;
    link?: { kind: LinkKind; made_by: string; made_at: string };
}

export interface SourceRecord {
    id: string;
    domain: DomainRef;
    version: number;
    received_at: string;
    channel: Channel;
    state: RecordState;
    /** Whether its domain is retired, so no query answers it any more. */
    retired: boolean;
    demographics: Demographics;
}

/** The different numbers a person holds in one domain that gives a person one, each with who states it. */
export interface NumberConflict {
    domain: DomainRef;
    numbers: { last: string; stated_by: DomainRef[] }[];
}

export type HistoryEvent =
    | { version: { record: string; version: number; channel: Channel } }
    | { linked: { record: string; kind: LinkKind } }
    | { unlinked: { record: string } }
    | { merged: { merge: string; survivor: string; merged?: string } }
    | { unmerged: { merge: string; survivor: string; merged?: string } }
    | { action: { kind: string; by: ActedBy } };

export interface HistoryEntry {
    at: string;
    actor?: string;
    reason?: string;
    event: HistoryEvent;
}

export interface PseudonymRow {
    domain: string;
    namespace: string;
    name: string;
    last?: string;
}

export interface Person {
    id: string;
    status: PersonStatus;
    merged_into?: string;
    created_at: string;
    leading?: Demographics;
    /** The domains that give a person one number in which this one holds several. */
    conflicts?: NumberConflict[];
    identifiers: IdentifierRow[];
    records: SourceRecord[];
    history: HistoryEntry[];
    history_truncated: boolean;
    /** The merge into this person an undo may take back: the latest that stands, however old. */
    undo?: string;
    pseudonyms: PseudonymRow[];
}

export type PersonState = 'active' | 'inactive' | 'merged';

export interface PersonRow {
    id: string;
    state: PersonState;
    summary: Summary;
    records: number;
    domains: DomainRef[];
    changed_at: string;
}

export interface Persons {
    total: number;
    offset: number;
    next?: number;
    rows: PersonRow[];
}

/** `ferropix_operator_api::persons::TwoNumbers`. */
export interface TwoNumbers {
    persons: number;
}

export interface Hit {
    id: string;
    status: PersonStatus;
    leading?: Demographics;
    identifiers: { domain: DomainRef; last: string }[];
    found_in?: DomainRef[];
    score?: number;
    grade?: Grade;
}

export interface Results {
    total: number;
    offset: number;
    next?: number;
    /** Whether the search stated too few fields for a reliable match. */
    few_fields: boolean;
    persons: Hit[];
}

/** Two persons that hold different identifiers in a domain that gives a person one, masked. */
export interface IdentifierConflict {
    domain: DomainRef;
    first: string[];
    second: string[];
}

export interface Party {
    id: string;
    version: string;
    summary: Summary;
    created_at: string;
    identifiers: { domain: DomainRef; last: string }[];
}

/** A merge or an undo the server made. */
export interface Outcome {
    questions: string[];
    merge: string;
    action: string;
    survivor: string;
    merged?: string;
    moved: number;
    removed: number;
}

export interface Preview {
    survivor: Party;
    /** Absent for the undo of a source's merge that joined no two persons. */
    merged?: Party;
    revert?: string;
    reason?: string;
    first_revert?: string;
    conflicts: IdentifierConflict[];
    identifiers: { domain: DomainRef; last: string }[];
    /** For an undo, what arrived during the merge and stays with the survivor. */
    stays?: { domain: DomainRef; last: string }[];
    /** For an undo, what only the merge message named and the undo removes. */
    removes?: { domain: DomainRef; last: string }[];
    pseudonyms: { namespace: string; name: string; last: string }[];
    subscriptions: number;
    candidates: string[];
}

export interface Revealed {
    value: string;
    system: string;
    seconds: number;
    action: string;
}

/** The leading name of `demographics`: the given names, then the family name. */
export function leadingName(demographics?: Demographics): string | undefined {
    const name = demographics?.names?.[0];
    if (!name) {
        return undefined;
    }
    const text = [...(name.given ?? []), name.family ?? ''].join(' ').trim();
    return text === '' ? undefined : text;
}

/** `ferropix_operator_api::persons::SharedNumbers`. */
export interface SharedNumbers {
    total: number;
    offset: number;
    next?: number;
    rows: { id: string; domain: DomainRef; last: string; persons: number; noted_at: string }[];
}
