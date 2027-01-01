-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Whether a last day that was over was taken back from the number a record is fed under, by a
-- message that does not say that it is the later one (#1437). Such a message can be an old one
-- sent again, so the number can be the next patient's: who agrees with nobody then waits for a
-- steward. A lift of before this file is not marked, for nothing says which were. No
-- specification governs this: our own design.
ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS lifted boolean NOT NULL DEFAULT false;
