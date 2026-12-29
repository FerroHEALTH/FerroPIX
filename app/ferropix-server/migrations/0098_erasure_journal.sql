-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The journal of erasures outside the database (#1353, GDPR Art. 17 and 32(1)(c)).
-- This row says which journal the store keeps and how far it came, so a store that
-- was restored knows it by itself, whatever the configuration says. `name` is the HMAC
-- that names the last line. `next_journal` is the id the store begins its next journal
-- under, so it knows a beginning of its own that was cut off from the journal of
-- another store. An erasure takes the row last, and no feed reads it. No specification
-- governs it: our own design.
CREATE TABLE pix.erasure_journal (
    singleton boolean PRIMARY KEY DEFAULT true,
    journal uuid,
    number bigint NOT NULL DEFAULT 0,
    name text,
    next_journal uuid NOT NULL DEFAULT uuidv7(),
    CONSTRAINT erasure_journal_singleton_check CHECK (singleton),
    CONSTRAINT erasure_journal_line_check
        CHECK (number >= 0 AND (number = 0) = (name IS NULL) AND (journal IS NOT NULL OR number = 0))
);
INSERT INTO pix.erasure_journal DEFAULT VALUES;

-- An act the journal brought back after a restore: `left_by` is the administrator who
-- left its records standing, and a domain that is configured no longer is not named.
ALTER TABLE pix.erasure
    ADD COLUMN left_by text,
    ALTER COLUMN domain_id DROP NOT NULL;
