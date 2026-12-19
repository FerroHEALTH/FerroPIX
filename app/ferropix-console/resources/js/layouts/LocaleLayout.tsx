// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import { I18nProvider, ThemeProvider, useRecentRequests } from '@ferrohealth/ui';
import { usePage } from '@inertiajs/react';
import type { ReactNode } from 'react';

/** The browser's own time zone, which dates follow until a steward's preferences name one. */
const browserZone = Intl.DateTimeFormat().resolvedOptions().timeZone;

/**
 * Gives every page the language the server chose for it, the density, date format and time zone
 * the steward chose, and keeps the page's request id for Help.
 */
export function LocaleLayout({ children }: Readonly<{ children: ReactNode }>) {
    const { locale, preferences, requestId } = usePage().props;
    useRecentRequests(requestId ?? null);
    return (
        <ThemeProvider density={preferences?.density}>
            <I18nProvider
                locale={locale ?? 'en'}
                timeZone={preferences?.timeZone ?? browserZone}
                dateFormat={preferences?.dateFormat ?? 'medium'}
            >
                {children}
            </I18nProvider>
        </ThemeProvider>
    );
}
