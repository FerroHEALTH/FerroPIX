-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The first moment at which a carried identifier may be over (#1480), as
-- pix.source_record.own_doubt_at is of the one a record is fed under. Between it and over_at a
-- number that is handed on finds two patients, and ITI-83 says that this ends at over_at. Empty
-- for an identifier without an end and for one written before this column: the answer then names
-- no moment. From here on pix.identifier_ahead.doubt_at is written for every identifier that
-- waits, and goes with it. No specification governs this: our own design.
ALTER TABLE pix.identifier_period ADD COLUMN IF NOT EXISTS doubt_at timestamptz;
