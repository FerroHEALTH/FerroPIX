// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { DomainRef, Summary } from '@/types/person';

// The operator API's pseudonymisation domain documents (`ferropix-operator-api`).

/** `ferropix_operator_api::pseudonym::Place`: `first`, `neither`, or the person of one of the others. */
export type Place = string;

/** `ferropix_operator_api::pseudonym::QuestionedPatient`. */
export interface QuestionedPatient {
    person: string;
    summary: Summary;
    /** Their numbers, masked; absent when they have none. */
    numbers?: { domain: DomainRef; last: string }[];
}

/** `ferropix_operator_api::pseudonym::PseudonymQuestion`. */
export interface PseudonymQuestion {
    id: string;
    namespace: string;
    name: string;
    /** The last characters of the pseudonym. */
    last: string;
    made_at: string;
    asked_at: string;
    /** Whether it is shown at no patient meanwhile; else it is the first one's. */
    aside: boolean;
    /** Whom alone it was made for, a hint; absent when for more. */
    made_for?: Place;
    first?: QuestionedPatient;
    /** Every other patient it can be of. */
    others: QuestionedPatient[];
}

/** `ferropix_operator_api::pseudonym::PseudonymQuestions`. */
export interface PseudonymQuestions {
    total: number;
    rows: PseudonymQuestion[];
    /** The ones left at the first patient, which can be answered again. */
    answered: PseudonymQuestion[];
}

/** `ferropix_operator_api::pseudonym::PseudonymDomain`. */
export interface PseudonymDomain {
    id: string;
    namespace: string;
    name: string;
    /** The clients that read its pseudonyms, each creating one when it asks first. */
    consumer_client_ids: string[];
    /** The clients that read a pseudonym that exists and never cause one. */
    reader_client_ids: string[];
    /** The clients whose PMIR subscriptions carry the pseudonyms. */
    subscriber_client_ids: string[];
    created_at: string;
    retired_at?: string;
    pseudonyms: number;
    resolutions_30d: number;
    created_by?: string;
}

/** `ferropix_operator_api::pseudonym::ResolutionEntry`. */
export interface ResolutionEntry {
    at: string;
    actor: string;
    reason: string;
}

/** `ferropix_operator_api::pseudonym::PseudonymDomainPage`. */
export interface PseudonymDomainPage {
    domain: PseudonymDomain;
    added_this_month: number;
    repointed_this_month: number;
    subscribers_without: string[];
    latest: ResolutionEntry[];
}
