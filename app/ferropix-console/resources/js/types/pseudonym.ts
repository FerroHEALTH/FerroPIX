// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

// The operator API's pseudonymisation domain documents (`ferropix-operator-api`).

/** `ferropix_operator_api::pseudonym::PseudonymDomain`. */
export interface PseudonymDomain {
    id: string;
    namespace: string;
    name: string;
    consumer_client_id?: string;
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
    latest: ResolutionEntry[];
}
