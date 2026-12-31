// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { PairRow } from '@/types/pair';

/** A match grade, as `ferropix_operator_api::patient::Grade` writes it. */
export type Grade = 'certainly-not' | 'possible' | 'probable' | 'certain';

/** `ferropix_operator_api::overview::Backlog`, the notifications waiting for one destination. */
export type Backlog = {
    channel: 'xcpd' | 'pmir' | 'hl7v2';
    destination: string;
    waiting: number;
    failing: number;
    abandoned_24h: number;
    oldest?: string;
};

/** `ferropix_operator_api::overview::Overview`, the dashboard's snapshot. */
export type Overview = {
    queue: { open: number; waiting_over_week: number; deferred: number };
    questions: { open: number; deaths: number; current_pseudonyms: number; oldest_seconds: number };
    records_created_24h: number;
    records_linked_24h: number;
    versions_fed_today: number;
    sources_fed_today: number;
    sources: number;
    v2_refused_today: number;
    sources_behind: { source: string; name: string; lag_seconds: number }[];
    sources_quiet: { source: string; name: string; silent_days?: number }[];
    merges: { made: number; stewards: number; undone: number };
    subscriptions_in_error: number;
    notifications: Backlog[];
    listeners: {
        http: { port: number; requests_last_minute: number };
        mllp?: { port: number; last_message?: string; senders_seen_today: number; senders: number };
    };
    queue_depth: { day: string; open: number }[];
    feeds_per_hour: { hour: string; fhir: number; v2: number; pmir: number }[];
    oldest: PairRow[];
};
