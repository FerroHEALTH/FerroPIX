// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

/** A system or a namespace as a person reads it: an OID without its `urn:oid:` prefix. */
export function systemText(system: string): string {
    return system.startsWith('urn:oid:') ? system.slice('urn:oid:'.length) : system;
}
