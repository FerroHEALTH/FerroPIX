-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- What the route that erases a record needs (#1352). `answered_by` is the body that
-- answers for the records of a domain (GDPR Art. 4(7)): one body never erases the
-- records of another, and those of a domain that names none are not erased.
-- `erasure` is the act a message tells of (GDPR Art. 19), which an erasure sets for its
-- own transaction, so no other message carries one. It is no foreign key: a replay and
-- an erasure write the act after its messages. No specification governs either: our own
-- design.
ALTER TABLE pix.identifier_domain
    ADD COLUMN answered_by text,
    ADD CONSTRAINT identifier_domain_answered_by_check CHECK (answered_by <> '');
ALTER TABLE pix.outbox
    ADD COLUMN erasure uuid
        DEFAULT nullif(current_setting('pix.erasure', true), '')::uuid;
CREATE INDEX outbox_erasure_idx ON pix.outbox (erasure) WHERE erasure IS NOT NULL;
