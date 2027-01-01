-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- Whether a question asks whose a number is that had another holder before or was removed once,
-- since the message fits the patient who has it and does not say that it is theirs (#1515). The
-- answer that it is another patient's passes the number on to a new record. No specification
-- governs this: our own design.
ALTER TABLE pix.holder_question ADD COLUMN IF NOT EXISTS whose boolean NOT NULL DEFAULT false;

-- What waited can be of neither patient.
ALTER TABLE pix.holder_question DROP CONSTRAINT holder_question_state_check;
ALTER TABLE pix.holder_question ADD CONSTRAINT holder_question_state_check
    CHECK (state IN ('open', 'one', 'another', 'neither'));
