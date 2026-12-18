// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { ConsoleMessages } from '@/lang/en';

/** The word for the administrative gender `gender` in `t`'s language; an unknown code reads as unknown. */
export function sexWord(t: ConsoleMessages, gender?: string): string {
    return gender !== undefined && gender in t.sex ? t.sex[gender as keyof ConsoleMessages['sex']] : t.sex.unknown;
}
