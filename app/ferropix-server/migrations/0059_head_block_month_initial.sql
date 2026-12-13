-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The phonetic block narrows by the birth month or the initial of the first
-- given name (#1021): two records share it when they share the birth year
-- and the Soundex of the family name and agree on the month or on the
-- initial, and a record that lacks either part shares it with its whole
-- block. One index on (block, month, initial) serves the narrowed read, a
-- branch for each part and for a part a row lacks, and the whole block's
-- read, so a head still writes one entry to it. The new columns start empty:
-- features version 3 names this change, so the server refills every head's
-- keys after the migrations, and a server that does not migrate refuses to
-- start until then. No specification governs the blocking: our own design.

ALTER TABLE pix.record_block
    ADD COLUMN block_month smallint,
    ADD COLUMN block_initial text,
    ADD CONSTRAINT record_block_month_check CHECK (block_month BETWEEN 1 AND 12),
    ADD CONSTRAINT record_block_initial_check CHECK (char_length(block_initial) = 1);

DROP INDEX pix.record_block_phonetic_idx;
CREATE INDEX record_block_phonetic_idx
    ON pix.record_block (block_phonetic, block_month, block_initial)
    WHERE block_phonetic IS NOT NULL;
