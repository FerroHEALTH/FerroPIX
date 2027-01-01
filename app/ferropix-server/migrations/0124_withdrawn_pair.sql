-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- A pair that closes by itself once its two records share no number any more, when that was
-- all that made it (#1493). It is no steward's decision, so neither is the pair kept apart nor
-- kept out of the queue by it. No specification governs this: our own design.
ALTER TABLE pix.candidate DROP CONSTRAINT candidate_status_check;
ALTER TABLE pix.candidate ADD CONSTRAINT candidate_status_check
    CHECK (status IN ('open', 'linked', 'not-a-match', 'deferred', 'withdrawn')) NOT VALID;
ALTER TABLE pix.candidate VALIDATE CONSTRAINT candidate_status_check;
