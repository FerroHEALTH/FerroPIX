-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The headers a subscriber asks each message to carry (FHIR R4
-- `Subscription.channel.header`) may hold its credential, so they are sealed
-- under the store's key and leave the resource. SQL holds no key: the first
-- start after this file seals those of each row that is here. No
-- specification governs how they are stored: our own design.

ALTER TABLE pix.subscription
    ADD COLUMN headers_sealed bytea,
    ADD COLUMN key_id bytea,
    ADD CONSTRAINT subscription_headers_check
        CHECK ((headers_sealed IS NULL) = (key_id IS NULL));
