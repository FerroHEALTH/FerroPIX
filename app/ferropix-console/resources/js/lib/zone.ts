// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

/** The browser's own time zone, which times follow until a steward's preferences name one. */
export const browserZone = Intl.DateTimeFormat().resolvedOptions().timeZone;

/** The time zone every time is shown in: the steward's `chosen` one, else the browser's. */
export function shownZone(chosen: string | null | undefined): string {
    return chosen ?? browserZone;
}
