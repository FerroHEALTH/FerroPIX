-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Whether a pseudonym was given back after a restore of an older store, which
-- no longer held it (#1280). Such a value stands on a person with no record of
-- its own that is merged into the patient, so an undo of that merge takes it
-- away again. While the patient has none of their own, it is answered as their
-- current one. No specification governs the column: our own design.

ALTER TABLE pix.pseudonym ADD COLUMN returned boolean NOT NULL DEFAULT false;
