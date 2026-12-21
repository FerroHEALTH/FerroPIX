// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

/** A person id as a list shows it: its first 13 characters and an ellipsis, the prefix a search by person id takes. */
export function personIdPrefix(id: string): string {
    return `${id.slice(0, 13)}…`;
}
