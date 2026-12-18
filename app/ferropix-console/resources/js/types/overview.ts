// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

/** A match grade, as `ferropix_operator_api::patient::Grade` writes it. */
export type Grade = 'certainly-not' | 'possible' | 'probable' | 'certain';

/** `ferropix_operator_api::overview::Overview`, the dashboard's snapshot. */
export type Overview = {
    queue: { open: number; waiting_over_week: number; deferred: number };
    records_created_24h: number;
    records_linked_24h: number;
    versions_fed_today: number;
    subscriptions_in_error: number;
    queue_depth: { day: string; open: number }[];
    feeds_per_hour: { hour: string; fhir: number; v2: number; pmir: number }[];
    oldest: { candidate: string; created_at: string; score: number; grade: Grade }[];
};
