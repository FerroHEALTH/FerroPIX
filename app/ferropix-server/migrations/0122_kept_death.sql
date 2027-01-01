-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The death a steward's answer kept although what waited did not state it (#1495). The
-- question keeps keyed digests of the messages that said that the patient lives, none when they
-- left the death out alone, and the record whether one of its questions does, so that a feed
-- reads it with its lock. An open question keeps the digests of those whose place a later
-- message took, for the answer. An answer of before this file is not marked: its question does not
-- say whether a death was kept. No specification governs this: our own design.
ALTER TABLE pix.holder_question ADD COLUMN IF NOT EXISTS kept_death bytea[];
ALTER TABLE pix.holder_question ADD COLUMN IF NOT EXISTS denied bytea[] NOT NULL DEFAULT '{}';
ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS death_kept boolean NOT NULL DEFAULT false;
