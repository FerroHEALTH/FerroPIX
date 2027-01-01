-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Whether the death of a record is from before a removal, and no message since says whether the
-- patient died (#1518). An ITI-104 request states the whole patient, so without this the second one
-- after the removal would take the death away. No specification governs this: our own design.
ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS death_returned boolean NOT NULL DEFAULT false;
