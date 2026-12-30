-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- When the message was that stated the period of the number a record is fed under (#1415).
--
-- own_stated_at is the EVN-2 of the ITI-8 message own_period is from, and empty for one that
-- said no time, for every ITI-104 request and for a period of before this file. An older
-- message changes that period no more. No specification governs this: our own design.
ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS own_stated_at timestamptz;

-- A number that was removed before v0.0.78 and sent again is marked as one removed since is: a
-- message of the patient of before the removal is then asked whose it is.
--
-- The trigger serves the persons whose record changed its version, its state or its code, and
-- this changes none of them. It looked for them for 13 s among 1,000 marks in 100,000 records.
ALTER TABLE pix.source_record DISABLE TRIGGER source_record_served;
UPDATE pix.source_record r SET reissued = false
WHERE r.reissued IS NULL AND r.former = 0
  AND r.id IN (SELECT a.record_id FROM pix.steward_action a WHERE a.kind = 'remove')
  AND r.domain_id IN (SELECT d.id FROM pix.identifier_domain d WHERE d.kind = 'authoritative');
ALTER TABLE pix.source_record ENABLE TRIGGER source_record_served;
