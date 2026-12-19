// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

/** The steward's role, as `views::operator::Role` writes it. */
export type Role = 'steward' | 'admin';

/** A FerroHEALTH product the site runs, for the product switcher. */
export type Sibling = { id: string; name: string; url: string };

/** The props every page shares (`HandleInertiaRequests::share`). Optional: an error page may lack one. */
export type SharedProps = {
    locale: 'en' | 'nl';
    site: { organisation: string; profile_url?: string; products: Sibling[] };
    operator: { name: string | null; role: Role } | null;
    session: { secondsLeft: number } | null;
    notice: string | null;
    requestId: string | null;
    preferences: Preferences;
};

import type { Crumb } from '@ferrohealth/ui';
import type { Preferences } from '@/types/console';

/** What a page tells the console frame: its place in the breadcrumb. */
export type FrameProps = { crumbs: Crumb[] };

declare module '@inertiajs/core' {
    export interface InertiaConfig {
        sharedPageProps: SharedProps;
        layoutProps: FrameProps;
    }
}
