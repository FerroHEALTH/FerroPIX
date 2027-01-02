-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- When a carried identifier begins and when it may first be over (#1480), as from_at and doubt_at
-- of pix.identifier_ahead are, and when the one a record is fed under begins. Around its last day
-- a number that is handed on finds two patients. ITI-83 says that this ends at over_at when the
-- one who keeps it has a from_at that is not before the doubt_at of the other. Both are empty
-- where the Source states none and for a period written before these columns: the answer then
-- names no moment. pix.identifier_ahead.doubt_at is written for every identifier that waits, and
-- goes with it. No specification governs this: our own design.
ALTER TABLE pix.identifier_period
    ADD COLUMN IF NOT EXISTS from_at timestamptz,
    ADD COLUMN IF NOT EXISTS doubt_at timestamptz;
ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS own_from_at timestamptz;
