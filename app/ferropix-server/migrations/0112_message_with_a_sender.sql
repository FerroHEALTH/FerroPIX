-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Until when a sender may have a waiting message in hand (#1363). A message that names an
-- erased record and is on its way would arrive after the news that the patient is deleted,
-- so an erasure waits for it. `next_at` alone does not say it: a message that waits for its
-- next try has one too. No specification governs it: our own design.
ALTER TABLE pix.outbox ADD COLUMN claimed_until timestamptz;
