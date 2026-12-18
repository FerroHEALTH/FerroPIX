// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

import type { ShellProduct } from '@ferrohealth/ui';

import mark from '../../images/ferropix-icon.svg';
import type { Sibling } from '@/types/global';

/** The FerroPIX mark. */
export function Mark() {
    return <img src={mark} alt="" />;
}

/** FerroPIX as the shell names it. */
export const product: ShellProduct = { id: 'ferropix', name: 'FerroPIX', logo: <Mark />, href: '/' };

/** The products the site runs, FerroPIX first, for the switcher. */
export function siblings(products: readonly Sibling[]): ShellProduct[] {
    return [
        product,
        ...products
            .filter((sibling) => sibling.id !== product.id)
            .map((sibling) => ({ id: sibling.id, name: sibling.name, logo: null, href: sibling.url })),
    ];
}
