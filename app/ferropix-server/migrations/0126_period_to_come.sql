-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- When the period of an identifier that waits may be over (#1439). A record keeps the last day
-- held of the identifier it is fed under until the new period begins, and then has that one, with
-- the first moment at which it may be over (pix.source_record.own_doubt_at). Empty for every
-- other identifier. No specification governs this: our own design.

ALTER TABLE pix.identifier_ahead ADD COLUMN IF NOT EXISTS doubt_at timestamptz;
