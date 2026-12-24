-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The PMIR feed carries a pseudonym to a subscriber that may read its domain
-- (#1262). A subscription keeps the client that made it, and a
-- pseudonymisation domain names the clients whose subscriptions carry its
-- pseudonyms, none until an operator names one. A subscription made before
-- this file has no client on record and carries none until its subscriber
-- writes it again. PMIR 1.6.0 §2:3.94.5 leaves who may subscribe to what to
-- the Registry: our own design.

ALTER TABLE pix.subscription ADD COLUMN client_id text;

ALTER TABLE pix.pseudonym_domain
    ADD COLUMN subscriber_client_ids text[] NOT NULL DEFAULT '{}';

-- A message that carries pseudonyms names their domain, and holds beside its
-- payload the one without them, which goes out when the subscriber may not
-- read the domain any more. A message that tells of a pseudonym alone has no
-- such second payload and then goes to nobody.
ALTER TABLE pix.outbox
    ADD COLUMN pseudonym_domain_id uuid REFERENCES pix.pseudonym_domain (id),
    ADD COLUMN without_sealed bytea,
    ADD CONSTRAINT outbox_pseudonyms_check
        CHECK (pseudonym_domain_id IS NOT NULL OR without_sealed IS NULL);

-- The pseudonyms that exist already, sent to one subscription in the order of
-- their persons: how far the sender came, and when it was done. Without a
-- domain the subscription carries none and nothing is sent.
CREATE TABLE pix.pseudonym_load (
    subscription_id uuid PRIMARY KEY REFERENCES pix.subscription (id),
    domain_id uuid REFERENCES pix.pseudonym_domain (id),
    after_person uuid,
    asked_at timestamptz NOT NULL DEFAULT now(),
    done_at timestamptz
);

CREATE INDEX pseudonym_load_open_idx ON pix.pseudonym_load (asked_at)
    WHERE done_at IS NULL AND domain_id IS NOT NULL;

-- The persons merged into one, whose pseudonyms it carries as old ones.
CREATE INDEX person_merged_into_idx ON pix.person (merged_into)
    WHERE merged_into IS NOT NULL;
