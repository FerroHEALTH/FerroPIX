// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { IdentifierHandle } from '@/types/person';

/** A person id as a list shows it: its first 13 characters and an ellipsis, the prefix a search by person id takes. */
export function personIdPrefix(id: string): string {
    return `${id.slice(0, 13)}…`;
}

/** What tells the identifiers of one person apart in a list: the server's handle, since two may be masked alike. */
export function handleKey(handle: IdentifierHandle): string {
    return 'record' in handle ? handle.record : handle.carried;
}
