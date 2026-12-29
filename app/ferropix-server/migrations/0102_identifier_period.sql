-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The period a Source states an identifier is valid for (#1346): FHIR R4
-- Identifier.period, and CX-7 and CX-8 of HL7 v2.5.1. A row is of one carried
-- identifier of one version. period holds the start and the end as they were
-- stated, with a slash between them. over_at is the moment from which an identifier
-- of an authoritative domain is over, and is empty for every other. due_at is when the
-- pass that takes ended identifiers out looks at the row, and is empty once it did.
--
-- The rows stand beside the carried identifiers, and pix.source_record says with
-- dated whether a version of the record has any, so a feed or a query of a record
-- whose Source states no period pays nothing for them. They go with the version
-- they are of, when it is erased. A period stated before this file was not kept.
-- No specification governs how it is kept: our own design.

ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS dated boolean;

-- The IANA name of the time zone in which a date a Source states of a number of the
-- domain is a day. Without one such a day is not over before it ended everywhere, and
-- it begins when it begins anywhere (src/store/identifier.rs).
ALTER TABLE pix.identifier_domain ADD COLUMN IF NOT EXISTS time_zone text;

CREATE TABLE pix.identifier_period (
    carried_id uuid PRIMARY KEY,
    record_id uuid NOT NULL,
    version integer NOT NULL,
    period text NOT NULL,
    over_at timestamptz,
    due_at timestamptz,
    CONSTRAINT identifier_period_version_fkey FOREIGN KEY (record_id, version)
        REFERENCES pix.source_record_version (record_id, version) ON DELETE CASCADE
);

CREATE INDEX identifier_period_version_idx ON pix.identifier_period (record_id, version);
CREATE INDEX identifier_period_due_idx ON pix.identifier_period (due_at)
    WHERE due_at IS NOT NULL;

-- The identifiers of an authoritative domain whose period begins later. A row waits
-- beside the version whose message stated it, apart from the carried identifiers, so
-- that no match reads it, and an answer from its first moment on alone, which is
-- from_at. The pass adds it to the record after that; due_at is when it looks at the row
-- next, empty once it did.

CREATE TABLE pix.identifier_ahead (
    id uuid PRIMARY KEY DEFAULT uuidv7(),
    record_id uuid NOT NULL,
    version integer NOT NULL,
    domain_id uuid NOT NULL REFERENCES pix.identifier_domain (id),
    identifier_hmac bytea NOT NULL,
    identifier_sealed bytea,
    identifier_value text,
    key_id bytea NOT NULL,
    period text NOT NULL,
    from_at timestamptz NOT NULL,
    over_at timestamptz,
    due_at timestamptz,
    CONSTRAINT identifier_ahead_version_fkey FOREIGN KEY (record_id, version)
        REFERENCES pix.source_record_version (record_id, version) ON DELETE CASCADE,
    CONSTRAINT identifier_ahead_hmac_check CHECK (octet_length(identifier_hmac) = 32),
    CONSTRAINT identifier_ahead_value_check
        CHECK ((identifier_sealed IS NULL) <> (identifier_value IS NULL)),
    CONSTRAINT identifier_ahead_key_id_check CHECK (octet_length(key_id) = 16)
);

CREATE INDEX identifier_ahead_version_idx ON pix.identifier_ahead (record_id, version);
CREATE INDEX identifier_ahead_due_idx ON pix.identifier_ahead (due_at)
    WHERE due_at IS NOT NULL;
-- A query by a number asks whether it waits: one probe of the numbers that do.
CREATE INDEX identifier_ahead_hmac_idx ON pix.identifier_ahead (domain_id, identifier_hmac)
    WHERE due_at IS NOT NULL;

-- Whether what the version stating of record said of its identifiers still stands at the
-- version head: no version between them states the identifiers. A version without stated
-- states the whole record, and the lowest bit of the parts of stated is the identifiers
-- (src/feed/change.rs).
CREATE FUNCTION pix.still_ahead(record uuid, stating integer, head integer) RETURNS boolean
    LANGUAGE sql STABLE PARALLEL SAFE
    SET search_path = pg_catalog
    RETURN NOT EXISTS (
        SELECT 1 FROM pix.source_record_version v
        WHERE v.record_id = record AND v.version > stating AND v.version <= head
          AND (v.stated IS NULL OR get_byte(v.stated, 4) & 1 = 1)
    );
