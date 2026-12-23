// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

/** The channel a source feeds on, as `ferropix_operator_api::patient::Channel` writes it. */
export type Channel = 'fhir' | 'v2' | 'pmir';

/** Where a setting's value came from, as `ferropix_operator_api::configuration::Origin` writes it. */
export type Origin = 'file' | 'environment' | 'default';

/** `ferropix_operator_api::configuration::Setting`. */
export type ServerSetting = { key: string; value: string; origin: Origin };

/** `ferropix_operator_api::source::Admission`. */
export type Admission =
    | { kind: 'identity_provider'; issuer: string }
    | { kind: 'registered_sender'; application: string; facility: string };

/** `ferropix_operator_api::source::Health`. */
export type Health = 'healthy' | 'slow' | 'quiet' | 'too_little_history' | 'no_messages';

/** `ferropix_operator_api::source::Source`. */
export type Source = {
    id: string;
    name: string;
    channel: Channel;
    admission: Admission;
    domains: string[];
    last_activity?: string;
    messages_today: number;
    rejected_today?: number;
    lag_seconds?: number;
    health: Health;
};

/** `ferropix_operator_api::source::Sources`. */
export type Sources = { sources: Source[]; file?: string };

/** `ferropix_operator_api::source::Message`. */
export type SourceMessage = {
    at: string;
    channel: Channel;
    action: string;
    outcome: string;
    control_id?: string;
    event?: string;
    person?: string;
    error?: string;
    lag_seconds?: number;
};

/** `ferropix_operator_api::source::SourcePage`. */
export type SourcePage = {
    source: Source;
    today: {
        hours: { hour: string; accepted: number; rejected?: number }[];
        events: { event: string; messages: number }[];
        usual_lag_seconds?: number;
        last_rejected?: string;
        unknown_identifiers?: number;
    };
    admission: ServerSetting[];
    messages: SourceMessage[];
};
