// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

// The operator API's identifier domain documents (`ferropix-operator-api`).

import type { DomainKind } from '@/types/person';
import type { Channel } from '@/types/source';

export interface Domain {
    id: string;
    system: string;
    name: string;
    kind: DomainKind;
    identifier_type: string;
    sensitive: boolean;
    source_client_id: string;
    created_at: string;
    created_by?: string;
    match_exactly: boolean;
    retired_at?: string;
    records: number;
    last_fed?: string;
}

export interface Domains {
    domains: Domain[];
    next?: string;
}

/** `ferropix_operator_api::domain::Feed`. */
export interface Feed {
    at: string;
    channel: Channel;
    outcome: 'created' | 'revised';
    person?: string;
}

/** `ferropix_operator_api::domain::DomainPage`. */
export interface DomainPage {
    domain: Domain;
    feeds: Feed[];
    fed_per_day: { day: string; versions: number }[];
    unread: { births: number; genders: number };
}
