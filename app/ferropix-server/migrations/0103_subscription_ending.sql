-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A subscription that an administrator or an erasure ends still takes the messages of an
-- erasure that wait for it (GDPR Art. 19), until `ending_until` and no longer (#1352). It
-- counts as deleted meanwhile and keeps its sealed headers, which the messages go out
-- with. No specification governs it: our own design.
ALTER TABLE pix.subscription
    ADD COLUMN ending_until timestamptz,
    ADD CONSTRAINT subscription_ending_check
        CHECK (ending_until IS NULL OR deleted_at IS NOT NULL);
CREATE INDEX subscription_ending_idx ON pix.subscription (ending_until)
    WHERE ending_until IS NOT NULL;
