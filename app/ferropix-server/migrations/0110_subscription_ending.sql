-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A subscription that an administrator or an erasure ends still takes the messages of an
-- erasure that wait for it (GDPR Art. 19), until `ending_until` and no longer (#1352). It
-- counts as deleted meanwhile and keeps its sealed headers, which the messages go out
-- with. `news` says what a message of an erasure tells: the `deletion` of a person, that
-- the person `stays` with their other records, or an `other` person, whom a withdrawn
-- message named too. An ended subscription is sent the first alone. A feed that raced with
-- the end of a subscription left its message waiting for nobody, which is settled here
-- and is not written any more. No specification governs it: our own design.
ALTER TABLE pix.subscription
    ADD COLUMN ending_until timestamptz,
    ADD CONSTRAINT subscription_ending_check
        CHECK (ending_until IS NULL OR deleted_at IS NOT NULL);
CREATE INDEX subscription_ending_idx ON pix.subscription (ending_until)
    WHERE ending_until IS NOT NULL;
ALTER TABLE pix.outbox
    ADD COLUMN news text DEFAULT nullif(current_setting('pix.erasure_news', true), ''),
    ADD CONSTRAINT outbox_news_check CHECK (news IN ('deletion', 'stays', 'other'));
UPDATE pix.outbox o SET abandoned_at = now()
FROM pix.subscription s
WHERE s.id = o.subscription_id AND s.deleted_at IS NOT NULL
  AND o.delivered_at IS NULL AND o.abandoned_at IS NULL;
