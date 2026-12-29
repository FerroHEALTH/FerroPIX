-- SPDX-FileCopyrightText: Cadasto B.V.
-- SPDX-License-Identifier: BUSL-1.1

-- The period a Source states an identifier is valid for (#1346): FHIR R4
-- Identifier.period, and CX-7 and CX-8 of HL7 v2.5.1. A row is of one carried
-- identifier of one version. period holds the start and the end as they were
-- stated, with a slash between them. over_at is the moment from which an identifier
-- of an authoritative domain is over, and is empty for every other. settled says
-- that the pass which takes ended identifiers out has seen the row.
--
-- The rows stand beside the carried identifiers, and pix.source_record says with
-- dated whether a version of the record has any, so a feed or a query of a record
-- whose Source states no period pays nothing for them. They go with the version
-- they are of, when it is erased. A period stated before this file was not kept.
-- No specification governs how it is kept: our own design.

ALTER TABLE pix.source_record ADD COLUMN IF NOT EXISTS dated boolean;

CREATE TABLE pix.identifier_period (
    carried_id uuid PRIMARY KEY,
    record_id uuid NOT NULL,
    version integer NOT NULL,
    period text NOT NULL,
    over_at timestamptz,
    settled boolean NOT NULL DEFAULT false,
    CONSTRAINT identifier_period_version_fkey FOREIGN KEY (record_id, version)
        REFERENCES pix.source_record_version (record_id, version) ON DELETE CASCADE
);

CREATE INDEX identifier_period_version_idx ON pix.identifier_period (record_id, version);
CREATE INDEX identifier_period_due_idx ON pix.identifier_period (over_at)
    WHERE NOT settled AND over_at IS NOT NULL;
