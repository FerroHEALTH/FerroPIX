// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { ActedBy } from '@/types/person';

import type { Origin } from '@/types/source';

/** One steward or system action (`ferropix_operator_api::actions::Action`). */
export type Action = {
    id: string;
    kind: string;
    actor: string;
    by: ActedBy;
    at: string;
    person?: string;
    /** The other person of a decision that keeps the two of a pair apart. */
    second_person?: string;
    record?: string;
    candidate?: string;
    merge?: string;
    domain?: string;
    pseudonym_domain?: string;
    reason?: string;
    request_id?: string;
};

/** A page of the trail and the actions its filter matches (`actions::Actions`). */
export type Actions = { actions: Action[]; total: number };

/** What makes a field agree in part (`matching::Partial`). */
export type Partial =
    | { kind: 'similarity'; from: number; to: number }
    | { kind: 'similarity-or-initials'; from: number; to: number }
    | { kind: 'transposed' }
    | { kind: 'prefix'; characters: number };

/** One compared field (`matching::FieldWeights`). */
export type FieldWeights = {
    field: string;
    comparator: string;
    m: number;
    u: number;
    agree: number;
    disagree: number;
    partial: Partial | null;
    origin: Origin;
};

/** The matching configuration in effect (`matching::Matching`). */
export type Matching = {
    link_at: number;
    review_at: number;
    possible_at: number;
    auto_link: boolean;
    origins: { link_at: Origin; review_at: Origin; possible_at: Origin; auto_link: Origin; blocking_keys: Origin };
    blocking_keys: { key: string; pairs: number }[];
    fields: FieldWeights[];
};

/** One running setting (`configuration::Setting`). */
export type Setting = { key: string; value: string; origin: Origin };

/** The running settings by table (`configuration::Configuration`). */
export type Configuration = { file: string | null; sections: { table?: string; settings: Setting[] }[] };

/** A health state, as `ferrohealth-health` writes it. */
export type HealthState = 'up' | 'degraded' | 'down';

/** The server's build, its readiness and its upstreams (`health::Dependencies`). */
export type Dependencies = {
    server: { version: string; commit: string; built_at?: string; started_at: string };
    readiness: {
        state: HealthState;
        phase: 'booting' | 'serving' | 'draining';
        indicators: { name: string; state: HealthState; detail?: string }[];
    };
    upstreams: {
        kind: 'audit_repository' | 'subscriber' | 'consumer';
        endpoint: string;
        last?: { state: HealthState; detail?: string };
        at?: string;
    }[];
};

/** The capability statement as Help shows it (`handlers::console::Capability`). */
export type Capability = { state: 'read'; statement: unknown } | { state: 'failed'; status: number };

/** A steward's display choices (`preferences::Preferences`). */
export type Preferences = {
    density: 'comfortable' | 'compact';
    dateFormat: 'medium' | 'iso' | 'short';
    timeZone: string | null;
    singleKeyShortcuts: boolean;
    revealSeconds: 10 | 15 | 30;
};
