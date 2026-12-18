-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The phonetic index keeps an absent birth month as 0 and an absent initial
-- as '', values the checks of 0059 leave free (#1115). A narrowed read then
-- asks for the month or its absence in one array, and for the initial or
-- its absence in another, two probes the planner joins as one bitmap, so it
-- fetches only the block rows it returns. The whole block's read still
-- probes the index by its first column. No specification governs the
-- blocking: our own design.

DROP INDEX pix.record_block_phonetic_idx;
CREATE INDEX record_block_phonetic_idx
    ON pix.record_block (block_phonetic, coalesce(block_month, 0::smallint),
                         coalesce(block_initial, ''))
    WHERE block_phonetic IS NOT NULL;
