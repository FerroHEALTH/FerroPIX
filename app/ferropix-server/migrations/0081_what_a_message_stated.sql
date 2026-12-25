-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- What a version took from its message, for a message that states only what
-- changed of a patient (#1275): HL7 v2.4 §2.7 leaves the value of an omitted
-- field unchanged and deletes one sent as `""`. The parts the message stated and
-- the time of its event let a message that arrives late give only what no newer
-- one stated. NULL is a version that states the whole record: an ITI-104 or
-- ITI-93 one, and every version made before this file. The layout is the
-- server's own (feed::change), at most fifteen bytes, since every version of a
-- busy source holds one. No specification governs how it is kept: our own design.

ALTER TABLE pix.source_record_version ADD COLUMN stated bytea;
