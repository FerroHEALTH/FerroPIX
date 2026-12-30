-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- When the message was that stated the period of the number a record is fed under (#1415).
--
-- own_stated_at is the EVN-2 of the ITI-8 message own_period is from, and empty for one that
-- said no time, for every ITI-104 request and for a period of before this file. An older
-- message changes that period no more. No specification governs this: our own design.
ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS own_stated_at timestamptz;
