// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { PersonIdentifier } from '@/types/pair';
import type { Summary } from '@/types/person';

/** Who or what made a merge. */
export type MergeKind = 'steward' | 'source' | 'deterministic' | 'probabilistic';

/** Whether a merge stands. */
export type MergeState = 'active' | 'undone';

/** One person of a merge. */
export interface MergeParty {
    id: string;
    summary: Summary;
}

/** One merge of the list. */
export interface MergeRow {
    id: string;
    survivor: MergeParty;
    /** Absent when a source's merge joined no two persons. */
    merged?: MergeParty;
    kind: MergeKind;
    made_by: string;
    made_at: string;
    state: MergeState;
    latest: boolean;
}

/** `ferropix_operator_api::merge::Merges`, one page of the list. */
export interface Merges {
    total: number;
    offset: number;
    next?: number;
    rows: MergeRow[];
}

/** One notification the merge wrote. */
export interface Notice {
    channel: 'pmir' | 'hl7v2';
    destination: string;
    delivered_at?: string;
    abandoned_at?: string;
}

/** `ferropix_operator_api::merge::MergeRecord`, one merge with what it changed. */
export interface MergeRecord {
    merge: MergeRow;
    reason?: string;
    candidate?: string;
    score?: number;
    request_id?: string;
    undone_by?: string;
    undone_at?: string;
    undo_reason?: string;
    first_undo?: string;
    moved: PersonIdentifier[];
    survivor_identifiers: number;
    pseudonyms: { namespace: string; name: string; last: string }[];
    notices: Notice[];
    closed: string[];
}
