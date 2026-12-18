// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

// The operator API's identifier domain documents (`ferropix-operator-api`).

import type { DomainKind } from '@/types/person';

export interface Domain {
    id: string;
    system: string;
    name: string;
    kind: DomainKind;
    identifier_type: string;
    sensitive: boolean;
    source_client_id: string;
    created_at: string;
    retired_at?: string;
    records: number;
    last_fed?: string;
}

export interface Domains {
    domains: Domain[];
    next?: string;
}
