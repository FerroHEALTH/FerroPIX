<!-- SPDX-FileCopyrightText: Cadasto B.V. -->
<!-- SPDX-License-Identifier: BUSL-1.1 -->

# Architecture

FerroPIX is the FerroHEALTH family's Master Patient Index: the Patient
Identifier Cross-reference Manager of PIXm, the Patient Demographics
Supplier of PDQm and the Patient Identity Registry of PMIR, with the HL7 v2
PIX and PDQ transactions on the same store, and the minter of the
pseudonymous identifiers the clinical domain names a patient by. It runs as
one server over PostgreSQL, with an operator console beside it for the data
stewards who keep the cross-reference true.

This document is the design of record. It is the output of the design pass
of 2026-10-21 over the vendored specifications (`docs/specs/`), the three
sibling consoles (FerroFED, FerroEHR, FerroTERM) and the FerroUI component
library, under the owner's decisions of the same day:

- FerroPIX is a standalone server with its cross-reference in PostgreSQL.
- It ships two OCI images, the server and an operator console; the console is
  the fifth FerroUI console, beside FerroBRIDGE, FerroEHR, FerroFED and
  FerroTERM, and must be the best of the family.
- Both images are released at SLSA Build Level 3 through reusable release
  workflows, as FerroFED's are.
- Where FerroUI lacks a component or a pattern, the gap is filed and built in
  FerroUI, never drawn by hand in FerroPIX.
- An identifier lookup uses `POST`, so a BSN never sits in a URL (#52).

Every decision names its ground: a section of a vendored IHE text (the
implementation guide pages are cited by volume and section, `PIXm 3.1.0
§2:3.83.4.1.2`), a section of HL7 FHIR R4, an RFC, or a W3C recommendation.
Where no specification governs a decision (the store, the matching, the
process model, the configuration, the console), the text says so: "no
specification governs this: our own design". The ITI TF-2 texts of the HL7
v2 transactions are not vendored yet; section 7 names them by transaction
and the issue that vendors them, and cites no section of them until then.

Section 15 is the decision register. Section 14 is the build order, which
the tracker's milestones carry.

## 1. The problem and the specification pins

A patient is known to every system by that system's own identifier: a
hospital number, a laboratory number, a national number. A system that
holds one of them and needs another, or that knows only a name and a birth
date, asks the Master Patient Index. The index holds the identifiers of each
identifier domain, the demographics the matching needs, and the links that
say which identifiers name one person. It holds no clinical data.

Three IHE profiles define the FHIR face of that index, and the ITI Technical
Framework defines the HL7 v2 face:

| Profile | Actor FerroPIX is | Transactions | What they do |
|---|---|---|---|
| PIXm 3.1.0 | Patient Identifier Cross-reference Manager | ITI-83, ITI-104 | the cross-reference query, and the feed that adds, revises, resolves a duplicate and removes a patient identity (PIXm 3.1.0 §1:41.1.1.3, §1:41.4.1) |
| PDQm 3.2.0 | Patient Demographics Supplier, with the Match Operation Option | ITI-78, ITI-119 | the demographics search and the graded match (PDQm 3.2.0 §1:38.1.1.2, §1:38.2.2) |
| PMIR 1.6.0 | Patient Identity Registry | ITI-93, ITI-94 | the master identity feed and the subscription to it (PMIR 1.6.0 §1:49.1.1.1) |
| ITI TF, PIX and PDQ | Patient Identifier Cross-reference Manager, Patient Demographics Supplier | ITI-8, ITI-9, ITI-10, ITI-21, ITI-22 | the HL7 v2 feed, query, update notification and demographics query (section 7) |

PIXm leaves the cross-referencing itself open: "the cross-referencing
process (algorithm, human decisions, etc.) is performed within the Patient
Identifier Cross-reference Manager, but its specification is beyond the
scope of IHE" (PIXm 3.1.0 §2:3.104.4.1.3), and "it may also provide other
triggers (e.g., manual linking or unlinking in case when the rules and
algorithms go wrong)" (PIXm 3.1.0 §1:41.4.1). Sections 4 and 5 and the
console are that open part, and they are FerroPIX's own design.

**Pinned versions.** The pins live in `docs/VERSIONS.md`, held by
`scripts/checks/versions.sh`. This table records the ground of each.

| Component | Pin | Ground |
|---|---|---|
| IHE PIXm | 3.1.0 (`ihe.iti.pixm`) | the profile the crate `ihe-iti` implements and the server answers; its `CapabilityStatement-IHE.PIXm.Manager` is the server's declared shape |
| IHE PDQm | 3.2.0 (`ihe.iti.pdqm`) | the search and the `$match` the server answers; `CapabilityStatement-IHE.PDQm.PatientDemographicsSupplier` and `…SupplierMatch` |
| IHE PMIR | 1.6.0 (`ihe.iti.pmir`) | the master identity feed and subscription; `CapabilityStatement-IHE.PMIR.PatientIdentityRegistry` |
| IHE BALP | 1.1.4 (`ihe.iti.balp`) | the audit record of every transaction and of every steward action (section 9) |
| IHE ITI TF-2, the PIX and PDQ transactions | ITI-8, ITI-9 and ITI-10 at Revision 20.0, ITI-21 at Revision 20.2, ITI-22 at Revision 20.1, each page by sha256 (`docs/VERSIONS.md`) | the HL7 v2 face (section 7); vendored cache only, since each page reproduces HL7 tables |
| HL7 FHIR | R4 (4.0.1) | the resources, search and REST interactions the profiles constrain |
| HL7 v2 | the version each transaction names in ITI TF-2 | the segments and fields of the v2 messages |
| `hl7v2-types`, `ferrobridge-hl7v2` | FerroBRIDGE's published line, pinned exactly | the v2 tables, the MLLP codec, the parser, the acknowledgment and the message writer; FerroPIX writes no second parser and no second writer (`CLAUDE.md` §Scope) |
| `ihe-atna` | the FerroAUDIT line, pinned exactly | the BALP `AuditEvent` builder, the audit spool and the forwarder over the audit outbox |
| `ferrohealth-smart` | the FerroSMART line, pinned exactly | the resource-server side of SMART App Launch and OAuth 2.0: token checks, issuer metadata, Basic users; and the console's OpenID Connect relying-party client |
| `@ferrohealth/ui`, `laravel-rust`, `ferrohealth-session` | the FerroUI, Laravel for Rust and FerroSMART lines, pinned exactly | the console's frame and components, its app and its steward sign-in (section 12.1, `.claude/memory/ferroui-lockstep.md`) |
| PostgreSQL | 19 | the one store (section 4); `uuidv7()` for every database-minted id, `UNIQUE … WITHOUT OVERLAPS` for the temporal link table |
| Netherlands Generic Functions | `fhir.nl.gf` 0.3.0 | the BSN, the pseudonymised BSN and the NVI (section 8) |

## 2. The shape

The family's shape, which FerroFED fixed as its decision A55 and FerroBRIDGE
and FerroTERM followed: a server that answers an API and holds no browser
session, and a console that is its own binary and image, every page drawn
whole on the server with FerroUI's components and FerroUI's small script
modules on top (FerroUI 0.6, FerroHEALTH/FerroUI#510), with a
backend-for-frontend that holds the operator's session and calls the server
with the operator's own token. No specification governs the process model:
our own design, after the siblings.

```mermaid
flowchart TB
    feeds["PIXm Source / PMIR Source<br/>(ITI-104 feed, ITI-93 feed)"]
    queries["PIXm Consumer / PDQm Consumer<br/>(ITI-83, ITI-78, ITI-119)"]
    subgraph server["ferropix (the server)"]
        fhir["/fhir: the PIXm Manager, PDQm Supplier, PMIR Registry"]
        mllp[":2575: the MLLP listener (ITI-8, ITI-9, ITI-21)"]
        operator["/operator: the steward's API (the console's only road)"]
        health["/health: liveness and readiness"]
    end
    console["ferropix-console (the console): server-rendered FerroUI<br/>OIDC sign-in, session on the console's server"]
    feeds --> server
    queries --> server
    server --> pg["PostgreSQL 19 or 18 (schema pix)"]
    server --> atna["ATNA repository (BALP)"]
    console -- "/operator, with the steward's token" --> operator
```

- **`app/ferropix-server`**, binary `ferropix`, image
  `ghcr.io/ferrohealth/ferropix`. One process: the FHIR face under
  `{base}/fhir`, the MLLP listener on its own port, the operator API under
  `{base}/operator`, the health family, the audit sender and the PMIR feed
  sender.
- **`app/ferropix-console`**, binary `ferropix-console`, image
  `ghcr.io/ferrohealth/ferropix-console`. A pure HTTP client of the operator
  API. It links `ferropix-operator-api` (the serde types of every operator
  document, so a field renamed on one side fails the other's build, the
  shape FerroBRIDGE #777 fixed), and no other workspace crate; a
  dependency-closure test holds it to that. Its pages are drawn with the
  npm package `@ferrohealth/ui` (section 12.7).
- **`crates/ihe-iti`** gains the server sides as features (`pixm-server`,
  `pdqm-server`, `pmir-server`): the typed request readers and response
  writers of each transaction, the operation and search parameter decoding,
  and the `OperationOutcome` of each refusal, with no store and no HTTP
  framework, so FerroFED can take them too. The store, the matching and the
  router stay in `app/`.

## 3. The server process and its configuration

No specification governs the process model or the configuration: our own
design, in the family's shape (FerroFED's `app/ferrofed-server`,
FerroBRIDGE's `app/ferrobridge-server`).

**Subcommands.** `serve` runs the server; `config check` loads and validates
the configuration and exits; `healthcheck` asks `GET {base}/health/readiness`
of the process beside it with a short timeout and exits 0 or 1, the
container `HEALTHCHECK`; `db migrate` applies the pending migrations,
refills the scoring features of every record head written under another
normalisation (section 5.2), checks the sealing key and applies the
`[[domain]]` seed, and exits (`serve` does the same at start, the
migrations and the refill unless `[db] migrate = false`, which instead
refuses to start while a head holds stale features); `db
reseal --old-key-file <path>` rotates the sealing key (section 4.2).

**Configuration.** `ferrohealth-config`, the family loader, reads the
defaults, one TOML file named by `FERROPIX_CONFIG` or `--config`, the
environment variables `FERROPIX__<SECTION>__<KEY>` (two underscores between
levels) and the `--set key=value` arguments, each over the one before, with
`RUST_LOG` as the alias of `telemetry.filter`; every table is
`deny_unknown_fields`, so a misspelled key refuses the start, and `config
check` prints each key with the layer that set it. Every secret is a
`ferrohealth-secret` `Secret` that renders as `***` through `Debug`,
`Display` and `Serialize`, read from the value or from a `<key>_file`
sibling (the file's trailing line ending removed, the text read zeroed), so
no consumer ever holds a bare string. A URL that may carry a password
(`[db] url`) is a `SecretUrl`, rendered with its userinfo and query replaced.
`profile = "production"` is the default and refuses every development
setting: the `[dev]` table, Basic users, a secret set inline instead of
through its `_file` sibling, a plain `http` public base URL off loopback and
a plain `http` audit repository. `profile = "development"` admits them for a
loopback run with Basic users and no TLS, and `[dev] loopback` (on by
default) refuses a listener on any address but a loopback one. An error
names the key and never the value, and a parse error keeps the parser's
message and position without quoting the line.

| Section | Holds |
|---|---|
| `public_base_url` | the top-level key: the `[base]` the `CapabilityStatement` and every `targetId` name |
| `[server]` | `ferrohealth-server`'s `ServerSection`: `listen`, `base_path`, `body_limit`, `request_timeout`, `header_read_timeout`, `idle_timeout` (a kept-alive connection idle that long is closed), `drain_delay` and `shutdown_timeout` (the bounded drain on `SIGTERM`), the overload bound, the trusted proxies, the compression and `[server.tls]`; `[server.caller_rate]` is refused, since no per-caller limit is mounted |
| `[telemetry]` | `ferrohealth-telemetry`'s section: the filter, the format, the logged query parameters and `[telemetry.otlp]` |
| `[db]` | `url` or `url_file`, the pool size, `migrate`, `data_key_file` (the sealing key of section 4) |
| `[auth]` | `ferrohealth-smart`'s `AuthSection`: the `[auth.issuer.<name>]` tables by name, each naming its issuer, a SMART App Launch 2.2 authorization server unless `kind = "federation"`, with its `profile` table, its audience (`{public_base_url}/fhir` unless set) and its RFC 8414 metadata, key set or RFC 7662 introspection, a `federation` table for a `federation` issuer and an `attributes` table, whose IUA attributes the BALP user agent carries (BALP 1.1.4 §3:5.7.5.4), `[auth.tls]`, `[[auth.basic.users]]` under the development profile only, each a person holding its credential alone, `product_scope`, the steward scope; `[auth.dpop]`, an issuer's `party` table and an issuer's `role_claims` are refused, since FerroPIX would never apply them (our own design) |
| `[trust]` | `[[trust.issuer]]`: the `clients` each issuer, named by its `[auth.issuer.<name>]` table, may vouch for as a Source |
| `[basic_grants]` | `ferrohealth-smart`'s `BasicGrants`: the scopes of each Basic user, `[basic_grants.<user-id>] scopes`, never a `system/` scope or a role, and never for a user `[[auth.basic.users]]` does not list (our own design) |
| `[[domain]]` | the identifier domains to seed at start, each `system`, `name`, `kind`, `identifier_type` and `source_client_id`; applied as insert-if-absent, never an update, so the database stays the record (section 4) |
| `[matching]` | the thresholds, the field weights, the blocking keys, `auto_link` |
| `[pixm]`, `[pdqm]`, `[pmir]` | each profile's switch and options: `[pixm] remove_patient` (PIXm 3.1.0 §1:41.2.1), `[pdqm] deprecated` (which of the policy choices of PDQm 3.2.0 §2:3.78.4.1.3 case 6 the supplier takes), `[pmir] feed` (the outbound ITI-93 sender's retry bounds and, in `[[pmir.feed.consumers]]`, the Consumers it authenticates to with IUA or mutual TLS) |
| `[hl7v2]` | `listen`, `default_charset`, `frame_limit`, the timeouts, `[[hl7v2.senders]]` (section 7) |
| `[erasure]` | the journal of erasures: `journal`, `key_file`, `number_key_file` and `keep_numbers`, all or none and none with a default (section 4.2) |
| `[audit]` | the ATNA repository the BALP records go to (`[audit.endpoint]`, `ferrohealth-smart`'s endpoint table, whose `url` is a FHIR base for the FHIR Feed, BALP 1.1.4 §1:52.1.1.1, reached through its outbound client), the spool directory and its bounds |
| `[terminology]` | the FHIR R4 terminology server the HL7 v2 face translates every table value on (`[terminology.endpoint]`, the same endpoint table, section 7) |
| `[operator]` | the operator API switch (`enabled`, off by default; on requires `[auth]`), `admin_scope`, and `erasure_scope`, which has no default and which production refuses |
| `[usage_report]` | the FerroPULSE report (section 9) |

A `[[domain]]` entry whose `source_client_id` no `[[trust.issuer]]` lists in
its `clients` is refused at load, as is a seed that names one system twice;
a Basic user is a person and never a Source.

## 4. The cross-reference store

No specification governs the store: our own design. PIXm fixes what the
store must answer (PIXm 3.1.0 §2:3.83.4.1.3: the identifiers that match a
source identifier, by target domain) and what the feed does to it (§2:3.104.4.1.3,
§2:3.104.4.2.3, §2:3.104.4.3.3), and the design follows FerroEHR's storage
discipline: write-once history rows, one mutable head row per object, and a
temporal link table under `UNIQUE … WITHOUT OVERLAPS`, which PostgreSQL has
had since version 18, so a change closes a row and never deletes one.

### 4.1 The model

Four nouns, and the history of each:

- **An identifier domain** is an assigning authority: the `system` of a
  FHIR identifier (`urn:oid:…` or a URL), the PID-3.4 assigning authority of
  a v2 message. Exactly one Patient Identity Source feeds a domain (PIXm
  3.1.0 §2:3.104.4.1.3: "shall only recognize a single Patient Identity
  Source per domain"), named by the client id of the token that feeds it.
  A domain has a `kind`: `local` (a system's own numbers), `authoritative`
  (a national number such as the BSN, which the deterministic match may
  link on), or `master` (FerroPIX's own, the PMIR Master Patient
  Identification Domain, whose identifiers are the person ids below).
- **A source record** is what one domain said about one patient: its
  identifier in that domain and the demographics the feed carried (the
  elements of the PDQm Patient profile, which the Manager must accept, PIXm
  3.1.0 §2:3.104.4.1.2.1). One record per `(domain, identifier)`. A feed
  writes a new version; the record's head points at the current one.
- **A person** is the cross-reference: the set of source records FerroPIX
  holds to be one patient. It is the Patient Master Identity of PMIR (PMIR
  1.6.0 §1:49.1.1.1) and the `Patient` resource the FHIR face serves
  (section 6). A person is `active`, or `merged` into a survivor.
- **A link** joins a source record to a person for a period. Its `kind`
  says why: `feed` (the record's first person, made when the record arrived
  alone), `deterministic` (an authoritative identifier agreed),
  `probabilistic` (the scorer crossed the auto-link threshold),
  `steward` (a reviewer decided), `source` (the Source resolved a duplicate
  or merged, ITI-104 or ITI-93), `merge` (moved by a person merge). A
  closed link keeps its `ended_at` and the action that ended it.

Beside them: **a candidate** is a pair the scorer found worth a human look,
with its score and evidence (section 5); **a merge** records one person
merged into another with every effect, so it can be reverted; **a
pseudonymisation domain** names a consumer of pseudonyms (FerroEHR's
`subject_namespaces`), and **a pseudonym** is the UUID a person carries in
it (section 8); **a steward action** is one row of the console's audit
trail; **a subscription** is a PMIR ITI-94 subscription with its delivery
state.

### 4.2 The schema

One schema, `pix`, one migration set under `app/ferropix-server/migrations/`
(`sqlx migrate`, one concern per file, the grants in the last file of the
set, which a unit test holds; a released migration is never edited or
renumbered, so a migration added after a release is followed by the grants
again), embedded in the binary and applied in order by `db migrate` or at the
start of `serve`, under the migrator's advisory lock, with its bookkeeping in
`pix._sqlx_migrations`; the migrator creates the schema, and `btree_gist`
is installed into `pix`, so the runtime role needs no other schema. Every
database-minted id is `uuidv7()`, so ids sort by time and the history of a
row reads in order without a sequence.

| Relation | Columns (the load-bearing ones) | Notes |
|---|---|---|
| `identifier_domain` | `id`, `system` (unique), `name`, `kind`, `identifier_type`, `source_client_id`, `sensitive`, `time_zone`, `created_at`, `retired_at`, `answered_by` | retired, never deleted; a retired domain answers `targetSystem not found` (section 6) |
| `source_record` | `id`, `domain_id`, `identifier_hmac` (unique with `domain_id`), `identifier_sealed` or `identifier_value` (exactly one), `key_id`, `head_version`, `active`, `replaced_by` (a `source_record.id` of the same domain), `removed_at`, `confidentiality` | the one mutable row per record; `confidentiality` is the place of its code from the least strict, `0` (section 6.2); `replaced_by` is the Source's own duplicate resolution (PIXm 3.1.0 §2:3.104.4.2.3) |
| `record_confidentiality` | `record_id`, `stated`, `given` (jsonb) | one row per record that has a confidentiality: the code its Source stated last, and what merges brought, by the replaced record; apart from `source_record`, so a feed that states none pays nothing for it |
| `record_hold` | `record_id`, `case_number`, `held_by`, `held_at` | a record that is not erased while its row stands |
| `erasure` | `id`, `at`, `actor`, `domain_id`, `ground`, `case_number`, `records`, `persons`, `messages`, `left_by` | write-once: one row per erasure, naming neither the record nor the person; `left_by` is the administrator who left its records standing after a restore |
| `erasure_journal` | `journal`, `number`, `name`, `next_journal` | one row: the journal the store keeps, the last line it holds, and the id it begins its next journal under |
| `erased_number` | `trace`, `key_id`, `system`, `erased_on`, `refused_on`, `lasting` | one row per own number of an erased record and per pseudonym of an erased person: an HMAC under a key the store does not hold, and the day a source last sent the number |
| `record_block` | `record_id`, `block_phonetic`, `block_month`, `block_initial`, `block_postal` | one row per record: the blocking keys of section 5.2 of the head version, indexed (the phonetic key as one index on block, month and initial), written by the statement that moves `head_version` (#724, #1021) |
| `source_record_version` | `id`, `record_id`, `version`, `demographics` (jsonb), `received_at`, `channel` (`fhir`, `v2`, `pmir`), `request_id`, `stated` | write-once; every feed inserts one; the demographics hold no identifier (the fed `Patient` without `identifier`, `contained`, `text`, `id` and `meta`, and of `link` the absolute reference of a `seealso` to a `RelatedPerson` alone, PMIR 1.6.0 §2:3.93.4.1.2.5, which the matching never reads) |
| `carried_identifier` | `id`, `record_id`, `version`, `domain_id`, `identifier_hmac`, `identifier_sealed` or `identifier_value`, `key_id` | every identifier a version carries in a domain the store knows, the record's own included, found and sealed as a record's own; kept, never deleted, rewritten only by `db reseal` |
| `identifier_given` | `carried_id`, `record_id`, `version`, `given_by`, `given_at` | one row per carried identifier a merge gave a record and its Source did not state: the merges, and the time of the last; apart from `carried_identifier`, so a feed that merges nothing pays nothing for it |
| `identifier_period` | `carried_id`, `record_id`, `version`, `period`, `from_at`, `doubt_at`, `over_at`, `due_at` | one row per carried identifier whose Source states a period: the start and the end as stated, and for an `authoritative` domain its first moment, the first moment it may be over and the moment it is; `source_record.dated` says that a record has any, so one that has none pays nothing for it |
| `identifier_ahead` | `id`, `record_id`, `version`, `domain_id`, `identifier_hmac`, `identifier_sealed` or `identifier_value`, `key_id`, `period`, `from_at`, `over_at`, `doubt_at`, `alone`, `due_at` | an identifier of an `authoritative` domain whose period begins later, sealed as a carried one and kept apart, so no answer and no match reads it before; it stands until a later message states the identifiers of the record, and the next period of the identifier the record is fed under until one states another period of it |
| `person` | `id`, `status` (`active`, `merged`), `merged_into`, `created_at`, `changed_at` | the Patient Master Identity; `id` is the FHIR `Patient.id`; `changed_at` is the last time a link of it opened, closed or moved, a record it holds changed what the person shows (the revisions `pix.serve` recomputes), or its status changed, kept by the triggers beside `pix.serve` and indexed for the operator API's person list |
| `link` | `id`, `record_id`, `person_id`, `kind`, `score`, `evidence` (jsonb, a `probabilistic` link's alone), `valid` (`tstzrange`), `made_by` (an actor), `made_at`, `reason`, `ended_by_action` | `UNIQUE (record_id, valid WITHOUT OVERLAPS)` over `btree_gist`, so a record is in one person at any instant and the history is the table; a partial B-tree index on `record_id` where `upper_inf(valid)` finds a record's open link (#718) |
| `candidate` | `id`, `record_a`, `record_b`, `a_version`, `b_version`, `score`, `grade`, `evidence` (jsonb), `status` (`open`, `linked`, `not-a-match`, `deferred`, `withdrawn`), `decided_by`, `decided_at`, `reason`, `deferred_until` | the review queue; a `not-a-match` pair is not queued again until either record changes; a `withdrawn` one shared a number alone, which a message replaced by another, and is queued again when it does (#1493) |
| `merge` | `id`, `survivor_id`, `merged_id` (empty for a Source's merge that joined no two persons), `kind` (`steward`, `source`, `deterministic`, `probabilistic`), `made_by`, `made_at`, `reason`, `reverted_at`, `reverted_by`, `revert_reason`, `xact` | one row per merge; `xact` is its transaction, which the outbox rows it wrote share |
| `merge_effect` | `merge_id`, `record_id`, `from_person`, `link_closed`, `link_opened`, `replaced_by`, `version_before` | what the merge took, which the revert gives back; the record a Source's merge subsumed has no `link_opened` and names the record that replaced it and its version from before the merge message; `from_person`, `link_closed` and `version_before` are empty for a number the store knows from the merge message alone |
| `pseudonym_domain` | `id`, `namespace` (unique), `name`, `consumer_client_ids`, `reader_client_ids`, `subscriber_client_ids`, `created_at`, `retired_at` | the consumers are the clients whose ITI-83 queries read and mint in it (D38), the readers those that read and never mint; seeded from `[[pseudonym_domain]]` |
| `pseudonym` | `person_id`, `domain_id`, `value` (uuid, unique), `minted_at`, `returned`, `minted_for` | immutable but for `person_id`, which `pix.hand_over` alone changes when two persons are taken apart, `minted_for` keeping whom it was made for; resolved through the merge chain; `returned` when it was given back after a restore (section 8) |
| `steward_action` | `id`, `kind`, `actor`, `at`, `person_id`, `second_person_id` (the other person of a pair kept apart), `record_id`, `candidate_id`, `merge_id`, `reason`, `request_id` | the console's audit trail; every row also goes out as a BALP record (section 9) |
| `subscription` | `id`, `resource` (jsonb), `status`, `criteria`, `endpoint`, `error`, `client_id`, `headers_sealed`, `key_id`, `created_at`, `deleted_at`, `ending_until` | ITI-94; `client_id` is the client it belongs to, and the headers are sealed under the key `key_id` names; `ending_until` is how long the message of an erasure is still sent after its end (section 6.3) |
| `pseudonym_question` | `id`, `value`, `first_person`, `aside`, `state`, `asked_at`, `answered_at`, `merge_id`, `by_steward`, `stated_at`, `stated_in` | whose a pseudonym is that persons taken apart can each have (section 8); `aside` while it is named at nobody |
| `pseudonym_question_other` | `question`, `person` | each patient of a question but the first (#1473) |
| `pseudonym_load` | `subscription_id`, `domain_id`, `after_person`, `asked_at`, `done_at` | how far the pseudonyms that exist were sent to a subscription (section 8) |
| `death_held` | `record_id`, `version` | a death the upgrade to v0.0.82 found in a record that was removed, replaced by its Source or of a retired domain, which is not shown while that version is the record's last (D43) |
| `death_load` | `subscription_id`, `after_person`, `asked_at`, `done_at` | how far the deaths the upgrade to v0.0.82 made visible were sent to a subscription (section 8) |
| `outbox` | `id`, `channel`, `destination`, `media_type`, `payload_sealed`, `key_id`, `attempts`, `max_attempts`, `next_at`, `delivered_at`, `abandoned_at`, `last_failure`, `subscription_id`, `erasure`, `news`, `xact` | outbound messages written before their request is acknowledged: XCPD asynchronous answers, the ITI-93 messages to PMIR subscribers (each naming its subscription, delivered in order per subscription while it is active), and ITI-10's notifications next; the payload sealed under the store's key for its row id, claimed under a lease, retried, abandoned when spent, resealed by `db reseal` (D34); a settled row holds no payload, which a trigger empties with the statement that settles it (#1351) |
| `audit_outbox` | `id` (identity), `record_sealed`, `key_id` | the BALP record of every write, inserted in the write's transaction and deleted once the repository took it (D41); the record DEFLATE-compressed and sealed under the store's key, resealed by `db reseal` |
| `audit_quarantine` | `id`, `record_sealed`, `key_id`, `quarantined_at` | a record the repository refused, kept for an operator; the readiness indicator `audit_outbox` is down while it holds one |
| `v2_receipt` | `control_id`, `sending_facility`, `received_at`, `ack_code`, `lag_seconds`, `event`, `person_id`, `error_code` | the MSH-10 of each v2 message, so a resent message is acknowledged again and not applied twice (section 7), with its lag from the instant its MSH-7 names, its trigger event, the person its record is in and its first error code, which a source's page shows |
| `seal_key` | `key_id`, `pending_key_id`, `set_at` | one row: the id of the key the identifier columns are written under, and the key an unfinished `db reseal` moves them to |

**Erasure** (#1352, GDPR Art. 17(1); how an index erases is our own design). `feed::erase`
takes one record of one Source out of the store, in one transaction. `POST
/operator/erasures` calls it for the body the domain names in `answered_by` (Art. 4(7)), with what `POST /operator/erasures/preview`
said goes. Both take `[operator] erasure_scope`, which has no default and reaches every
body, and are mounted under the development profile alone until #1352 is done.
Each message of an erasure carries its act (`outbox.erasure`), so the answer and the audit record name who was told and who was not.

- **What goes:** the record and those it replaced, with their versions, identifiers, keys,
  links, pairs and part in a merge. The person goes when no other record had its last link
  to them, with the persons merged into them, their pseudonyms and every link that is
  history. The erasure of a person with a pseudonym is refused until the request says that
  the records under it are dealt with, and that of a held record always (`record_hold`).
- **What is asked:** the request states each record that goes, with its version, and each
  person who goes, as `reach::goes` read them. When anything else would go by now, a record
  its Source merged in or a person who stays, nothing does.
- **The locks:** every record that was ever in one of the persons, of every Source, in the
  order of section 4.3, and then the rows of the persons. A feed serves its person before it
  takes the person's lock, so one of another Source would otherwise write back what it had
  read of the erased record. The domains are held too, whose change serves their persons.
- **What a person who stays loses:** the evidence and the reasons of their links and
  merges, which can hold values of the erased record. `pix.serve` serves them again.
- **Waiting messages:** a row does not say whom it tells of, so that no feed pays for it.
  The erasure opens each waiting one, withdraws those that tell of the person or hold a
  number of the record, and announces the persons they told of as they are now. A waiting
  XCPD answer goes for a number another record carries too. One that does not open refuses
  the erasure and is named, so an operator can pass over it.
- **Who is told:** a person who goes is announced as deleted, also when the Source removed
  the record before, and to a subscription that is off too, which finds it when it is
  enabled (GDPR Art. 19). A subscriber whose message was withdrawn, or whose criteria named
  the patient, and whom no message of the act tells is named to the administrator, as is
  each HL7 v2 consumer without one and each ending subscription without a deletion. A row
  says what it tells (`outbox.news`): a deletion, the person who stays with other records, or
  somebody else whom a withdrawn message named. One that ended is sent the deletions alone,
  and is named as not told when news of the person who stays waited for it. A message is written only while its subscription takes it, asked in the
  same statement under the row's lock, so a feed that races with the end writes none.
- **The way past the triggers:** `pix.erase` alone. It runs as the owner of the schema and
  sets `pix.erasing` for its own time, and `pix.refuse_change` asks for both.
- **The check:** before the commit `pix.naming` reads the columns of the catalog for each
  erased id, the HMAC of each number and each blocking key that no other record has, and one
  that is found refuses it all. What is sealed or packed is not read.
- **A subscription whose criteria name a number or the person** is ended by the erasure, after
  its messages are written, and emptied, as is one that ended before. The answer names its
  client, and it has its audit record.
- **An erased number is refused** (`feed::erase::trace`). The own number of each record that
  went leaves an HMAC over the system of its domain and the number, under a key of its own
  (`erasure.number_key_file`), because an HMAC cannot be written again under a new key. A
  feed looks for it when it is about to insert a record, and under the lock of the number,
  so a feed that waited for the erasure finds it. ITI-104 answers `422` `business-rule`,
  ITI-93 the same for that one identity, HL7 v2 `AE`; a merge that names one on either side
  is refused too. A number a record only carries refuses nothing. The trace goes
  `keep_numbers` after the last refused message, also while the journal is not whole. It has
  days and no instants (GDPR Art. 5(1)(c)), since an instant would name its act. An erased
  pseudonym leaves a trace that does not lapse, and `pseudonym return` gives it to nobody:
  the record under it may be kept longer. A replay leaves out traces of another key and says
  so. A message that removes the number answers
  as for any the store does not hold. A server whose key is not the one of the traces does
  not start. The trace is health data, whose ground the site names (GDPR Art. 9(2)(h),
  17(3)(b) and (c)).
- **An erased number is accepted again** (`feed::erase::accept`) by a steward or an
  administrator, who says whom it is for (another person, or the same patient) and why. Its
  trace goes, and the act takes the next line of the journal, since the replay of the
  erasure would else write the trace back and refuse the new person. The line holds the
  trace, the id of its key and not the number. While a record has the number, one a replay left standing, it is
  not accepted for another person, whose messages would be written over that record; a
  replay then stops at the line, and `--leave` does not pass it. A trace of another key
  compares with nothing, so a person looks and may leave the line.
- **The statistics of PostgreSQL** keep samples of names and numbers until an `ANALYZE`, so
  `pix.erase` analyzes each table that has any, and clears those of an empty one.
- **What stays:** the act in `erasure`, with no id of what it erased, the steward's actions
  without the ids and reasons, and the audit trail. No foreign key ties an action to what
  it names: `ON DELETE SET NULL` would read the whole trail for every row that goes, and
  leave the reason. A view or a reveal holds the row of its person instead, so one that
  waits for an erasure is written without the person and the reason.

**The journal of erasures** (#1353, GDPR Art. 17 and 32(1)(c); our own design). A backup
brings an erased record back, so each erasure writes one line outside the database, and a
store that lacks one is not served.

- **A line** is one file. In the open it has its journal, its number, its instant and an
  HMAC that names the act. Sealed under a key of its own it has the act as `erasure` holds
  it, the random id of each record with a mark of each of its versions, a mark of each
  pseudonym that went, and the trace of each number, which a replay writes for every line
  that reads, also when the store has none of its records or they are left. It holds no
  number, name or date of a patient. The sealed part is
  padded, so its size does not tell how much went. Line 0 is written when the journal
  begins and erases nothing; its name is an HMAC of the journal's id, so an empty
  directory or another key is found before the first erasure.
- **The order of an erasure:** all of it is done in the transaction and checked; the row
  `erasure_journal` is locked; the line is written beside its number and synced; the
  transaction commits; the line takes its number, tried twice; the administrator is answered, with
  `line_safe` false when it did not. A line
  without its number whose act the store holds takes it at the next look. One whose act
  the store lacks was answered to nobody as done, so it goes and the next erasure takes the
  number. Order hangs on the number alone, never on a clock.
- **The store knows by itself** which journal it keeps and how far it came. A start compares
  that with the directory under the row's lock and refuses a store that is behind, a
  journal that is behind, another journal, and a store that keeps one when `[erasure]` is
  missing. Only a line of this journal that opens under the key, or whose time is over,
  says that the store went back; any other file with the name of a line is damage. A
  running server looks every 30 seconds and ends when its store went back. Damage, and a
  journal that cannot be used, stop the erasures and no server that serves.
- **One thread** at a time works on the files, so a volume that hangs keeps one and the
  rest of the server its own. A caller waits 10 seconds for its turn and its work.
- **`erasure replay`** does the lines the store lacks in their order, each in its own
  transaction with its audit record, by record id, so a merge made after the backup is not
  needed. It tells nobody again. What was done since the restore is a person's in every
  run, until they answer the line with `--do` or `--leave`: a version of a record or a
  pseudonym the line has no mark of, a hold, a line past its time, a damaged one. `--leave`
  takes these alone, with a reason. A damaged line that is left gets an empty one in its
  place, and what it held is kept beside it.
- **`erasure new-journal`** begins a journal in an empty directory, or ends the keeping, and
  records who decided it. A store without patients begins one by itself. No replay goes from
  a backup of the old journal to an erasure in the new one. The store holds the id of its
  next journal before it begins it (`next_journal`), so it takes up a beginning of its own
  that was cut off, and no journal that another store began (#1365).
- **Past `keep_numbers`** a line loses its sealed part and keeps its number, so the count
  holds.
- **`db migrate`, `db reseal` and the `matching` jobs** do not ask for the journal;
  `pseudonym return` does.
- **Not seen:** a database and a journal that went back to one night together; the
  newest lines cut off a journal that still reaches the backup; a backup from before the
  journal, when `[erasure]` is missing or the release is older; and a copy of the store
  that writes in the directory of the original.
- **Cost for a feed:** none. No feed reads the row or the journal.

**Sealing.** An identifier value is personal data and, in a domain marked
`sensitive` (the BSN, by default every domain), it is stored sealed:
`identifier_sealed` is a format byte, a random 96-bit nonce and the value
under AES-256-GCM with the key `[db] data_key_file` names (the base64 of 32
random bytes), the domain id as associated data, so a sealed value moved to
another domain does not open. In a domain not marked `sensitive` the value
is `identifier_value`, plain. Either way `identifier_hmac` is HMAC-SHA256 of
the domain id and the value, as the feed normalised it (section 5.1), under
a second key derived from the first with HKDF-SHA256 (RFC 5869), which is
what the equality lookups of ITI-83, ITI-104 and the `identifier` search
parameter use; the domain id in it keeps one value in two domains from
showing as one. A database dump therefore shows no sealed identifier, and a
lookup is one probe of the `(domain_id, identifier_hmac)` index. The
demographics are not sealed: the search of ITI-78 needs prefix and
`:exact` string matching (PDQm 3.2.0 §2:3.78.4.1.2.2) and the scorer needs
the values, so they stay plain in a database whose roles and disk the
operator protects, as FerroEHR keeps its party records plain and seals only
`national_identifier`. Every row carries the `key_id` it was written under,
16 bytes derived from the key, and `seal_key` names the store's key: the
first start records it, and a start under another key is refused, since it
would find nothing and answer every identifier as unknown. The key is
rotated by `db reseal`, the one subcommand that reads the old key: it marks
the configured key pending in `seal_key`, which refuses every start until it
finishes, rewrites the HMAC of every record and of every carried
identifier, and the sealed value of every sealed one, in batches of 500, one transaction each, so an interrupted run
resumes, and records the new key once no row is left under the old one. No
specification governs sealing: our own design.

**Roles.** The server connects as `ferropix`, which owns schema `pix` and
nothing else, and runs the migrations itself unless `[db] migrate = false`.
A deployment that migrates with another role runs `db migrate` as that role,
and the grants file gives `ferropix` the schema and its rows, without
`UPDATE` or `DELETE` on the write-once relations, which a trigger refuses to
any role. A boot gate refuses to serve when the connected role can read any
schema beside `pix`: a superuser, a member of `pg_read_all_data`, or a role
with `SELECT` on a table, view, materialized view, foreign table or sequence
in another schema, the system catalogs aside; `db migrate` is not gated,
since the role it runs as may be wider. After FerroEHR's
`verify_domain_isolation`.

### 4.3 Transactions and concurrency

Every write is one PostgreSQL transaction at `READ COMMITTED` with explicit
locks, and every steward decision carries the versions it was made against
(optimistic concurrency), so a decision made on a stale screen is refused
with `409` and the console re-reads. No specification governs the
boundaries: our own design.

- **A message about another person under a number of a `local` domain waits for a steward**
  (`src/feed/waiting/`, #1428). It is refused in its own transaction when two
  of the first given name, the birth date and the number of a domain that gives a person one
  differ (#1447, #1448), or one of them for a message that writes the death of a patient who lives,
  each as the message itself states it; an `authoritative` number refuses such a death. A number the
  record no longer has is compared as its Source last stated it. The message is then kept whole and sealed in a second transaction, beside a question on the
  record; `source_record.standing` says that one stands, so an ordinary message learns it from
  the row it locks and runs no statement more. While it stands, a message that states neither the
  given name nor the birth date held waits too, and so does one with the first name of the person
  who waits that leaves out their number. HL7 v2 answers `AA` with a warning (HL7 v2.5.1
  §2.3.2: a message in a queue as safe as the database may be acknowledged), ITI-104 `422`, since
  FHIR R4 names no accepted status for an update. **One patient** applies what waits in its order
  in one transaction and keeps the patient before, sealed; **another patient** deletes it and
  keeps digests of the first given name, the birth date and those numbers where they differ, by
  any of which that person is refused;
  the undo takes either back, "one patient" only while the record is as the answer left it. Each
  carries the version and the last message the steward read. "One patient" keeps a death the record
  has, and tells when what waited was too old to write anything. A question says whether what waits
  reports a death, to the day, whether the national numbers of both are the same, and which kinds of
  change each message brings; one with a death is listed first (`holder_question.death`, cleared by
  the answer). An open one stays listed when its number is merged away. The Source ends a question by
  its own correction in two messages, which gives the record the first name of that person, or, when
  a death waits, puts every difference right, or by a removal. A death that is not applied then, as
  one of a whole patient over ITI-104, keeps the question open until it is sent again. A name for a
  patient without one is taken
  when the dates are at most 7 days apart, none was held, or the one held can be an estimate (a
  year, 1 January) of an adult. No specification governs this: our own design.
- **The lock order.** A transaction first takes an advisory lock on every
  identifier it will lock or match on (its record's own, the survivor of a
  duplicate, every `authoritative` identifier the version carries), keyed
  by the first eight bytes of the HMAC and taken in ascending key order;
  then the record rows; then an advisory lock on each person, keyed by the
  random tail of its `uuidv7` and taken in ascending order. Two feeds that
  carry one BSN therefore run one after the other, and the second sees the
  first's commit. A revision opens its transaction and takes these locks
  in one round trip, under the domains the server keeps, and the statement
  that locks its record checks that the store's domains are still those. A
  person found merged once its lock is held, domains that moved, or a
  deadlock the database breaks, retries the whole transaction, at most
  three times.
- **A feed** (ITI-104 add or revise, ITI-93 create or update, ITI-8): lock
  the `source_record` row by `(domain_id, identifier_hmac)` with `SELECT …
  FOR UPDATE`, or insert it; insert the version and the identifiers it
  carries (a revision of a removed identifier brings it back; a revision of
  a subsumed one is refused); run the deterministic match
  (section 5.1) over the authoritative identifiers the version carries; take
  an advisory lock on each person the match names, in `uuid` order, so two
  feeds that join the same persons never deadlock; open or move the link;
  compute the probabilistic candidates (section 5.2) from the blocking keys
  and insert the open ones; insert the `steward_action` row the system
  action produces; insert the BALP record into `audit_outbox`; commit. The
  record commits with the change or not at all, so a crash between them
  leaves neither (#742); a feed refused before it changed anything keeps
  the record of its refusal in a statement of its own. The ITI-93 message to each
  matching subscription is inserted into the `outbox` inside the
  transaction, so a committed change is never unannounced (section 6.3).
- **A Source's duplicate resolution** (ITI-104 with `replaced-by`,
  §2:3.104.4.2.3, or an ITI-93 merge, PMIR 1.6.0 §2:3.93.4.1.2.4): both
  records of the domain locked, the subsumed one inserted when the store
  lacks it and the survivor refused when the store lacks it or holds it
  removed or subsumed; the subsumed record takes the message's version; the
  survivor's record takes the identifiers it lacks, in a version of its own:
  those an ADT^A40 states beside the pair (ITI TF-2 §3.8.4.2.2.4), and then
  those of the subsumed record, whose references become the survivor's
  (§3.8.4.2.3), except a second one where a person has one (one of the
  subsumed record is held against every open record of the survivor's person),
  both of two such in one message, and any when a newer message stated the list; each has a
  row in `identifier_given` with the merges that gave it (`feed::gained`, our
  own design); the
  subsumed record gets `active = false`
  and `replaced_by`; when the two records sit in different persons, the
  persons are merged with `kind = source` (the Source's statement is the
  ground), recorded in `merge` and `merge_effect` as a steward merge would
  be; then the cross-referencing runs again over the survivor (§2:3.104.4.2.3:
  "shall reapply its internal cross-referencing logic"). The subsumed
  record's link closes: a PIX query of its identifier follows `replaced_by`
  to the survivor and answers the survivor's set, which never names the
  subsumed identifier.
- **A removal** (ITI-104 `DELETE`, the Remove Patient Option, PIXm 3.1.0
  §2:3.104.4.3.3): the record locked, `removed_at` set, its link closed, and
  the identifier is answered as not found from then on. The versions stay,
  because the audit trail must still say what was held and when.
- **A steward link, not-a-match or deferral** (section 5.3): lock the
  candidate; refuse `409` when it is no longer `open` or when either
  record's head states other demographics than the version the steward read
  (a revision that states the same demographics leaves an
  open candidate it scores the same as it is, and writes no steward action
  for it, #752); a link of two records that sit in two persons is a merge of the
  persons, the older surviving, and takes the merge path below, refused when
  the two hold different identifiers where a person has one (section 5.1); a
  link of
  two records already in one person settles the candidate; record the
  action with the steward's reason; commit. A `not-a-match` holds while
  both records' current versions state the demographics the decided
  versions stated: a feed that changes only what the scorer does not
  compare leaves the pair out of the queue. A waiting pair whose record changed
  is shown, scored and decided on the current versions, and the decision
  writes those versions, their score and their evidence to the candidate, so a
  change a feed left standing never keeps a pair from being decided. A link of
  a pair whose record was removed or subsumed is refused; the other two
  decisions stand open.
- **A merge** (section 5.3): lock the source records of both persons in id
  order, then take the advisory locks on both persons in `uuid` order;
  refuse `409` when either is no longer `active` or its version moved. A
  person's version is a digest of its id, its status and each open link with
  its record's head version and state, so no two persons share a version and
  every link opened or closed and every version fed changes it. A feed that
  revises a linked record locks the record and no person, so the record
  locks keep it from committing between the check and the merge's commit;
  a decision on a pair locks its two records first for the same reason. A
  deadlock the database breaks is answered `409` too, and so is a merge of two
  persons that hold different identifiers where a person has one (section 5.1).
  The merged person
  gets `status = merged` and `merged_into`; every open link of the merged
  person is closed and reopened on the survivor, each move a `merge_effect`
  row; the candidates between the two persons' records are closed as
  `linked`, those of a record its Source replaced among them, which is where the
  record that replaced it is (#1385), so a Source's merge closes the pair of its two
  records, and a pair with a third record waits until the third is one patient with
  the survivor; a PMIR merge message goes to the `outbox` (section 6.3); the
  action is recorded; commit.
- **An unmerge**: only the latest merge the survivor is in can be
  reverted, into it or of it into another person, so reverts unwind in
  order; a revert reactivates the merged person, gives each record of
  `merge_effect` a link to it again, marks the merge `reverted_at`, and
  records the action. The record a Source's merge subsumed becomes active,
  replaced by none, and takes its version from before the merge message as
  its next, because an ADT^A40 states the survivor in that message; the merge
  is taken off the identifiers it gave, and one that no other merge gave leaves
  the survivor's record, while one its Source has listed since stays. A Source's
  merge is kept also when it joined no two persons: its number then goes back
  to the person it was in all along, or, known from the merge message alone,
  is removed, so the next feed adds it as a new patient. A record its Source
  removed since is not given back. A record that joined the survivor since stays, and the preview
  names it. At its start the server completes an undo that left the number
  replaced. PMIR
  says unmerge "is not supported by this transaction" and a feed that
  attempts one is answered `405` "unless local policy allows unmerge"
  (PMIR 1.6.0 §2:3.93.4.1.3): the local policy is that a steward may
  unmerge through the console and a Source may not through the feed.

Reads take no lock. A PIX query (section 6.1) is one statement: the record
by `(domain, hmac)`, its open link's person, that person resolved through
`merged_into` to the active survivor, and the open links of the survivor
joined to their records and domains, with the target domains the query
names and the survivor's pseudonyms. The HMAC is keyed by the domain's id,
which the server keeps per system once read, since a domain's system never
changes and a domain is never deleted; the statement reads the domain row
by that id, so a retired domain is refused at once. Minting a pseudonym is
its own write. A PDQm search reads the served row and the search keys of
each person (`pix.person_served`, `pix.person_search_key`, #722): the
record the answer shows a person by, the master identity beside it, the strictest confidentiality of its
records (section 6.2), and each value a string or telecom parameter matches,
folded for the default match. `pix.serve` writes them,
called by a statement trigger on `pix.link`, `pix.source_record` and
`pix.identifier_domain` at the end of every statement that changes what a
person serves, in that statement's transaction, so a search reads an index
and never every person, and the copy is never out of step with what it
copies. Nothing a read returns is written back. A prefix criterion binds
each value's folded prefix in the statement, so the planner estimates how
many persons it finds and enters by the smaller criterion; an array of
values joined in the statement hid that, and a search by family name and
birth year read every person born that year (#1017).

## 5. Matching

No specification governs the matching: PIXm places it outside IHE (PIXm
3.1.0 §2:3.104.4.1.3) and PDQm requires only that a match carry a score and
a grade (PDQm 3.2.0 §2:3.119.4.2.2.4). Our own design, in three tiers, with
the human in the middle.

### 5.1 Deterministic, on identifiers

Two records are the same patient when their current versions carry the
same identifier in the same `authoritative` domain, with the value
normalised by its domain's rule, and state the same name and birth date: the
floor of section 5.2. A number alone joins nobody, in any domain, since one
number is typed for many patients for want of theirs, and no list of such
numbers is ever whole. A pair that shares a number below the floor, or that
states too little to tell, is a candidate with the `number_alone` conflict. One
record of a person that shares the number and reaches the floor is enough, so a
record that states a maiden and a married name joins both. A person a record is
in already stays whole, so a steward's link is asked once. A hard conflict in
demographics (a birth date that differs in year, an administrative gender
that differs where both are stated, or a multiple birth that contradicts) keeps
the two apart too. Two children of one birth who are not named yet can agree on
every field the scorer compares, so a birth order that differs, or a single birth
beside a multiple one, also holds the grade at `possible` whatever the score
(#1297, R4 `Patient.multipleBirth[x]`: "For disambiguation of multiple-birth
children"). A record that states no order may be of either child, so a child of a
multiple birth joins nobody without a steward until both sides state the same order;
such a pair is a candidate with the `birth_order_unsaid` conflict. It grades
`probable` at most, its score just below `link_at`, in ITI-119 too (#1305). Before
a link the order is compared over every record of both persons, and ITI-119 compares
the input's with every current record of a person (#1308): one record that states the
input's order settles it, and without one the person is graded as such a pair is.
**When the name tells.** The children of one birth who are named seldom share a first
given name; a stand-in such as "Baby girl" they do. So a birth or a sex that is not
read (below) holds a pair only where no name of the patient's own agrees: two records
of one family name, one first given name and one full birth date are of one child when
one of the two bears that name as its own. A record does when the name is the one it
leads with, its Source does not call it temporary (R4 `name-use` `temp`), and the
record began more than 180 days after the birth. The number is our own design: a birth
may be registered weeks later (within 42 days in England,
<https://www.gov.uk/register-birth>), and twins born early move to another hospital
late. A record that began
earlier may still show the stand-in, however often it was sent since, and no list of
such words is kept: FerroPIX knows none of any language. Two second given names of
which neither begins the other settle nothing, since twins may share a first name and
differ in the second. A name never outweighs what is known: not two orders that
differ, and not an order or "one of several" beside a record that does not state the
same order, whose twin that record may be about. The bit is kept
with the scoring features, so a feed reads nothing more for it. A record loaded long
after the birth is taken as named, which is the limit of the rule: its stand-in cannot be
told from a name.
**When nobody says a word of the birth** (#1370). Most hospitals never state a multiple
birth, and some send "no" for everybody, so two unnamed twins under one number say nothing
that parts them. Two records born on one day are therefore held, with the `unnamed`
conflict and at most `probable`, when the name they share is of neither the patient's own
as above, or when both began in the first 180 days and share none. One same order on both
releases them, and so does the own number of one record carried by the other: its Source
then says which patient it means, which another number both carry, such as the mother's,
does not. ITI-119 and the scorer know no own number and grade such a pair `probable`.
Nobody is joined by name while a record of the one may in this way be of another child than a
record of the other, or while a third patient under the number may be either of the two or
fits one of them alone (#1384). Every record of each patient counts, also one that no longer
carries the number, and so does what a steward or a hard conflict keeps apart, of children
under five years or without a name of their own. So a record that fits two children joins
neither, in whatever order and however often each is sent, unless it carries the own number
of one or states the same order. The own number says whose that one record is and nothing
of those beside it: a Source that sends another one in its place, or leaves the first out
for that of somebody else, takes its record out of the first person (`correct-number`), and
the two persons stay two. A record that others name by its own number stays, and the pair
waits, until what it states agrees with the other patient alone and it shares no number with
those that stay: then it leaves, and those that name it go along (#1489). What a steward or a
Source merged with a record that is still there keeps the record, and the pair waits. One order joins nobody while a record with that order shows two children,
as a girl and a boy. Under five years, two records that share the first given
name and differ in the second are held in the same way; ITI-119 and
`ferropix matching unconfirmed` do not compare second names. So are two that share only a
given name one Source calls `old` (R4 `name-use`) while another one leads: "Baby girl" beside
Emma may be her twin. That command lists them; ITI-119 does not hold them. A name that only an
earlier version of the record of a third child has counts the same when a name alone is about to
join a child (`src/feed/link/once.rs`, #1509). That child is found by any version that carried the number, also when its record was removed since (`src/feed/pair.rs`, `once_numbered`, #1521). A child who left the number while still called "Baby girl", or whose birth date was corrected, counts as another child when one Source had its record beside one of the child the late record would join, both under the number at one time, when a steward said "not a match", or when it stated a multiple birth itself (#1531). For this rule the versions are read then and for no other message, those of a record merged into it too. An open question on such a pair holds both records from every other join until a steward answers or an own number says whose the record is (`src/feed/link/mod.rs`, `Ranked::asked`).
Children who are loaded later all begin on that day, so for them the Source is asked: while
the child is under five years at the join, two persons that hold two numbers of one
domain, each one that the other does not hold, wait, with the `two_numbers` conflict. A third record that fits
both joins neither, unless it carries the number of one. From the fifth birthday a person
registered twice becomes one by an authoritative number as before. The ages are our own
design.
A birth order or a sex that is stated and not read is not the same as none
(#1350): a PID-24, PID-25 or PID-8 that does not read, a `multipleBirthInteger`
below 1, an element without a value unless its `data-absent-reason` says that the
Source knows none (`masked` and `as-text` say that there is a value). The version keeps such an element without its value, with the reason
`error` when FerroPIX could not read it, so ITI-78 shows it too, and the sender
is told by a warning. A sex or a multiple birth known before stays, but not a
single birth, which the new value may correct, nor an order beside a PID-25 that is not
read: the patient is then one of several, since the order of the wrong child would join
the two. A PID-25 of 1 beside a PID-24 of no is read as no multiple birth, since some
Sources send 1 for every child (#1370). Where no name tells, such a birth joins no other without a steward, with the
`birth_order_unsaid` conflict, and such a sex no record that states one, with the
`gender_unread` conflict. The operator API counts such records by domain.
Both grade `probable` at most. `ferropix matching
unconfirmed` lists, each with its reasons, the persons a number joined whose records do
not all agree, which a release up to v0.0.70 could make, those a record with such a birth
or sex is in, a name alone telling or not, and those the two rules above would hold; an
upgrade changes none of them. The rule of a BSN system drops
spaces, dots and dashes and restores the leading zero of an eight-digit
number; every other domain trims the value and keeps its case, as FHIR R4
compares an `Identifier.value`. No rule judges a number: any value that is
not empty is taken as its Source's statement, and an empty one refuses the
feed.
A number more than five persons hold, where the children under five years of one birth date
and one family name count once, says nothing about who a record is about. Each
number is counted by itself. Such a number joins nobody, queues no pair and contradicts
no other number, in the tiers, in ITI-119 and in a steward's link. The feed that finds the
sixth holder writes the number down (`pix.shared_number`), a server keeps those numbers
with the domains it keeps, and the outbox's hourly pass takes one out once at most five
hold it. Five is one constant with no setting: Sources that state one patient in
several ways make a few persons of a number until a steward links them, and more
than that no longer explains it. A steward sees the number once, with its
holders.
An identifier of an `authoritative` domain its Source says is retired, its
`use` `old` (FHIR R4 `identifier-use`: "no longer considered valid") or its
`period` ended (CX-8 of a v2 PID-3), is not among those a version carries: it
links to nobody, conflicts with nothing and is answered to nobody. Neither is
one whose period has not begun (CX-7): it waits apart (`identifier_ahead`).
A period that ends later is kept with the identifier (`identifier_period`). The
answers compare its end with the clock, and read one that has begun where it waits
(`store/xref.rs`, one probe of an index of the waiting ones), so both hold at their first
moment however many change with them. The outbox's sender then takes the identifier out,
or adds the one that begins, a transaction a record and at most 128 records between
deliveries, in a version with
the receipt time of the one before, so the record a person shows stays the same.
Nobody is joined by the clock: the next message is matched on a number that began.
A date is a day in the `time_zone` of the number's domain, else at the offset MSH-7
names, the default of its message (HL7 v2.5.1 §2.15.9.7). The domain leads, because an
offset is that of the moment of sending and the clocks may change before the date. FHIR
R4 gives a date no zone, so without either nobody can say for 26 hours whether the day
has begun or is over. In that time a number goes on finding its holder, the old one until
the day has ended everywhere and the new one from where it begins first. When another
person is known under it by then, both hold it: ITI-83 answers `409`, ITI-78 both, and
no person is picked. That `409` has the code `transient` and a `Retry-After` with the moment the day is
over everywhere, which ITI-9 names in ERR-8 (#1480): one person alone keeps the number, with a stated start no earlier
than the others may have lost it and no end before that moment, each other one may have lost it
already, and no other period of it begins before. Every other `409` stays `multiple-matches`. A holder who left without a next one known is found those hours too
long; a domain with a time zone has no such hours. The zones are those of the IANA
database the binary holds, so every host reads a name alike. At the offset of a message
a day begins an hour early and ends an hour late, for a change of the clocks. A change of
the setting counts for the messages after it, and its answer says how many numbers keep the
moment they had. One source's end does not
overrule another source that states the number without one. The links stand.

The identifier a record is fed under ends the same way in an `authoritative` domain
(`own_period`, `own_from_at`, `own_doubt_at`, `own_over_at`): the record, its links and the person
stay, found by their other identifiers and by name, and ITI-78 shows the identifier with
its `period` and `use` `old`. In a `local` domain it is the key of the system's own
record, and its end changes nothing; a message about another patient
waits for a steward there (section 4.3, #1428). The next patient fed under an authoritative one gets a record of their
own: the one before passes the identifier on (`former`) and keeps its versions and its
person. Whose record a message means is asked when the identifier may be over, when it had
another holder (`reissued` is true) or was removed once (it is false), and when the message
states a period that is not now
(`src/feed/whose/`), and when its last day was taken back once it was over by a message not known to
be the later one (`lifted`, #1437). One that agrees with nobody waits for a steward in that last
case (`src/feed/waiting/`), unless it agrees with an earlier version of the patient held. A record that was removed passes its identifier on in the same way to
a patient who does not agree with it, and is brought back only by one who does. An end stands
until a message states another period, since a repeat of an old message states none. An ITI-8
message whose EVN-2 is before that of the one that stated the period held (`own_stated_at`)
states none either (`src/feed/order.rs`). With no period held, one with a time counts. Without both
times the message that arrives last counts, and its Source is told when it takes an end away or replaces it by another one; one
that comes after a newer message which stated no period changes nothing, and is told so. A period that ended before the first day held changes
nothing whatever its time, and is told. A message that states only a period still to begin leaves the
end held: that period waits beside the record (`identifier_ahead`) and becomes the one held on its
first day (#1439), also when it ends before that one (`alone`). Between the two nobody has the
identifier, and it passes to nobody. The period waits on beside a record that is merged or removed, and
a merged one names its survivor by it. An identifier a record only carries is kept until its
end in the same way (#1513). Whose record a message means:

1. It states the period that is held of a patient, alone or beside the new one: that patient,
   unless it agrees with another holder and not with them, since one insurer gives all its
   patients one period. For the present holder a period without a first day counts only when
   nobody else had the identifier, it was never removed and no other period of now stands beside
   it: a whole insurer can state one last day, but a next holder gets no number whose last day is
   over, and the expiry date of a card is sent on after it. When it states the period of the
   present holder and that of a former one, it is refused, unless it agrees with the former one
   alone and the period does not tell the present one. When it does not agree with the present holder, every stored version
   of the former ones is compared with it too: two patients can begin on one day.
2. Its name and birth date agree with the present holder's on what a shared number asks
   before it joins two records: the present holder. Only what the message itself states counts.
   One without a given name or a full birth date cannot agree. When applying it changes nothing of
   the patient held, no stored version of a former holder can be of the same patient, no question
   waits and the identifier cannot be over, it is taken as known and stores nothing: what it states
   beside that is told (`src/feed/known.rs`, #1417). Of a removed record it is a version when it
   states all that is held and nothing else, unless it is of a child under five: two of one birth
   can have no name.
3. The identifier may be over: a new patient. The two are always a pair for a steward, with
   the `number_passed_on` conflict, and the Source is warned.
4. The present holder has it still, and it had others, was removed once or the period is not
   now: the message is refused. A period of now that is not the one held proves nothing: a
   former holder stated one too before theirs ended, and it can be a third patient's. When the
   message contradicts nothing held of the present holder, and states no period or one of now, it
   waits for a steward instead (`Unclear::Past`, `holder_question.whose`, #1515), and so does an
   unchanged one with a death or a day of the identifier that is not held. Later messages that fit
   either patient wait with it. "One patient" applies what waits. "Another patient" passes the
   identifier on to a new record, on which it is applied, and moves each other open question to that
   record; "neither" deletes what waits and leaves the identifier. Neither of these two is undone. An
   unchanged message after an answer is known and asks nothing. While the question is open it waits too,
   and takes away no given name, day of birth or first day that waits. No message settles such a
   question, and it stays when the identifier passes on.
   In each question a death that waits is ended by the answer alone: a message that says nothing of it
   does not replace it, and is applied with it. One that says that the patient lives can be about the
   other of two patients, so it waits beside the death, and their source settles neither. Of the two
   the newest holds once a steward answers, by the time of the event, and the page says which (#1527).

Whatever pointed to the holder, present or former, a message is refused when the birth dates
differ in what both state and no given name is the same. The statement that writes the version reads the
features of the head before it for that when the demographics changed, so it costs no further
statement. An older message is compared as it was sent, not as newer ones complete it.
The features hold neither the month of a date without its day nor the use of a name. So the
head before is read in one statement more when that month can tell, when the given name changed
or when the message states a name of the use `temp` or `anonymous`, which is no given name
(`src/matching/placeholder.rs`). Whoever gets a name of their own after one of these can be the
same patient when both birth dates are stated to the day and lie within 7 days
(`CORRECTED_DAYS`, our own design: a mistyped day or a birth around midnight), and is another
one whenever the two state different sexes, since twins are born on one day. Any
other is compared by the names as they are, and the change of the name is always told.
One change alone is a correction, and the sex is not weighed. A next holder who
shares either is still written over the one before. So in every domain a revision that
changes the first given name or the birth year, or the birth date together with the family
name, is stored with a warning to its Source, and
its audit record names the field in `outcomeDesc` (`features::changed`): the PMIR Feed audit
profile closes its entities.

Otherwise no record is written over when it cannot be told whose it is. A merge into or out of such
an identifier needs two patients who agree, and a removal of one that had another holder, or of
which a data steward is asked whose it is, is refused.
The record joins the person that survives the others its identifiers name,
and every other is merged into it with `kind = deterministic`. A master
identity survives any other person; between two of one kind the one created
first survives, the smaller id breaking only a tie, so no rule reads the id's
format (D36). Matching never merges two master identities: a master record
keeps its own person, and two master persons one identifier names are held
apart as a candidate with the `master_identities` conflict, since only
their Source's own ITI-93 merge joins them (D36). A hard conflict turns
the deterministic link into a candidate for review, its evidence carrying
the conflicts (`conflicts`, which the console draws first), graded at
least `possible`. A `local` domain never links
deterministically across domains: two hospitals that both number a patient
`12345` say nothing. The feed's own `replaced-by` is deterministic by
definition (section 4.3).

**What a steward keeps apart.** A steward takes persons apart by undoing a merge,
by calling a pair two patients and by taking one record out of a person
(`POST /operator/persons/{id}/separate`), which gives it a person of its own when
no merge put it there. Neither tier joins such a pair again, whatever it shares
and scores, also after either person was merged into a third, and after a Source
merged a record the decision names, which then holds for the record that replaced
it; it is a candidate
with the `kept_apart` conflict, unless a not-a-match stands on it. A steward's link
and a Source's own merge still join them. The decisions are read only when a
message would join two persons, so a feed that joins nobody spends no statement
on it. A master identity's own record and a person's only one stay. No
specification governs this: our own design (PIXm 3.1.0 §2:3.104.4.1.3, PMIR 1.6.0
§2:3.93.4.1.3).

**Two identifiers where a person has one.** Two persons that hold different
current values in one `authoritative` domain whose identifier type gives a
person one (`NI`, `SS`, `JHN` and `HI`; a passport, a card, an insurance, a
facility or a region may give a person several) are two patients until a
Source corrects a value, and nothing outweighs that. The conflict is one of
persons: every current record of both counts, not the two that were compared,
since the merge would give one person both values. So the deterministic tier
merges only persons that do not contradict the version, the person it is in or
one joined before them, and records the rest as candidates with the
`authoritative_identifier` conflict; the scorer links no such pair alone,
whatever it scores; and a steward's link and merge of two such persons is
refused with `409` `identifier-conflict` and writes nothing, while a
not-a-match and a deferral stand open. The values are compared by their HMAC
in the store, never by what a mask shows. The merge reads what each person
holds in the statement that checks the persons once they are locked, so a feed
spends no statement on it. A Source's own `replaced-by` and ITI-93 merge still
join, since the Source's statement is their ground (PIXm 3.1.0
§2:3.104.4.2.3, PMIR 1.6.0 §2:3.93.4.1.3). No specification governs the
conflict: our own design.

### 5.2 Probabilistic, on demographics, with explainable scores

The scorer is Fellegi-Sunter: for each compared field, an agreement weight
`log2(m / u)` and a disagreement weight `log2((1 - m) / (1 - u))`, where
`m` is the probability that the field agrees for a true pair and `u` the
probability that it agrees for a random pair. The configured defaults are
conservative and `[matching.fields]` overrides each; the `u` values can be
estimated from the store with `ferropix matching estimate`, which reads
field frequencies and nothing else. The comparators:

| Field | Comparator | Partial credit |
|---|---|---|
| family name | Jaro-Winkler over the normalised name | agreement above 0.92 counts whole, 0.85 to 0.92 counts half |
| given names | Jaro-Winkler over the first given name, and whether any given name matches | initials agree: half |
| birth date | exact | day and month transposed, or one digit off: half |
| administrative gender | exact | absent on either side: no weight |
| postal code | exact, then the prefix | the first four characters agree: half |
| address line, city | token overlap | |
| telephone, email | exact after normalisation | |
| mother's maiden name | Jaro-Winkler | |
| an identifier in a `local` domain shared by both records' domains | exact | a shared local identifier is evidence, never proof |

A partial agreement adds half the agreement weight and a field absent on
either side adds nothing; where a field holds several values (names,
addresses, telecom) the best pair counts, so every comparator is symmetric.
Names and addresses are compared folded (accents removed, lowercased,
punctuation a space), a telephone number on its last nine digits. The
defaults are `m` 0.95 and `u` 0.01 for the family name, 0.90 and 0.02 for
the given names, 0.97 and 0.003 for the birth date, 0.98 and 0.5 for the
gender, 0.85 and 0.001 for the postal code, 0.80 and 0.001 for the address,
0.60 and 0.0001 for telephone and email, 0.90 and 0.01 for the mother's
maiden name, and 0.50 and 0.00001 for a shared local identifier; the book's
Matching page lists them with their weights, and the scorer's corpus test
reads them from there.

The total is the sum of the weights in bits, mapped to `[0, 1]` by the
logistic `1 / (1 + 2^(10 - total))`: a total of 10 bits scores 0.5, the
point where the evidence outweighs prior odds of one in 1,024 that two
blocked records are one patient. The midpoint is fixed, never derived from
a deployment's thresholds or weights, so `search.score` is comparable across
deployments. The grade follows the thresholds:

| Grade | When | Used for |
|---|---|---|
| `certain` | score at or above `link_at` (default 0.95) | ITI-119 `onlyCertainMatches`; an automatic link when `auto_link = true`, above the floor and with no hard conflict |
| `probable` | at or above `review_at` (default 0.80) | a candidate in the review queue |
| `possible` | at or above `possible_at` (default 0.60) | a candidate in the review queue, below the probable ones |
| `certainly-not` | below | not queued; answered by ITI-119 only without `onlyCertainMatches` and within `count` |

**Blocking.** A pair is scored only when it shares a blocking key: the
phonetic key, `(postal code, birth date)`, or an identifier value shared
across domains. The phonetic key's block is the birth year and American
Soundex over the last word of the folded family name, so a Dutch prefix
(`van`, `de`, `van der`) does not decide the block. Two records share the
phonetic key when they share its block and agree on the birth month or on
the initial of the first given name; a record that lacks its month or a
given name shares it with its whole block, so a part a record does not
state never parts it from one that does (#1021). The month or the initial
cuts what a revision reads and scores about threefold: on the 1M-person
capacity store a random record's block held 287 other records under the
whole block and 93 under the narrowed key, and 291 shared buffers became
104. The phonetic index keeps an absent month as `0` and an absent
initial as `''`, so the narrowed reads of the feed and of ITI-119 ask for
the month or its absence in one array probe and for the initial or its
absence in another. The planner joins the two bitmaps and fetches only the
rows they return (#1021, #1115). The cost is recall on one kind of true
pair. Over the testkit's labelled pairs (`ferropix_testkit::duplicates`, held by
`tests/it/blocking_recall.rs`), each kind of variation keeps the recall the
whole block gave it: 100% for a copy, a doubled, changed or dropped letter
in the family name, a given name written as its initial, another or no
given name, a mistyped day or month, a swapped day and month, a date to the
year, a move, a move with another given name and a move with a mistyped
month, and 0% for a mistyped year, which the whole block lost too. The one
kind it gives up, from 100% to 0%, is a mistyped month together with
another given name of another initial, with no shared identifier and the
postal key missing it; the postal key needs the full date, so it never
rescues a date error. The keys live
on the head: `record_block` holds one row per record with the keys of its
head version, written by the statement that moves `head_version` (the
insert of a new record, the update of a revision), so a head never names a
version whose keys differ and the version rows keep no copy. The keys sit
beside the record row, which every lookup reads, so that row stays narrow.
A blocking read probes the key's index and reads each record it finds
through its own keys, so it touches only the current records that carry
the key, whatever their history, and a feed scores tens of pairs and not
the table (#724). The same row holds the head's scoring features, the
normalised fields the scorer compares without the local identifiers (a
domain's kind can change, so those are read from the identifiers the
version carries), with the version of the layout and the normalisation
they were written under. They are kept in a packed binary layout that
reads in one pass, each list a count and its items and each text a length
and its bytes, since a revision reads about 300 of them (#1078). A
candidate is scored from them, so no candidate's demographics are read or
parsed (#747). The server writes them,
since the normalisation is its own: after the migrations it refills every
head of another version, keys included, a thousand at a time under each
record's feed lock, and a read that meets a stale head refuses instead of
scoring it. The row also keeps what the feed's read filters by: the head
version, whether the record is active and removed, the person its open
link names, and the HMACs of every identifier the head carries, of which
the feed compares those of the domains it reads as `local`. Every writer
of a head, a link, the active flag or the removal writes the row in the
statement it already runs, so a feed's blocking read takes a record's row
alone and no longer its record, its link or its identifiers: a revision
over a block of 309 records reads 288 shared buffers where it read 1,987
(#1021). The head version stays on the record alone, which every revision
writes anyway, so a revision that changes nothing the row holds leaves it
unwritten. An ITI-119 match reads its blocked records the same way: the
row also keeps the record's identifier domain, written with the record,
so the match checks the domain's retirement on the small
`identifier_domain` table and reads no record or link either (#1017). The
candidates statement reads the head version of the other
record of each pair it writes, and writes the pair only while that
record's row is the row version the blocking read scored (its `xmin`): a
revision of the other record that commits in between scored the pair
itself.

**Evidence.** Every score is kept with its evidence: one entry per field
with the comparator, the two values as compared (every value masked to its
last three characters and at most half its length, section 12.5), the
agreement, the comparator's reading, and the weight it added, plus the
blocking key that produced the pair. The console draws
the breakdown from that, and the ITI-119 answer carries the score and the
grade and nothing of the evidence. The store keeps it in a versioned binary
layout of its own (`store::evidence`, #752), its first byte the layout's
version, each name a code and each masked value as the count of the bullets
it opens with and the characters it shows: about 205 bytes a candidate
where the JSON took 1,800. The migrations moved the evidence stored as JSON
into it: one makes room, the server packs every row a thousand at a time,
and the next drops the JSON, so the set ends with every row in the layout.

**Automatic linking is off by default.** `[matching] auto_link = false`
means a `certain` pair is still a candidate at the top of the queue: a
deployment decides, with its own data, when the scorer has earned the
right to link alone. With `auto_link = true` a `certain` pair that has no hard
conflict (section 5.1) and reaches the floor merges the
two persons, the younger into the older, with `kind = probabilistic`, and
each moved record's link is of kind `probabilistic` and keeps the score
and the evidence; the merge is an `auto-link` system action. The
floor is what two records have to state alike before a score may link them:
the same family name and the same first given name in one name of each, the
same full birth date, and no two different genders. The values have to be
equal once folded, where the scorer also counts a similar given name, an equal
second one and a birth date one digit off. The floor is no weight: a pair below
it keeps its score and its grade and waits for a steward. Without it the
weights alone make a family name and a birth date `certain` (14.91 bits, where
14.25 suffice), and two children of one birth and one sex at one address with one telephone (about 44). The
deterministic tier needs the same floor and no setting: the Source stated the
number, and the name and the birth date say that it is this patient's. A feed refreshes the open candidate of a pair it
scores again with the new versions, score and evidence, and leaves a
deferred one as the steward left it. An open candidate whose records no longer
grade or share a blocking key stays in the queue too: only a steward takes a
pair out. Reading a pair whose record changed scores it on the current versions
and says that it changed, at least `possible`, so the feed spends nothing on
either case. Whether an open or deferred candidate
already holds what a pair scores to is read from the open pair index
alone, which carries the status, the score, the grade and a 32-bit hash of
the evidence the candidate keeps beside it, so the question reads no
candidate's heap page (#1021).

### 5.3 Human review

A candidate waits in the queue until a steward decides: **link** (the
records are one patient; a merge when they sit in two persons), **not a
match** (remembered, so the pair is not queued again until either record
changes), or **defer** (with a date and a note, back in the queue on the
date). Every decision carries the steward, the time and a reason, and is one
`steward_action` row and one BALP record. A decision never deletes
anything: a link closes and opens links, a merge is reversible, and a
not-a-match is a row. The queue's order is grade, then score, then age, so
the most likely duplicates with the oldest wait come first. The console is
the only client of the decisions, through the operator API (section 12).

## 6. The FHIR face

Mounted under `{base}/fhir`, FHIR R4 JSON and XML (every IHE transaction
requires both on the server side: PDQm 3.2.0 §2:3.78.4.1.2.4, PIXm 3.1.0
§2:3.104.4.1.2, PMIR 1.6.0 §2:3.93.4.1.2). `GET {base}/fhir/metadata` serves
the `CapabilityStatement` built from the three vendored actor statements,
with `conditionalUpdate` and, when `[pixm] remove_patient` is on,
`conditionalDelete` declared on `Patient` (PIXm 3.1.0 §2:3.104.4.1.3,
§2:3.104.4.3.3), the `$ihe-pix` and `$match` operations, and a
`supportedProfile` for the PIXm and PDQm Patient profiles. With `[pmir]` on it
declares the ITI-93 message as `sender` and `receiver` and, beside `[pixm]`
and `[pdqm]`, instantiates the PMIR Patient Identity Registry statement
(PMIR 1.6.0 §2:3.93). Every refusal is
an `OperationOutcome` with the issue the profile prescribes. Each `422` of ITI-104 has a
code of its own in `issue.details`, which ERR-5 of an ITI-8 acknowledgment repeats, and the
`CapabilityStatement` states in an extension that a message about another person is never
written over the patient who has the number (section 4.3). No specification governs either:
our own design (#1453). The site serves both definitions (`feed-refusal`, `number-holder-kept`).

**The Patient resource FerroPIX serves is the person.** `Patient/{id}` is
the person's `uuid`; its `identifier[]` is the person's id in the Master
Patient Identification Domain (`public_base_url`, PMIR 1.6.0
§2:3.93.4.1.3), then every identifier a PIX query answers for the person
(section 6.1), each with its domain's `system`; its demographics are the
current version of one open link's record, an `authoritative` domain's
first, then the most recently received (decision D21), with the links and
the general practitioner of the master identity beside it (D42) and a death any
record of the person states (D43); a merged person
reads `active = false` with a `link` of type `replaced-by` to its active
survivor and no demographics, since its records moved to the survivor
(FHIR R4 Patient, "Patient records that have been merged"; PMIR 1.6.0
§2:3.93.4.1.3). This one choice makes `targetId` of ITI-83, the entries of
ITI-78 and ITI-119, and the Patient Master Identity of PMIR the same
resource. No specification fixes what a Manager's `Patient` is (PIXm
3.1.0 §2:3.104.4.1.3: "not required to maintain a Patient resource"): our
own design.

### 6.1 PIXm

**ITI-83, by `GET` and by `POST`.** `GET {base}/fhir/Patient/$ihe-pix?sourceIdentifier=…{&targetSystem=…}`
is the form PIXm prescribes (PIXm 3.1.0 §2:3.83.4.1.2), and `POST
{base}/fhir/Patient/$ihe-pix` with a `Parameters` body carrying the same
`sourceIdentifier` and `targetSystem` parameters is the form FHIR R4 gives
every operation (FHIR R4 Operations, "Executing an Operation": an operation
is invoked by `POST` of a `Parameters` resource). The two answer identically,
tested over both forms (#52). FerroHEALTH consumers use `POST`
(`ihe_iti::pixm::Invocation::Post`), so a BSN never appears in a URL, a
browser history, a proxy log or a trace; the request log records the
matched route and never a query string (section 9).

`sourceIdentifier` is exactly one `system|value` token (§2:3.83.4.1.2.1);
`targetSystem` repeats (§2:3.83.4.1.2.2) and the answer holds, for each
requested domain the server knows a value in, one `targetIdentifier`, and
with no `targetSystem` every identifier of the person except the one asked
(§2:3.83.4.2.2.1: "shall not be included in the returned Response"), plus one
`targetId` naming `Patient/{person id}`. The answers:

| Case | Status | `OperationOutcome` issue | Section |
|---|---|---|---|
| found | `200`, `Parameters` | | PIXm 3.1.0 §2:3.83.4.2.2.1 |
| the domain is known, the identifier is not, or was removed | `404` | `error`, `not-found`, "sourceIdentifier Patient Identifier not found" | §2:3.83.4.2.2.2, §2:3.104.4.3.3 |
| the source domain is unknown or retired | `400` | `error`, `code-invalid`, "sourceIdentifier Assigning Authority not found" | §2:3.83.4.2.2.3 |
| a target domain is unknown or retired | `403` | `error`, `code-invalid`, "targetSystem not found" | §2:3.83.4.2.2.4 |
| the identifier's record is subsumed, or its person merged | `200`, the survivor's identifiers | | §2:3.83.4.2.2.5 leaves the choice to policy; FerroPIX follows §2:3.104.4.2.3, which replaces the subsumed identifier's references with the survivor's, so the consumer gets the answer the cross-reference now holds |
| the caller's token lacks the read scope | `401` or `403` | `security` | section 9 |
| the identifier has no record of its own and the records that carry it are in two persons | `409` | `error`, `multiple-matches` | no specification governs this: our own design (#167), so two persons' identifiers are never mixed |
| the same, while the number is being handed on and its last day is not over everywhere | `409`, `Retry-After` with the moment it is | `error`, `transient` | no specification governs this: our own design (#1480); `Retry-After` is RFC 9110 §10.2.3 |

An identifier in an `authoritative` domain that no Source feeds, such as the
BSN on a hospital's `Patient`, is found through the current versions that
carry it and answered among the person's identifiers, when no record of its
own exists (#167; our own design). The one status table of the face, with
every row above and the ITI-104 ones below, is `ferropix_server::fhir::status`.

**ITI-104.** `PUT {base}/fhir/Patient?identifier=system|value` with a
`Patient` body (PIXm 3.1.0 §2:3.104.4.1.2, FHIR R4 conditional update): no
match creates the record (`201`), one match revises it (`200`), and the
Manager answers `412` when the condition matches more than one, which the
store's uniqueness makes impossible. The body must carry the domain's
identifier (§2:3.104.4.1.2) and is accepted up to the PDQm Patient profile
(§2:3.104.4.1.2.1). A body whose `link` carries `replaced-by` is the Resolve
Duplicate message (§2:3.104.4.2.2), applied as section 4.3 says. `DELETE
{base}/fhir/Patient?identifier=…` is the Remove Patient message, served
only with `[pixm] remove_patient = true` (§1:41.2.1, §2:3.104.4.3). The
caller must be the domain's one Source: a token whose client id is not the
domain's `source_client_id` is refused `403` with a `forbidden` issue
(§2:3.104.5: "should check that the Patient Identity Source is only making
changes to Patient Identifier Domain for which it is authorized"). The new
cross-reference is visible to PIX queries at the commit (§2:3.104.4.1.3). A refused feed answers `400` for
a message ITI-104 does not admit (as `ihe-iti` reads it) and for an unknown or
retired domain (`code-invalid`, after §2:3.83.4.2.2.3), and `422`
`business-rule` for a value its domain's rule refuses, a revision of a
subsumed identifier, or a survivor that names no active record, and
`code-invalid` for a `gender` that is none (FHIR R4 http.html
§3.1.0.4.2); a success answers an `OperationOutcome` with one
`information` issue and a `Location` naming the person, and one of severity
`warning` for each identifier that does not find the patient and each `link` to
what is no record of the person, its place as the `expression` and never its value
(`feed::untaken`, #1325; `fhir::left_out`, #1331); and a removal of an
identifier the store does not hold answers `200` (§3.1.0.7). These choices
are our own design where PIXm points at FHIR R4 for the response
(§2:3.104.4.1.4).

### 6.2 PDQm

**ITI-78.** `GET {base}/fhir/Patient?…` and `POST {base}/fhir/Patient/_search`
(the Supplier shall support both, PDQm 3.2.0 §2:3.78.4.1.2) with the
parameters of §2:3.78.4.1.2.1 (`_id`, `active`, `family`, `given`,
`identifier`, `telecom`, `birthdate`, `address` and its parts, `gender`,
`mothersMaidenName`), AND and OR between values, the `:exact` modifier on
every string parameter (§2:3.78.4.1.2.2), the two required combinations
(§2:3.78.4.1.2.1.1), the domain filter `identifier=system|` which keeps only
the identifiers of the named domains in the answer (§2:3.78.4.1.2.3), and
`_count` with `Bundle.link` paging. A parameter the Supplier does not
support is dropped and the `self` link says what was respected
(§2:3.78.4.1.2.1.1). A string search is a case- and accent-insensitive
prefix match (FHIR R4 Search, string). The six cases of §2:3.78.4.1.3 map
to: `200` with the `total`; `200` with identifiers filtered; `200` with
`total` 0; `404` with a `warning` `not-found` issue "targetSystem not found"
for an unknown domain (the preferred response of case 4); `406` for a
`_format` the server cannot produce; and, for a merged person, the
`[pdqm] deprecated` policy: `inactive` (the person with `active = false`
and its `replaced-by` link, the survivor included in the Bundle as an
`include` entry) by default, or `omit`. `GET {base}/fhir/Patient/{id}` is
the retrieve (§2:3.78.4.3): a merged person answers `200` with
`active = false` under `inactive` and `404` under `omit` (case 3), and a
format the server cannot write `400` (§2:3.78.4.4.2).

The search is one statement over the persons and the demographics each
`Patient` shows, read in one read-only snapshot with the page's Patients.
A string parameter compares both sides folded by PostgreSQL's `unaccent`,
installed into `pix` as `btree_gist` is, and lowercased; an `identifier`
is found by the HMAC of its normalised value, in the records' own
identifiers and in the authoritative identifiers they carry with no record
of their own, as a PIX query finds it, so no sealed value is opened to
search; a `birthdate` compares the ranges of days the value and the stored
date cover. A merged person holds no records, so only `_id` and `active`
find it. A page holds `_count` persons, 20 by default and at most 100, in
id order after the cursor the `next` link names, so a person created or
merged while a client pages moves no other person (decision D22). The
domain filter recognises every unretired domain the store holds and the
Master Patient Identification Domain. `_lastUpdated`, which the vendored
Supplier statement lists and §2:3.78.4.1.2.1 does not, is not read: the
person has no version of its own to date.

**ITI-119.** `POST {base}/fhir/Patient/$match` with the PDQm Match input
`Parameters` (`resource`, `onlyCertainMatches`, `count`), or a bare `Patient`
body when neither parameter is used (PDQm 3.2.0 §2:3.119.4.1.2). The answer
is the PDQm Match Output Bundle: one entry per person found, ordered from
most to least likely, each with `search.score` in `[0, 1]` and the
`match-grade` extension (§2:3.119.4.1.3, §2:3.119.4.2.2.4), computed by the
scorer of section 5.2 against the input as if it were a record: the
records sharing one of the configured blocking keys with the input are
scored, the input's `local` identifiers compared by their HMAC, and each
person takes the best score of its records; a person graded
`certainly-not` is no match and is left out (decision D23). A person that holds
another identifier than the input where a person has one (section 5.1), in any
of its current records, scores and grades at most `possible`: FHIR R4
`match-grade` has a consumer take a `certain` record as a full match with nobody
looking, and asks for a review of a `possible` one, and leaving the person out
would hide a number typed wrong. An input that forms no blocking key is refused
with `400` and code `required`, since an empty set would say that no person
matches where nobody was looked for (case 9; the FHIR R4 `$match` operation
names insufficient properties as such a refusal). The operator's search is
refused the same way with `too-few-fields`, and XCPD gives the match the
identifiers of its query. With
`onlyCertainMatches = true` only `certain` entries are returned, and when the
certain entries are more than one and not one person, the Bundle is empty
(case 5). `count` cuts the ordered list. A merged person holds no records,
so the match finds its survivor, the second option of case 8 under either
`[pdqm] deprecated` policy. An input stating fewer than three of the
scorer's fields rides with an `OperationOutcome` entry of severity
`warning` and code `incomplete` (case 10).

Every search, read and match, answered or refused, writes the PDQm
Supplier BALP record with its raw request, one per person in the answer
or one naming no patient, before the answer is sent; a record that cannot
be stored withholds the answer with `503` (decision D24).

**Security labels** (#1341, #1356). FHIR R4 has a server preserve the labels of a write
(`Resource.meta.security`, resource.html, "Updates to Tags, Profiles, and Security
Labels"). FerroPIX departs from that for every label but one. The IHE profiles say
nothing of them, so what follows is our own design:

- **One kind is kept,** the code of HL7 v3 Confidentiality (`U`, `L`, `M`, `N`, `R`,
  `V`), of which a resource has at most one (security-labels.html). A sensitivity such
  as `PSY` or `HIV` of v3 ActCode, or a handling caveat, would go to every reader of
  the patient and give away what it is to protect (GDPR Art. 5(1)(c), 9 and 25(2)).
  It is not stored, and its Source gets a `warning` with its place and without the label.
- **The strictest is served.** A person carries the strictest code of the records it is
  served from in ITI-78, ITI-119 and the ITI-93 messages, and none when no record has
  one. A code goes with its record when that is removed or its domain retired.
- **A Source lowers or raises its own.** A message that states a code replaces its
  record's; one that states none, or a label of another kind alone, leaves it.
- **A Source's merge keeps the strictest.** The survivor takes the code of the replaced
  record beside its own until its Source states one again, whichever face the merge came
  by. An undo takes back what its merge gave. A milder code in the message of the merge
  lowers nothing.
- **A code decides nothing.** Who reads a patient is the scope's and the Source rule's
  alone (section 9). HL7 v2, XCPD, ITI-83 and the operator API carry none, and a merged
  or removed person is told of without demographics and without a label.

### 6.3 PMIR

**ITI-93, received.** `POST {base}/fhir` with a PMIR message Bundle: a
`MessageHeader` as `entry[0]` and a history Bundle as `entry[1]` (PMIR 1.6.0
§2:3.93.4.1.2.2, §2:3.93.4.1.2.3). Only the Source of the master domain
sends it: the guard admits the client the master domain's
`source_client_id` names and answers any other `403` with a `forbidden`
issue, every client when no master domain is seeded. The Registry creates,
updates and deletes persons in the Master Patient Identification Domain,
which is `public_base_url` (§2:3.93.4.1.3), and merges when an
entry carries `replaced-by` (§2:3.93.4.1.2.4): the deprecated person gets
`active = false` and the `replaced-by` link, as section 4.3's merge path
does. Each change applies in history order in its own transaction (D37):

- a **create** carries a UUID `Patient.id` that becomes the person's id,
  with a master record of that value; a create of a held identity applies
  as an update (D36);
- an **update** revises the master record the id names;
- a **merge** is the Source's duplicate resolution of section 4.3 in the
  master domain, the deprecated id subsumed by the one `replaced-by` names;
- a **delete** removes the master record, as a removal does.

A change is refused in the response (D35): an id that is no UUID with
`invalid` and `400`, an update, merge or delete of an identity the store
does not hold with `not-found` and `404`, and an update or create of a
merged identity, which is an attempt to unmerge, with `not-supported` and
`405` (§2:3.93.4.1.3). A store failure ends the message with `503`. The
response is a message Bundle with one `MessageHeader` carrying the outcome
(§2:3.93.4.2.2), where each identifier that does not find its patient and each `link` to what is no
record of the person is an issue of severity `warning`, as in the answer to ITI-104 (section 6.1), and each message writes one record on the PMIR Feed audit
profile (§2:3.93.5.1).

**ITI-93, sent.** Every committed change to a person is an ITI-93 message to
each active subscription whose criteria match, in the subscription's payload
format: the transaction that made the change writes it to the `outbox`
(section 4.3, D34). A feed, a Source's merge, an ITI-93 change, a steward's
merge, link or revert each announce the persons they changed, a merged
person as the deprecated `Patient` (PMIR 1.6.0 §2:3.93.4.1.2.4). The
sender delivers a subscription's messages one at a time and in order, with
the headers the subscription's `channel.header` asks for (FHIR R4
`Subscription.channel.header`), within the retry bounds of `[pmir] feed`.
A change after the `Subscription.end` a subscriber stated is not written for it (FHIR R4
`Subscription.end`); the deletion an erasure tells of is, since the subscriber may hold the patient still. The
update of a patient who stays holds demographics, so it is not, and the erasure names that
subscriber as one to tell yourself. Both are our own design (GDPR Art. 19).
It authenticates to each Patient Identity Consumer the operator names in
`[[pmir.feed.consumers]]`, the family's endpoint table: a message whose
channel endpoint lies under an entry's URL prefix carries that Consumer's
IUA client credentials token, renewed once on a `401`, and presents its
client certificate for ATNA mutual TLS (PMIR 1.6.0 §2:3.93.5). The
subscription carries no credential (§2:3.94.5), so the Consumer's token
replaces any `Authorization` header it names, and an endpoint under no
prefix gets no credential, so a token never reaches an endpoint the
operator did not name; the prefix rule is our own design. A `401` or `403`
after the renewal counts as a failed attempt like any other and names the
refusal in the subscription's `error`. No message is dropped: a merge or a
merge undone that a subscriber never hears of leaves a record under the wrong
person there. Once the attempts of `[pmir] feed` are spent the subscription's
`status` is `error` with the latest failure (PMIR 1.6.0 §2:3.94.4.1.3), and the
sender goes on with the same message at the longest wait. A subscriber may refuse a
message in a `200` too, whose `MessageHeader.response.code` reports the outcome
(§2:3.93.4.2.2): `transient-error` is a failed attempt like any other, and after
`fatal-error`, which FHIR R4 gives "no point in re-sending without change", the
message waits without another attempt until an operator decides on it or the
subscriber enables its subscription, with `error` as the `status` at once (#1333). An
answer without a readable code counts as taken. The failure names the code and the
issue types, never the answer's text. A change made
meanwhile is queued too, since only `off` disables a subscription
(§2:3.94.4.4). The first message taken sets the `status` back to `active` (FHIR R4
`Subscription`, on errors), and an enable makes the first one due at once. The
messages of a recipient go out strictly in the order they were written: a merge
concerns two persons and what follows for both, so none may overtake another. A
row's id gives that order, made while its transaction holds the person's lock.
PMIR leaves open whether a Registry resumes there, so each `Subscription` it
answers with states it in an extension whose definition the site serves
(`subscription-resumes`). Another (`subscription-pseudonyms`) states whether its
messages carry pseudonyms and names no domain. A subscription belongs to the client that made
it (`client_id`), and any other client's read, update or delete finds none: PMIR
§2:3.94.5 asks that a subscriber is authorized and does not say for which
subscription, so this is our own design. One with no client on record is claimed
by an update that states its endpoint and headers exactly, one of them with a value,
or given to a client by an administrator (`POST /operator/subscriptions/{id}/client`). The headers are sealed
under the store's key (section 4.2) and answered by name alone. FHIR's
Subscriptions R5 Backport numbers events and leaves the recovery to the
subscriber, and states nothing about resuming.
An operator passes over a message a recipient refuses for good, with a reason in
the trail (`POST /operator/deliveries/{id}/skip`). An ITI-10 notification waits
the same way for its consumer. A deleted subscription ends what waited for it,
with one exception: when an administrator or an erasure ends one that is sent to, the
deletions of an erasure go out first (GDPR Art. 19), within seven days
(`store::ending`). It counts as deleted meanwhile, takes nothing new, and keeps its sealed
headers for them. What it did not take then is dropped, with an audit record that it was not
told. A subscriber that deletes its own is sent nothing from that moment on (PMIR 1.6.0
§2:3.94.4.5), and one that is `off` asked for nothing, so those are not told either; the
answer and the audit record say so. The exception is our own design. A
consumer the configuration no longer names ends nothing: its notifications wait, as
an ITI-93 message does while `[pmir]` is off, so a mistyped name loses no merge
(#1351). No specification sets a retry policy or an order: our own design. The dependency report names each
subscriber with the outcome of its latest message, and the `outbox`
readiness indicator is down only while a due message waits past the
sender's lease, a stuck sender rather than a refusing subscriber, which
`feed_recipients` names as `degraded`. The
subscriber side is `ihe_iti::pmir`, already built.

**ITI-94.** `POST {base}/fhir/Subscription` creates one (`201`,
`Location`), with the criteria the Registry must accept: `Patient`,
`Patient?_id=`, `Patient?organization=`, `Patient?identifier=` (PMIR 1.6.0
§2:3.94.4.1.2.1.1); `GET`, the enable and disable `PUT`, and `DELETE` of
`Subscription/{id}` are §2:3.94.4.3, §2:3.94.4.4 and §2:3.94.4.5. The
sender takes messages in batches, and asks before each one whether it still waits for that
address, so a subscription that ended, was disabled or moved meanwhile is sent nothing there. A
subscription's `channel.endpoint` must be `https`; a loopback `http`
endpoint is admitted under `[dev]` only.

### 6.4 After a merge or a removal

The PIXm and PMIR texts each leave the answer for a deprecated patient to
policy and list the admissible forms (PIXm 3.1.0 §2:3.83.4.2.2.5, PMIR
1.6.0 §2:3.93.4.1.3.1, PDQm 3.2.0 §2:3.78.4.1.3 case 6). FerroPIX's policy,
in one place so every face agrees: a **merged** identifier resolves to the
survivor's identifiers in ITI-83 and ITI-9 (the cross-reference's purpose
is to answer with what it now holds), a merged person reads `inactive` with
its `replaced-by` link in a search and a read, and a **removed** identifier
is `not-found` everywhere (PIXm 3.1.0 §2:3.104.4.3.3: "shall not return the
removed identifier").

## 7. The HL7 v2 face

ITI TF-1 defines PIX and PDQ with the HL7 v2 transactions ITI-8 Patient
Identity Feed, ITI-9 PIX Query, ITI-10 PIX Update Notification, ITI-21
Patient Demographics Query and ITI-22 Patient Demographics and Visit Query.
Their ITI TF-2 texts, and Appendix C with the acknowledgment modes, are
vendored cache only, as the ITI-55 text is: each
reproduces HL7 v2 segment tables whose rights HL7 reserves, so
`scripts/vendor/ihe-iti-tf.sh` fetches them by checksum into the ignored
`.vendor-cache/ihe-iti-tf-hl7v2/` (`docs/VERSIONS.md`). This section names
the transaction sections that govern each part; the issue that builds a
transaction reads its text in full.

- **Transport.** One MLLP Release 1 listener on `[hl7v2] listen` (default
  `0.0.0.0:2575`), the frame codec, the idle and frame timeouts, the frame
  ceiling, the MSH-18 character sets and the positional parser all from
  `ferrobridge-hl7v2` and the tables from `hl7v2-types`, pinned exactly
  (`CLAUDE.md` §Scope: never a second parser). TLS on the listener is the
  deployment's: a sidecar or the network, as FerroBRIDGE's face does. The
  listener runs under the same drain as the HTTP server.
- **Senders.** `[[hl7v2.senders]]` names each accepted sending application
  and facility (MSH-3, MSH-4) and the identifier domain it feeds, which is
  the v2 counterpart of a Source's client id: a message from an unlisted
  sender is acknowledged `AR` and not applied. One sender feeds a domain
  (ITI TF-2 §3.8.4.1.3), and a sender that names no domain may query and
  not feed.
- **Assigning authorities.** A universal id of type `ISO` names the domain
  `urn:oid:<oid>`, one of type `URI` the domain of that system, and a
  namespace id the domain `[hl7v2.namespaces]` maps it to. With both, the
  universal id with its type decides, and an OID without its type that is of
  another domain than the name leaves the authority naming none (our own
  design over ITI TF-2 §3.8.4.1.2.3, which wants both to mean one entity); an answer writes
  all three subcomponents (ITI TF-2 §3.9.4.2.2.5). The mapping to a FHIR
  system follows ITI TF-2 §Z.9.1, which names the assigning
  authority by a URI, writes an OID as `urn:oid:` and leaves the map
  between an `HD` and a URI to each actor's configuration, and ITI TF-2 §Z.9.1.2,
  which maps CX-4 to `Identifier.system`, as the HL7 v2-to-FHIR 1.0.0
  `datatype-cx-to-identifier` map does.
- **One feed path.** An ITI-8 message is read as the ITI-104 message of the
  same patient (PID through the HL7 v2-to-FHIR structure maps
  `ferrobridge-hl7v2` is built with, every table value translated by
  `ConceptMap/$translate` on the `[terminology]` server, an A40 as the Resolve
  Duplicate message) and applied by the same feed transaction, and ITI-21
  is read as the ITI-78 search it names, so the two faces cannot drift.
- **ITI-8** (ADT A01, A04, A05, A08 add and revise, ITI TF-2 §3.8.4.1.1; A40
  merge, ITI TF-2 §3.8.4.2.1) writes a source record version from PID, with
  the domain from PID-3.4 checked against the sender's domain, and is
  acknowledged in original mode (`AA`, `AE`, `AR`, ITI TF-2 §C.2.3), whatever
  MSH-15 and MSH-16 ask for, through the message writer of
  `ferrobridge-hl7v2`, MSA-2 echoing MSH-10. A message whose MSH-10 was
  already acknowledged by this sender is acknowledged again with the same
  code and not applied (`v2_receipt`). An identifier the feed does not store is
  named beside the `AA` by an ERR of severity `W`, and a resend is told again
  that one was left out (our own design over HL7 v2.5.1 §2.15.5.4). A receipt is kept 30 days, which
  covers a sender's resend and the day and last messages a source's page
  reads, and the server deletes the older ones hourly, a thousand to a
  statement. The receipts carry no index on their arrival, since one would
  cost every ITI-8 message WAL and buffers its budget does not hold, so a
  prune reads the table in heap order: the oldest receipts lie at its
  head, and only the last statement of each hourly run reads to the end.
  No specification governs the window: our own design.
- **What an ITI-8 message states.** HL7 v2.4 §2.7 leaves the value of an omitted
  field unchanged and deletes one sent as `""`, where an ITI-104 revision brings
  the whole `Patient`. So the version of an add or revise is the record's
  current version with the parts the message states taken from it
  (`feed::change`), completed under the record's lock; a list a field holds is
  one part. The version keeps, in `stated`, which parts its message stated and
  its EVN-2, in at most fifteen bytes. A message older than one applied before
  gives only the parts no newer one stated, read from the record's versions in
  that case alone. A message without a usable EVN-2 counts as the newest, and
  after a version that states the whole record (`stated` NULL) the order is that
  of arrival. PID-29 and PID-30 are read together: `N` ends a time, `Y` keeps it.
  A code or an order that is not read states nothing, and the `AA` names its field
  (`feed::coded`); each field of a pair is judged by itself.
  No specification governs the order, the pairs or what is not read: our own design.
- **ITI-9** (QBP^Q23, RSP^K23, ITI TF-2 §3.9.4) answers the same
  cross-reference as ITI-83, with the same policy for merged and removed
  identifiers (section 6.4), and the domain filter from QPD-4
  (ITI TF-2 §3.9.4.1.2.2).
- **ITI-21** (QBP^Q22, RSP^K22, ITI TF-2 §3.21.4) answers the same search
  as ITI-78 over the QPD-3 parameters (ITI TF-2 §3.21.4.1.2.3), with
  continuation (DSC, ITI TF-2 §3.21.4.1.3.3) over a server-side cursor
  bounded in time.
- **ITI-22** (QBP^ZV1, ITI TF-2 §3.22) is refused: FerroPIX does not act
  as its Patient Demographics Supplier. Every patient its RSP^ZV2 returns
  is a PID-PV1 group with PV1-2 Patient Class required
  (ITI TF-2 §3.22.4.2.2.7, Table 3.22-9; Cases 1 and 2 of
  §3.22.4.2.2.11), and the Supplier shall support at least one of the PV1
  query fields (Table 3.22-4, §3.22.4.1.3.2). FerroPIX keeps no visit, so
  it could only answer a PV1 it made up and a visit field it cannot search.
  A QBP^ZV1 is acknowledged `AR` with ERR code `200`, unsupported message
  type (HL7 table 0357), and the text names ITI-21, the demographics query
  over the same search (#199).
- **ITI-10** (ITI TF-2 §3.10.4.1) is an outbound notification to configured
  consumers after a cross-reference change; it is the v2 counterpart of the
  ITI-93 sender and shares its outbox.

Every v2 message is logged by its MSH-10, sender and acknowledgment code,
never by its content; the BALP record of each transaction is the one the
ITI TF-2 text prescribes.

### 7.1 The XCPD Responding Gateway

ITI-55 (ITI TF-2 §3.55) is answered at `POST {base}/xcpd` behind
`[xcpd]`, read and written by `ihe-iti`'s `xcpd::responding` (D32). The
ITI-55 text is vendored cache only, as section 7 says; Appendix V, the
web services text, is committed beside ITI-38.

- **The match.** An identifier of the query in a domain the store holds is
  looked up in the cross-reference; with none found, the demographics are
  scored as an ITI-119 input. `certain` and `probable` persons are Case 1
  or 2, `possible` ones alone Case 3 asking for the scored attributes the
  query left out, none Case 4 (§3.55.4.2.3). IHE leaves matching to the
  gateway (§3.55.4.1.3.1).
- **The answer.** A person's identifiers in `[xcpd] domains`, each a
  `urn:oid:` system because an `II` root is an OID (ITI TF-2 Appendix E);
  the first held is `Patient.id`, the rest `OtherIDs` (Table
  3.55.4.2.2.2-1), and a person holding none is left out.
- **The asynchronous exchange.** The Responding Gateway "shall support
  Asynchronous Web Services Exchange" (§3.55.6). A request whose `ReplyTo`
  is not the anonymous address is accepted `202` with no envelope
  (WS-Addressing 1.0 SOAP Binding §5.2.2), and the answer is posted to the
  `ReplyTo` with `RelatesTo` and `To` (Appendix V.9.2.4), retried with a
  doubling wait and a bound. The `ReplyTo` must start with a configured
  `[xcpd] reply_endpoints` prefix, so a request cannot steer the server's
  outbound posts (D33). The answer is written to the `outbox` before the
  `202`, so it survives a restart, and the sender drains on `SIGTERM` (D34).
- **Refusals.** A Deferred request is `NS250` (§3.55.4.1.3): the Deferred
  Response Option is not offered (D33); an unlisted initiating community
  and an ambiguous identifier are Case 5 `AnswerNotAvailable`, another
  target community Case 5 (§3.55.4.1.3.2), a store fault Case 5
  `InternalError`.
- **Transport and audit.** The endpoint takes no bearer token: the mutual
  TLS of an ATNA Secure Node is the deployment's, as for the MLLP listener.
  The audit message of §3.55.5.1.2 is written as a BALP `AuditEvent` the
  way section 7's v2 records are, and stored before the answer leaves.

## 8. Pseudonyms and the Dutch functions

**Pseudonyms.** FerroEHR names a patient by a value that identifies no one
on its own: a UUID per patient and `subject_namespace`. FerroPIX mints it.
A pseudonymisation domain is a namespace, an absolute URI that no identifier
domain holds, and names its consumers (`consumer_client_ids`), each a client of its
own (#1259). The
namespace is a Patient Identifier Domain a Consumer names as `targetSystem`
in ITI-83 (PIXm 3.1.0 §2:3.83.4.1.2.2):
- the answer carries the person's pseudonym in it, as a `targetIdentifier`;
- when the person has none and the caller is a consumer of the domain, the
  Manager mints it in that request (D38);
- a reader (`reader_client_ids`) is answered a pseudonym that exists and never
  causes one, so a lookup over many patients leaves nothing behind: a requested
  domain is answered "if a value is known" (PIXm 3.1.0 §2:3.83.4.1.2.2);
- only a client the domain names reads its pseudonyms: another Consumer that
  names the domain as `targetSystem` gets no pseudonym for it and never
  causes a mint, and a query naming no `targetSystem` mints nothing and
  carries the pseudonyms already minted in the caller's own domains alone,
  by `GET` and by `POST` (#339);
- a mint is an insert that returns the row already there, so concurrent first
  asks yield one pseudonym, and each mint writes its own BALP Create record.

**In the feed** (#1262). A record store ties its pseudonym to a patient from
the PMIR feed, so a domain also names the clients whose subscriptions carry
its pseudonyms (`subscriber_client_ids`, none by default), each of which reads
the domain. PMIR 1.6.0 leaves `Patient.identifier` open and makes a new
business identifier a change to announce (§2:3.93.4.1.1), so a pseudonym is
one more identifier and a mint an update; the rest is our own design:

- a subscription keeps the client whose token wrote it last, and one without a
  client carries nothing. A client is a subscriber in one domain, since one
  message with the pseudonyms of two would link them (GDPR Art. 4(5));
- the pseudonym of a merged person goes on the survivor with `use` `old`;
- the outbox row names the domain and holds the message twice, with the
  pseudonyms and without, both sealed. The sender asks the right again as it
  sends, and a message that tells of a pseudonym alone then goes to nobody;
- a mint is announced in its own transaction, to those subscriptions alone;
- the pseudonyms that exist are sent once (`pseudonym_load`): the sender writes
  the next 50 only while nothing else waits for the subscription. The deaths that the
  upgrade to v0.0.82 made visible go the same way, to every subscription (`death_load`, D43).

`POST {base}/operator/pseudonyms` (and the console) resolves a person,
through the merge chain to the active survivor, to its pseudonym in a domain,
minting one when the survivor has none. A pseudonym belongs to the records its person held when it was minted: after a merge, both persons' pseudonyms resolve to the survivor,
through `merged_into`, and ITI-83 answers both, the merged person's with
`Identifier.use` `old` (#1261). PIXm 3.1.0 §2:3.83.4.2.2.1 asks for each
business identifier of the patient; the `use` is our own design. A survivor
without one gets its own.

**Taken apart** (#1466, #1470, #1472). When a merge is undone, a record is taken out or a Source
corrects the number that put its record into a person (section 5.1), each of the two has a
current pseudonym of their own afterwards. Results of both can be filed under each one that was
in use while they were one person: ITI-83 names the former ones too, with `old`, and nothing
stops a Consumer from filing under them. So **no automatic step empties the record of a patient,
and none leaves results of another under the current one unasked.** The current pseudonym stays
with the person the record left, whoever it was minted for and also when it was given back
(#1474), and a question stays open about it (`pseudonym_question`). The undo of a merge gives the
person who comes back every pseudonym that stood on them, whoever it was minted for, and asks
about it. Any other former one goes by the records that were in its person at any time since it
was minted, or in the patient's since a steward gave it, where the record it was given by comes
first. When all of them are on one side, it is that patient's: it is asked about when it leaves,
and not when it stays. When a record of each side was there, or none is left on either,
it stays with the person the record left and is asked about, since what was filed for them must
not go missing by a corrected number with nobody present. The answer to the steward names the questions,
`GET {base}/operator/pseudonyms/questions` lists them and `POST .../{id}/answer` closes one: the
answer gives the pseudonym to a patient as a value given back is, below, and the undo of that
merge (`merge_id`) opens the question again. Whom it was minted for is told as a hint
(`made_for`). A pseudonym is named at nobody only while its question is open, or after a steward
answered "neither". A former one is set aside so when a record
of each side was in its person as it was minted, since then it was never of one of them alone. The
question follows the record when it moves on, names its patient beside the one it left while
another record that counts is there, and closes
when all are one person. The patient of a second record that leaves the same person joins the open
question, so one answer decides for all (#1473). An answer that leaves a current one where it is
makes no merge, so it is answered again. Each `Patient` of
a message to a subscriber that carries the domain says it by the extension
`pseudonym-in-question`, whose definition the site serves: an open one in every message of
either patient, and an answer in the one message of its transaction (`stated_in`; GDPR
Art. 5(1)(c)). `stated_at` only moves forward per pseudonym. The load (section 6.3) states the last
word on each, and passing over a message with an answer asks whether to begin one. The feed
waits for no question. The erasure of one of the two leaves the question with the other, and the
erasure of the last takes the pseudonym with it. A record that the latest merge alone brought is
taken out by the undo of that merge. PMIR 1.6.0 §2:3.93.4.1.3 leaves an unmerge to local
policy: our own design.

**Given back** (#1280). A store restored from an older dump lacks the
pseudonyms made since. `POST {base}/operator/pseudonyms/return` and `ferropix
pseudonym return` give one back to the patient an identifier names. A new
person without records takes the value (`returned`) and is merged into the
patient as a steward's merge, always, so there is one way in and the revert of
that merge is the one way back. While the patient has none of their own, the
value given back to them last is their current one and none is minted; beside
their own it is `old`. The merge says when, since a value given again keeps its
row. A value whose merge is undone is nobody's: it resolves to no person and a
full send leaves it out, until it is given back again. It is not passed on by a later merge of the patient. The
store cannot tell whose a value was, so it takes a steward's reason, refuses a
value another person holds and a number that many persons held (section 5.1),
and records each as a mint. The action names the domain, and the record the
number stands on when it is one record, so a record taken out of the person later
shows which pseudonym came with it. The answers that the patient has the value
already and that another person does are recorded as a reverse resolution is, on
the patient asked about: naming the holder would tell whose it is.

The command looks at the whole list before it writes, checks only unless
`--apply` is given, and names persons by id alone. It refuses every line that
contradicts another, one value for two patients or two values for one patient in
a domain, since the order of the lines says nothing. An identifier nobody has
counts as another patient there. Who knows that two values are one patient's
gives the second over the route.

The reverse resolution, from a pseudonym to a person, is a steward
action with a reason, audited as a disclosure (section 9). No specification
governs the pseudonym: our own design, after FerroEHR's linkage domain. Its
ground is the GDPR: a pseudonym can be attributed to a person only with
additional information kept separately (Regulation (EU) 2016/679, Art.
4(5)), so that information stays in FerroPIX, a consumer translates only
forward through ITI-83, and the way back is the audited steward action, a
measure of data protection by design (Art. 25(1)). A pseudonym as
the `sourceIdentifier` stays inside its own domain (#1300): a client the domain
names, asking for that domain alone, gets the other pseudonyms of the person
there and nothing that leads to them, so no `targetId` either. PIXm 3.1.0
§2:3.83.4.2.2.1 asks for one per matching Patient; its person id is the same in
every domain, so leaving it out is our deviation, on the same ground. Every other
such question is answered as one from an unknown domain, whether the pseudonym
exists or not, and none mints. A pseudonym read by
two Consumers would link the clinical domains it is meant to keep apart,
and by default only the data necessary for each purpose is processed (Art.
25(2)), so each domain answers its own consumer alone. PIXm 3.1.0
§2:3.83.4.1.2.2 and §2:3.83.4.1.3 leave the selection of the answered
identifiers to the Manager, so which caller reads a pseudonym is FerroPIX's
own choice; a list of further readers per domain waits for a second system
that legitimately shares a clinical domain.

**The BSN.** Patients are identified by BSN in the Netherlands, the
authentic source being the BRP (NL Generic Functions, the Identification
page); the naming systems are `nl_generic_functions::identification::BSN_SYSTEMS`.
A BSN domain is `authoritative` and `sensitive`: it links deterministically
when the name and the birth date agree too, and is sealed at rest. Its digits
are not checked (section 5.1).

**The pseudonymised BSN and BSNk.** The Generic Functions name a patient
toward the national index by a pseudonymised BSN
(`http://fhir.nl/fhir/NamingSystem/pseudo-bsn`, the Identification page) and
leave the Pseudonymization Service, BSNk-pp, outside the guide's current
version (the Localization page: "this version of the IG will not go into
the details"). FerroPIX treats a pseudo-BSN as an identifier in its own
domain (`kind = authoritative`), fed by the system that obtained it, and
calls no BSNk service; the BSNk transformation is filed as its own work
when the guide specifies it.

**The NVI.** FerroPIX registers nothing at the NVI and answers no
localization: `nl_generic_functions::nvi` is the client FerroFED runs. The
MPI's part is to hold the pseudo-BSN beside the local identifiers, so a
data holder can derive the key the NVI wants from the patient it knows.

## 9. Authorization, audit, health, the request log and the usage report

**Authorization** is `ferrohealth-smart`, the family's resource-server
crate: every request to `{base}/fhir` and `{base}/operator` carries a bearer
token one of the configured issuers signed, checked against the issuer's
RFC 8414 metadata and key set, with the audience FerroPIX names. The
scopes:

| Caller | Scope | Admits |
|---|---|---|
| a PIXm or PDQm Consumer | `system/Patient.rs` (SMART App Launch 2.2.0 scopes) | ITI-83, ITI-78, ITI-119, ITI-9, ITI-21 |
| a Patient Identity Source | `system/Patient.cud`, and the token's client id equal to the domain's `source_client_id` | ITI-104 and ITI-93 for that domain |
| a PMIR subscriber | `system/Subscription.cruds` | ITI-94 |
| a data steward | `[auth] product_scope` (`__ferropix.steward`) | the operator API: search, the record, the queue and its decisions, merge and unmerge, pseudonym resolution, the audit trail |
| an administrator | `[operator] admin_scope` (`__ferropix.admin`) | the domains and the pseudonymisation domains, the matching thresholds in effect |
| one who erases | `[operator] erasure_scope` (no default, development profile alone) | the erasure of a record and its preview (section 4.2) |

The product scopes take the extension form SMART App Launch 2.2.0 gives
(a string starting with `__`), as FerroBRIDGE's operator scope does. A
token is never forwarded: the ATNA repository and the PMIR subscribers are
called with FerroPIX's own client-credentials token.

The permission table (`app/ferropix-server/src/auth/table.rs`) holds one
row per route of section 6 and section 12.4, and the router mounts exactly
its rows, so no route is reachable without one. Beside the SMART scopes,
each IHE transaction admits the scope its profile defines for an IUA
grouping (PIXm 3.1.0 §2:3.83.5.2, §2:3.104.5.2; PDQm 3.2.0 §2:3.78.5.2,
§2:3.119.5.2). The rest is our own design, no specification governs it:

- An operation or a search needs `s` and the read of `Patient/{id}` `r`;
  ITI-104's conditional update needs `u`, which SMART App Launch 2.2.0
  admits for an update that creates, and its delete `d`.
- A `patient/` scope is refused behind the gate as a missing permission:
  it reaches one patient's compartment, and a Master Patient Index has no
  use for one.
- A Source's `client_id` counts only when the issuer that signed the token
  lists it in `clients`, so two authorization servers cannot each vouch
  for a client of the same name; a Basic caller is a person
  (`ferrohealth-smart`'s `Caller::basic`) and never counts. Every domain an ITI-104 request's `identifier`
  names must be the caller's; a domain FerroPIX does not know is left to
  the transaction's handler.
- A path under `{base}/fhir` or `{base}/operator` that no row names needs
  a credential before the router answers `404`, so an anonymous probe
  learns nothing of the router.
- A refusal on the FHIR face is an `OperationOutcome` with a `security`
  issue (`401`, `403`), or a `forbidden` issue for a Source outside its
  domain, with a fixed diagnostics text; on the operator API it is the
  RFC 9457 problem `unauthenticated` or `not-permitted` with the same text
  (D40).
- The discovery document and the `CapabilityStatement` name the issuer
  `described_issuer` names, else the one SMART issuer trusted. One whose
  metadata names no `token_endpoint` refuses the start, and a development
  surface of Basic users alone serves no discovery document.
- An issuer that does not answer at the start is read later, with readiness
  down, its tokens at `503` and no discovery document until then. One that
  answers and breaks a rule refuses the start (`auth/late.rs`, #1299).
- Basic users need the `[dev]` table beside `profile = "development"`, and
  a Basic user granted a `system/` scope refuses the start, naming the
  user: a machine uses the client credentials grant (RFC 6749 §4.4).

**Audit** is BALP through `ihe-atna`. Every transaction writes the
`AuditEvent` its profile prescribes for the Manager, the Supplier or the
Registry (PIXm 3.1.0 §2:3.83.5.1.2, §2:3.104.5.1.2; PDQm 3.2.0 §2:3.78.5.1.2,
§2:3.119.5.1.2; PMIR 1.6.0 §2:3.93.5.1), with the patient as the subject
entity (BALP 1.1.4 §1:52.4.1.6) and, for a search, the raw query base64 in
`entity.query` (BALP 1.1.4 §1:52.4.1.4), which is why the audit record and
only the audit record carries an identifier. Every steward action is a
BALP record too: a decision is a RESTful activity on the person (BALP
1.1.4 §3:5.7.3), and a reveal or a reverse pseudonym resolution is a
disclosure with the steward as the agent and the reason in `purposeOfEvent`.
The records go to the ATNA repository in `[audit]` from one of two ITI-20
store-and-forward stores (ITI TF-2 §3.20.4.1.1). A write's record (ITI-104,
ITI-93, ITI-94's writes, ITI-8, the ITI-83 mint, the operator writes) is
inserted into `pix.audit_outbox` in the write's own transaction before it
commits, compressed and sealed under the store's key (D7, D34), so the
change and its record exist together or not at all (#742, D41). A read's
record waits in the segment spool `ihe-atna` provides (`0600` files in a
`0700` directory, drained in order), stored before the answer leaves. Both
are drained by `ihe-atna`'s forwarder as batch Bundles (ITI TF-2
§3.20.4.4), each delivered row deleted and a refused one moved to
`pix.audit_quarantine`, at least once. A request whose record cannot be
kept fails closed with `503`, as FerroFED's does. The console's
audit trail view reads `steward_action`, the server's own copy, because the
repository is the deployment's and may not be readable by the console.

How the trail is built (`app/ferropix-server/src/audit/`), our own design
where no specification governs it: a layer in front of every audited read
of the permission table takes the record's place in the spool, 16 KiB,
before the handler runs, so a full spool answers `503` with a `transient`
issue before the read; the handler fills the place once it knows the
outcome, and a place left unfilled is given back. The records of one read
are queued together; still queued after `[audit] spool_write_timeout`, they
are withdrawn and the records of the read refused (the outcome `8`) take
their place, and the read answers `503`, so the trail says what the client
got (#742). A write takes no place in the spool. A search writes one record
per person found and one with no patient when none was (BALP 1.1.4
§1:52.4.1.6 recommends one per patient); a steward's view is BALP Patient
Read and a decision Patient Update. A token whose subject is its own client
is recorded as the system acting for itself, any other with its user. With
no `[audit.endpoint] url` the records stay where they wait until one is
named. The readiness indicator `audit_spool` is down under a tenth of either
bound, and `audit_outbox` while the quarantine holds a record.

**Health.** The health routes are `ferrohealth-server`'s over the registry
and lifecycle of `ferrohealth-health`: `GET {base}/health/liveness` checks
nothing; `GET {base}/health/readiness` runs the indicators (the database,
the audit spool's headroom, the audit outbox's quarantine, the MLLP listener's socket, the feed sender's
backlog) and answers `503` with the family's readiness document while one
is down, while the server boots and from the moment it drains, naming each
indicator and never its detail; `GET {base}/health` answers the state
alone. `GET {base}/operator/dependencies` names the server (its version, the
commit it was built from with that commit's time, and its start) and carries
the readiness document with every detail and the ATNA repository's and each
subscriber's last outcome, behind the steward scope, so an anonymous reader
learns no endpoint, the ruling FerroFED made as its decision A83. The container `HEALTHCHECK` is `ferropix healthcheck`.

The registry holds the indicators of the subsystems that exist, each added
with its subsystem; each check is bounded to two seconds and a check past
the bound is down, so a wedged subsystem cannot hang the probe, and the
probe runs the checks on the request instead of reading a cache a
background loop fills (our own design, after FerroBRIDGE's registry).

**The request log** is `ferrohealth-telemetry`'s, behind the request id of
`ferrohealth-server`. It records, per request, the server's request id,
whether the client named one, the matched route template, the method, the
status and the latency, and FerroPIX adds the caller's client id or subject
and the domains a feed wrote to as line fields. It never records a query string,
a body, a header value or an identifier: the ITI-83 `GET` form carries the
identifier in the query, and the log records `/fhir/Patient/$ihe-pix` and
nothing after it, which the test of #52 proves over a BSN sent by `GET`.
The `request` span carries the method, the route template, the status and
the server's request id. The line is written under the target
`ferrohealth_telemetry::request` after routing, so it reads the matched
template; a request no route matched is logged as `<unmatched>`
with no part of its path. The guard leaves the caller (the token's
`client_id`, or its subject when it names none) and the domains a
successful feed wrote to on the response, where the log reads them; a
request the gate refused names no caller (our own design). The client's
`X-Request-Id`, echoed on the response, is never logged; the audit trail
records the `X-Request-Id` the exchange carried, the client's or else the
server's (IHE BALP 1.1.4, entity type `XrequestId`), and the steward trail
the server's.

**The usage report.** FerroEHR, FerroTERM and FerroBRIDGE send an
installation report to FerroPULSE on its envelope v2; FerroPIX does the
same under `[usage_report]` through `ferrohealth-usage-report`, with
FerroPIX's status and route groups in
`app/ferropix-server/src/usage_report.rs`: on by default with a notice at every start, `enabled = false`, an unset
`state_dir` or a CI environment (`GITHUB_ACTIONS`, `CI`) keeps it off, one
`start` and one `daily` report with the version, the deployment kind the
artifact states (`compose`, `helm`, `binary`), the instance id under
`state_dir`, latency and counts by route group from the request log, and
never an identifier, a domain name or a host name. Its `status` and
`counters` keys are listed in FerroPULSE's `docs/report-v2.md` §FerroPIX,
every report is validated against the vendored schema, and
`scripts/checks/usage-report-off.sh` holds every launcher of the server in
a test lane to the switch. The
console sends none: FerroTERM dropped its console from the report (#736),
and the server's report counts the operator API's routes.

## 10. The two images and the release

No specification governs packaging: our own design, after FerroFED.

**The images.** `docker/Dockerfile` and `docker/console/Dockerfile`, each one
stage on `gcr.io/distroless/static-debian13:nonroot` pinned by digest,
copying the static binary the release lane stages under
`dist/<os>_<arch>/` (for the console under `dist/console/`), compiling
nothing, running as `65532:65532`, with the
`HEALTHCHECK` on the binary's own `healthcheck` subcommand, the OCI labels
(title, description, url, documentation, source, vendor, authors, the
manufacturer, licence `BUSL-1.1`, base name). The server image exposes
`8080/tcp` and `2575/tcp`; the console image `3000/tcp`. The server's audit
spool directory is created in the image, `0700`, owned by the runtime user.

**The quickstart.** `compose.yaml` at the root runs the published server
image with the hardening set (`read_only`, `cap_drop: [ALL]`,
`no-new-privileges`, `tmpfs` for `/tmp`), the official `postgres:19` image
pinned by digest with its data on a volume, every secret as a file secret
(`FERROPIX__DB__URL_FILE`), the `console` profile that runs the console
beside the server, and a `dev` issuer for the sign-in: the testkit's stub
provider, NAV's `mock-oauth2-server`, which owns the network namespace the
server joins, because the server reads its issuer's metadata at start and
admits plain `http` only on loopback (RFC 8414 §2). FerroBRIDGE's
`compose.yaml` is the model; the `cdm` profiles are not needed here.

**Kubernetes.** FerroFED ships plain manifests under `deploy/kubernetes`
and FerroEHR a Helm chart under `deploy/helm`; FerroPIX ships a chart,
after FerroEHR's, once the images exist (section 14, v0.0.4). Nothing is
scaffolded before its issue.

**The release.** `release.yml` is dormant until a `v*` tag is pushed. Its
`plan` job refuses a tag whose milestone is missing or holds an open item;
`github-release` creates the draft; `build-binaries` calls the reusable
`release-build.yml` per target (`x86_64` and `aarch64`, `musl`, `cargo
auditable`), which attests each tarball; `build-image` calls
`release-image.yml`, which verifies the tarballs against `release-build.yml`'s
signer identity before it extracts them, pushes the multi-platform index,
and attests the index and each manifest with SLSA provenance and an SPDX
SBOM as OCI referrers; `build-console` calls `release-console.yml`, whose
`binary` job attests the console's binary and whose `image` job packs and
attests `ferropix-console`; `finalize-release`
publishes; `crates` publishes `ihe-iti` and `nl-generic-functions` when they
moved; `milestone` closes the milestone. A reusable workflow runs on a VM a
caller cannot add steps to, which is what keeps the signing identity out of
reach of the build steps: SLSA v1.2 Build Level 3 (SLSA, Build
requirements; GitHub, "Using artifact attestations and reusable workflows
to achieve SLSA v1 Build Level 3"). A consumer verifies with `gh attestation
verify oci://ghcr.io/ferrohealth/ferropix:<version> --repo
FerroHEALTH/FerroPIX --signer-workflow
FerroHEALTH/FerroPIX/.github/workflows/release-image.yml`, and the same
for the console against `release-console.yml`.

## 11. The CI lanes

`ci.yml` keeps its workflow tier and its Rust tier under the single
required `conclusion` check. It runs on `opened`, `synchronize` and
`reopened` only, so a commit gets one run; `pr-guards.yml` re-runs the guard
a changed label (`no-changelog`, `no-crate-bump`, `no-book`) affects in the head commit's run once that run completes. Beside FerroFED,
FerroPIX lacks these lanes, each added as its own issue (section 14):

| Lane | What it does | Why FerroPIX needs it |
|---|---|---|
| `sonar.yml` | SonarQube Cloud over the Rust tier and the shell, YAML and JSON the Rust gates never read; advisory, gates no merge | the second opinion the family runs; `sonar-project.properties` scopes it |
| `fuzz.yml` | `cargo fuzz` for a bounded time, weekly and on a pull request that touches a target's input | the server parses untrusted input on every request: the `Parameters` and `Patient` bodies, the search parameters, the MLLP frame and the v2 message; a panic is a defect, an `Err` is the parser's job |
| `pin-freshness.yml` | reads the newest upstream release of every pin no Dependabot ecosystem watches (the FHIR packages, the IHE pages' digests, the container images, the distroless digest) and opens one issue when one is behind; its `family` job reads each other product's `ghcr.io/ferrohealth/*` image against that product's latest release and index digest and opens one issue per image behind | the corpora and the images are pinned by digest and nothing else watches them |
| `console` (in `ci.yml`) | the console's Node lane and its Playwright screens with axe over invented data | sections 12.5 and 12.6 |

## 12. The operator console

No specification governs a patient index's user interface: our own design.
What the console reads is spec-bound through the server. The console is
the fifth FerroUI console, and the owner's bar for it is the best user
interface and experience in the family. This section is the heart of the
design: a data steward's tool, built around the one job the specifications
leave to people, deciding whether two records are one patient (PIXm 3.1.0
§1:41.4.1).

### 12.1 Who it is for, and what it is not

The reader is a **data steward**: someone who works a queue of possible
duplicates for hours, resolves the cases a system cannot, answers "which
identifiers does this patient have" for a colleague, and is accountable for
every link and merge. The console is shaped for that work: the queue first,
the keyboard everywhere, identifiers masked until a reveal is needed and
recorded, every decision with a reason, and every destructive step shown
in full before it is confirmed.

It is not a CRUD page over the tables, and it is not a patient portal. It
is a Laravel for Rust app (`app/ferropix-console`) with Inertia and React,
the family's console stack (owner decision 2026-12-18): it links no
workspace crate beside `ferropix-operator-api`, and its pages draw with
FerroUI's `@ferrohealth/ui` (shadcn on Base UI) in the FerroPIX theme. A
generic part the library lacks is built there, never in the console
(section 12.7). It holds no token in the browser: the steward signs in at
the console's server through `ferrohealth-session` (OpenID Connect Core 1.0
§3.1, authorization code with PKCE), the session lives on the console's
server behind one `HttpOnly` cookie with an opaque id, and the console
calls the operator API with the steward's own token, so the server records
the steward as the actor of every action. Laravel's cookie session carries
only the CSRF token, the language and a one-time notice. Every response is
`Cache-Control: no-store`, Inertia's history encryption is on and the key
is rotated at sign-out, nothing prefetches on hover, and the policy allows
a script only by this request's nonce. The pages render in the browser,
with no server-side rendering, so the image carries no Node runtime.

Every page's props come from a typed view model that names what the page
shows and nothing beside it: an identifier reaches the browser as its last
characters alone, and a revealed value never is a prop. A reveal is a JSON
call whose answer the page holds in React state alone, so it never enters
the history or a reload.

**The one identifier a URL may carry is a person id**, the `uuidv7`
FerroPIX minted, which names no one outside FerroPIX, and the other ids
FerroPIX mints (a candidate, a merge, a domain). A business identifier (a
BSN, a hospital number), a name or a birth date never travels in a URL:
the search posts, the results live in the page, and a filter value that
identifies no one (a grade, a source, a page) may sit in the query string.
A page that shows a person records a `steward_action` of kind `view`, so
the trail says who looked.

### 12.2 Information architecture

The frame is the library's `AppShell`, the family's chrome: the sidebar
with the product switcher (the FerroHEALTH products the site runs, from
`[site] products`), the page groups, Settings and Help at its foot and the
steward's menu (Profile at FerroSMART, Preferences, Language, Theme,
Keyboard shortcuts, Log out) below them; the top bar with the sidebar
toggle, the breadcrumb, the server's status and the ⌘K command menu. On a
phone the sidebar is the menu sheet. The groups, as the approved design
draws them:

| Group | Entry | Route | For |
|---|---|---|---|
| Work | Overview | `/` | the day's state: queue depth, feeds, the listeners and what needs attention |
| Work | Review queue | `/queue`, `/queue/{candidate}` | the possible duplicates, oldest and likeliest first, and the comparison of one pair |
| Work | Merges | `/merges`, `/merges/{merge}` | every merge, and one merge with what it moved and its unmerge |
| Patients | Search | `/search` | by identifier (posted) or by demographics |
| Patients | Persons | `/persons`, `/persons/{person}` | every person, and one person's identifiers, records and history; the merge and unmerge are sheets here |
| Registry | Sources | `/sources`, `/sources/{source}` | every system allowed to feed, its channel and its health (#120) |
| Registry | Identifier domains | `/domains`, `/domains/{domain}` | the assigning authorities, each with its one Source |
| Registry | Pseudonym domains | `/pseudonym-domains`, `/pseudonym-domains/{domain}` | the namespaces, their counts and a resolve |
| Trail | Audit trail | `/audit` | every steward action, filtered by actor, kind and time |
| Console | Matching | `/matching` | the thresholds, weights, blocking keys and rules in effect (#121) |
| (foot) | Settings | `/settings` | the server's settings from its file, each with its origin |
| (foot) | Help | `/help` | the guide, what is new, reporting a problem, and About |
| (menu) | Preferences | `/preferences` | the steward's own choices |
| | Sign in | `/sign-in` | the provider's action starts the sign-in at `GET /login` |

The ⌘K menu opens every page by its name and finds a person: the console
posts what was typed and lands on the search results, so "find this
patient" is one keystroke and one Enter from anywhere. `?` opens the
legend of the current page's shortcuts.

### 12.3 The core workflows and their screens

Each screen below names what it reads (the operator API), what it shows,
its empty, loading and error states, its keyboard path and how it reflows
on a phone; the approved design (#1120) draws each, and section 12.6
shows the screens as built.

**Sign-in** (`/sign-in`). The library's sign-in page with the provider
button, which starts the code flow at `GET /login`; a sign-in
`ferrohealth-session` stops is the stopped page with its cause and, where
trying again can help, a retry. The signed-out and session-expired pages
clear the encrypted history. No patient data is drawn before a session
exists.

**Overview** (`/`). Reads `GET /operator/overview`, an audited read of
the persons its oldest pairs show. `StatCards`: the open pairs (with those waiting more than seven
days), the auto-link rate over 24 hours, the records fed today (with the
sources fed and the HL7 v2 messages refused) and the merges of seven days
(with their stewards and those undone). `NeedsAttention`: pairs waiting
over a week, a notification destination whose deliveries fail, and the
subscriptions in error. Two `ChartCard`s: the queue depth over 30 or 7
days and the feeds per hour by channel (FHIR, v2, PMIR). The listeners
card (`DefinitionList`): the HTTP API with its port and its requests in
the last whole minute (an in-memory count the request log feeds), the
MLLP listener with its port and last message, the senders seen today
against those admitted, and the notification backlog by destination (an
endpoint's host or a consumer's name, never a full address). "Oldest in
the queue" lists the pairs by id, person (name, birth date and sex),
sources, score and days waiting, each linking to its pair. Phone: one column, the stat cards as a compact list.

**Search** (`/search`). A `segmented_form` with two segments: *By
identifier* (the domain as a `combobox`, the value as a masked
`password`-style field that reveals on hold, posted to `POST
/operator/search/identifier`) and *By demographics* (family, given, birth
date, gender, postal code; posted to `POST /operator/search/demographics`,
which runs the scorer and returns graded candidates). The results are a
`data_table` with the person's leading name, birth date, gender, the
identifier chips per domain (masked, section 12.5), the score and grade
for a demographics search, and the row opens the patient. The table's
state is in the session. Empty: "No patient matches" with the two things
to try (fewer fields, `:exact` off). Loading: the table's skeleton. Error:
the `refusal` with the server's problem details (D40). Keyboard: `/`
focuses the field, Tab between segments, Enter posts, `j`/`k` walk the
rows, Enter opens. Phone: the form stacks, the table stacks to cards.

**Person** (`/persons/{person}`). Reads `GET /operator/persons/{id}`.
The page header carries the leading name, birth date and gender, the
person id as a `chip` with a `copy_button`, and the actions: *Merge into…*,
*Unmerge* (when the latest merge is revertible), *Resolve pseudonym*. Three
`keyed_tabs`:

- *Identifiers*: one row per domain (`data_table`): the domain's name, the
  identifier masked with its reveal, the record's state (`active`,
  `subsumed`, `removed`), when it was last fed, and the link's kind and
  who made it.
- *Records*: the source records side by side in the **record compare**: one column per domain, one row per demographic
  field, each cell marked agree, differ or absent against the leading
  record, so a steward sees at a glance where the domains disagree.
- *History*: the **timeline** of every version, link, merge and
  steward action on this person, newest first, each entry with its actor,
  time, kind and reason, and a `disclosure` that opens the version's fields.
- *Pseudonyms*: the pseudonymisation domains and whether this person has a
  pseudonym in each; the value is shown masked and revealed as an
  identifier is.

Empty: a person with one record shows the compare with one column and a
sentence. Loading: the header draws first, the tabs skeleton. Error: a
`404` is the library's not-found page; a `403` the refusal naming the scope.
Keyboard: `1` to `4` select the tabs, `m` opens the merge, `?` the legend.
Phone: the compare becomes one record at a time with a segmented switch of
domains and the agree and differ marks kept.

**Review queue** (`/queue`). Reads `GET /operator/candidates` with the
filters (grade, domain, age, deferred). The **work-list**: a dense
`data_table` in the compact density by default, one row per candidate: the
two leading names, birth dates, the domains, the score as a short bar with
its number, the grade pill, and the age; `j`/`k` move the focused row,
Enter opens, `o` opens in place as a side panel, `d` defers. The range
label says "1-50 of 1,204" and the filter is the library's `table_filter`.
Empty: "The queue is empty" with the last decision's time and a link to the
dashboard. Loading: skeleton rows. Error: the refusal. Phone: cards, one
per candidate, with the score bar and the grade, and the row actions in a
menu.

**Same patient?** (`/questions`, `/questions/{question}`). Lists the messages about another
person that wait, those that report a death first and then the oldest, or the answered ones. One
question names a death that waits above all else, then whom "one patient" can join by a national number of
the messages (their sources, how many records, and whether both have a pseudonym), and shows the patient who has
the number and the person of the messages field by field, each row marked same or different, what
is linked to the number and when the messages came; below them the reason with **One patient**
and **Another patient**, or **Undo the answer**. Each names its effect before it is confirmed. A
`409` offers the page again, or, when two patients would stay one person, leads to the
person, where the steward undoes the merge first.

**Compare and decide** (`/queue/{candidate}`). Reads `GET
/operator/candidates/{id}`. The screen is the **record compare**
of the two records with every field in a row, each row marked agree,
differ or absent, in words and tone, the differing rows first; beside it,
the **score breakdown**: one bar per field with the weight it
added or removed, the comparator's reading ("Jaro-Winkler 0.94"), the
total, and the thresholds drawn on the scale so the grade is visible; above
both, the two persons' other identifiers (masked) and the blocking key that
produced the pair. The document also names what a link would do (the
older person survives, the newer person's identifiers move, and a domain
with a record in both persons holds two identifiers after it) and the other
pairs in the queue that hold either record, each with its score and the
fields that differ, whose persons count as shown. The decision bar is sticky at the foot: *Link* (`l`),
*Not a match* (`n`), *Defer* (`d`), each opening the reason field (`r`),
and *Next* (`]`) and *Previous* (`[`) through the queue in its order. A
decision posts `POST /operator/candidates/{id}/decide` with the versions
the screen read; a `409` (someone decided first, or a record changed) is a
`notice` with *Reload* and the decision is not repeated. A link that would
merge two persons says so in the confirmation: "Link these records? The two
patients become one; 3 identifiers move to the surviving patient", with
the effect listed, the library's `danger_dialog`. Empty: no candidate is a
`404`. Loading: the compare's skeleton. Error: the refusal. Phone: the
compare stacks to one record at a time with the marks; the breakdown
below; the decision bar stays sticky with the three actions.

**Merge and unmerge** (sheets on the person page, and `/merges/{merge}`).
The merge sheet takes the other person
(from a search or a candidate), draws the **preview of the effect** before
anything is posted: `GET /operator/merges/preview` answers the full effect
and the screen shows it as a `change_table` (which identifiers move, which
pseudonyms now resolve to the survivor, which subscriptions will be told,
which candidates close) with the survivor chosen by a `choice_group`
(default: the older person) and the reason required. The confirm is the
library's `danger_dialog`, naming the count of identifiers that move;
`POST /operator/merges` carries the versions of both persons. The unmerge
screen shows the latest merge of this person with its effects and the
reason it was made, and the preview of the revert; a merge that is not the
latest says which must be reverted first. Every merge and unmerge is a
`steward_action` and a BALP record. Keyboard: Tab through the choice and
the reason, Enter confirms inside the dialog, Escape cancels and returns the
focus.

**Identifier domains** (`/domains`, `/domains/{domain}`). Reads `GET
/operator/domains`. A `data_table` of domains: name, system (as `<code>`),
kind, sensitive, the Source's client id, records, last fed, state, with
facets on kind, sensitivity and state. The domain page: its records fed per
day over 30 days, its last 20 feeds (time, channel, outcome and the person
the record is in, never a value), and its definition (system, kind,
sensitivity, the sources that feed it, whether a shared identifier links
without a steward, who created it). A domain the configuration file seeds
carries the "From file" badge. Behind the admin scope, `/domains/new` and
`/domains/{domain}/edit` hold the form; a steward without it is answered
`403`, and the list and the page show no New or Edit. A new domain takes a
name, its system as an OID or a URI, its Source, local or national, and
whether a reveal asks for a reason; a change takes a name, a Source, a
retirement and the reason.

**Pseudonymisation domains** (`/pseudonym-domains`,
`/pseudonym-domains/{domain}`). A `data_table` of domains: name, recipient,
pseudonyms, resolutions over 30 days, created, state. A domain's page
counts the pseudonyms added and re-pointed by a merge this month and lists
the latest ten resolutions (time, steward, reason), never a pseudonym or a
person. Behind the admin scope, *New pseudonym domain* is a sheet over the
list. *Resolve a pseudonym* is a dialog that posts the namespace, the
pseudonym and the reason to `POST /pseudonyms/resolve`, which goes on to
the person, audited as a disclosure; the pseudonym travels in that body
alone, and a pseudonym no domain holds goes back with a notice.

**Audit trail** (`/audit`). Reads `GET /operator/actions` with filters
(actor, kind, person, from, to). A `data_table` in the session, one row per
action: time (`timestamp`), actor, kind as a `badge`, the person (a link),
the reason, the request id. A row's `disclosure` shows the action's detail
(the candidate, the merge, the fields revealed). Export is a `POST` that
answers CSV for the filter, audited itself. Empty, loading and error as the
queue. Phone: cards.

**Preferences** (`/preferences`). The library's preferences page with the
console's own rows, the reveal duration (10, 15 or 30 seconds, the server
capping every reveal at 30) and hide on leave; each preference its own
cookie, so the first paint is right. The keyboard shortcuts are the `?`
legend.

### 12.4 The operator API the console reads

`{base}/operator`, behind `[operator] enabled` and the steward scope, read
and decided through `ferropix-operator-api` types. Every search and every
lookup that carries an identifier is a `POST`; every list keeps its paging
in the body or the session; every answer is `no-store`; every refusal is
an RFC 9457 problem of a type the book documents (D40).

| Route | Does |
|---|---|
| `GET /operator/overview` | the dashboard document |
| `GET /operator/deliveries` | the PMIR subscribers and HL7 v2 consumers that are behind (section 6.3) |
| `POST /operator/deliveries/{id}/retry`, `POST /operator/deliveries/{id}/skip` | the message that holds one back tried at once, or passed over with a reason; the administrator's |
| `GET /operator/dependencies` | the dependency report (section 9) |
| `POST /operator/search/identifier`, `POST /operator/search/demographics` | the two searches |
| `GET /operator/persons`, `POST /operator/persons/filter` | every person, the latest change first, filtered by domain, state, two different numbers held and a number many hold in the query and by posted text (a person id prefix or name words) |
| `GET /operator/persons/two-numbers` | how many persons hold two different numbers in a domain that gives a person one (section 5.1) |
| `GET /operator/persons/shared-numbers` | the numbers more than five persons hold, masked, each with how many (section 5.1) |
| `GET /operator/persons/{id}` | the person with its records, links, history and pseudonyms |
| `POST /operator/erasures/preview`, `POST /operator/erasures` | what goes with a record, and its erasure (section 4.2); `erasure_scope`, development profile alone |
| `POST /operator/erased-numbers/accept` | an erased number that is taken again, for whom and why (section 4.2) |
| `POST /operator/persons/{id}/separate` | one record taken out of the person into one of its own, with the reason (section 5.1) |
| `POST /operator/persons/{id}/reveal` | one identifier or pseudonym unmasked, with the reason; audited as a disclosure |
| `GET /operator/candidates`, `GET /operator/candidates/{id}` | the queue and one candidate with its evidence |
| `POST /operator/candidates/{id}/decide` | link, not-a-match or defer, with the versions and the reason |
| `GET /operator/questions`, `GET /operator/questions/{id}` | the messages about another person that wait or were answered, and one with both persons (section 4.3) |
| `POST /operator/questions/{id}/answer`, `POST /operator/questions/{id}/undo` | one patient or another patient, and its undo, with the version, the last message and the reason |
| `GET /operator/merges`, `POST /operator/merges/filter`, `GET /operator/merges/{id}` | the merges, the newest first, filtered by kind, actor and state in the query and by posted text, and one merge with its decision and what it changed |
| `GET /operator/merges/preview`, `POST /operator/merges`, `POST /operator/merges/{id}/revert` | the merge preview, the merge, the unmerge |
| `GET`, `POST`, `PATCH /operator/domains…` | the identifier domains with their creator and whether they match exactly, per domain its feeds per day over 30 days and the person of each feed (writes behind the admin scope) |
| `GET`, `POST /operator/pseudonym-domains…`, `POST /operator/pseudonyms/resolve` | the pseudonymisation domains with their resolutions over 30 days and, per domain, the pseudonyms added and re-pointed this month and the latest resolutions; and the resolutions |
| `GET /operator/sources`, `GET /operator/sources/{id}` | the systems allowed to feed, read from the configuration, with their domains, their messages today, an HL7 v2 sender's lag (from its last MSH-7 to its receipt) and health (no messages; quiet, silent for longer than its longest silence in the 28 days up to its last message; slow; too little history, one day of messages; else healthy: no specification governs it, our own design), a source's day and its last messages |
| `GET /operator/matching` | the thresholds, keys and weights in effect, each with its origin, and the pairs each key found in 30 days |
| `GET /operator/configuration` | the running settings as `ferropix config check` renders them, by top-level table, each with its origin and every secret redacted, without the tables the matching and domain documents carry |
| `GET /operator/actions`, `POST /operator/actions/export` | the audit trail and its export |

FerroPIX keeps no configuration store, so the console runs in file mode:
Matching and Settings are read-only views of the file and the environment,
each setting marked with where its value came from. A source's admission is configuration
(an issuer's `clients` or an `[[hl7v2.senders]]` entry), so the
sources are read from it too and are added or retired in the file, never
written through the API; the domains that name a source are read from the
domains. No specification governs this: our own design (#120, #121).

### 12.5 Design quality, stated

- **Every screen has its empty, loading and error state**, each named in
  section 12.3: an empty state says what the absence means and what to do;
  a loading state is the library's skeleton in the shape of the content;
  a refusal is the library's status page with the request id, never a
  blank, and a `409` is a notice with a reload, never a silent retry.
- **Accessibility is WCAG 2.2 Level AA** in light and dark: every page is
  captured in CI at 1440 px and on a phone and held to WCAG 2.2 A and AA by
  axe, and the captures are read against the design before a merge. No
  meaning rides on colour alone (agree and differ are words and marks, a
  grade is a word); every control is keyboard operable with a visible
  focus ring; a dialog or sheet returns the focus to its trigger; every
  table has its caption and headers; every mask and reveal has its
  accessible name.
- **Keyboard-driven, with a legend.** The shortcuts of section 12.3 are
  single keys that act only when no field has the focus; `?` opens the
  library's shortcuts dialog listing every shortcut of the current page;
  every shortcut has a visible control that does the same thing.
- **Identifiers are masked by default**, shown as the domain, a mask and
  the last three characters (`BSN •••• 123`), with a *Reveal* control that
  posts `POST /operator/persons/{id}/reveal` with a reason, shows the value
  for the configured duration with a visible countdown, and is recorded as
  a disclosure in the audit trail and in BALP; a value the steward did not
  reveal never reaches the page. A copy copies the revealed value only.
- **Plain language, in every language the console ships.** Every word the
  console draws is a key of its typed catalogs under
  `app/ferropix-console/resources/js/lang/` (English and Dutch), written in
  plain words ("These two records look like the same patient", never
  "candidate pair grade probable"); the library's own words follow the
  page's language.
- **One thing is loudest per screen**: the compare on the decision screen,
  the queue on the queue, the identifiers on the person. One primary
  button per screen; the rest in a More menu, a destructive step in red.

### 12.6 The screens

The `console` job of `ci.yml` runs the console over invented data
(`app/ferropix-console/examples/screens/`) and captures every page with
Playwright at 1440 px and on a phone (`tests/e2e/screens.spec.ts`); the
captures are the job's `console-screens` artifact, read against the
approved design before a merge. The book's
[operator console page](../website/book/src/operate/console.md) shows them.

### 12.7 FerroUI's parts

The console draws its frame, its common pages and every generic block from
`@ferrohealth/ui` at the pin of `docs/VERSIONS.md`: `AppShell` (sidebar,
top bar, command menu, shortcuts dialog), the sign-in, signed-out and
session-expired pages, the 403, 404 and unavailable pages, `PageHeader`,
`StatCards`, `ChartCard`, `NeedsAttention`, `DataTable`, `MaskedIdentifier`,
`PersonSummary`, `AuditTrail`, `PreferencesPage`, `HelpPage` and the shadcn
primitives. What is FerroPIX's own is the theme, the pages' composition and
their words. A generic part the library lacks is asked of FerroUI and built
there; the console never hand-builds one. No specification governs this:
our own design.

## 13. Workspace layout

| Member | Holds | May depend on (workspace) |
|---|---|---|
| `crates/ihe-iti` | the identity profiles, client and server sides by feature | |
| `crates/nl-generic-functions` | the Dutch functions | `ihe-iti` with `soap`, for the SOAP 1.2 envelope of the Mitz question (ITI TF-2 Appendix V) |
| `app/ferropix-operator-api` | the serde types of the health and operator documents | |
| `app/ferropix-server` | the server: configuration, store, matching, the three faces, audit, health, the operator API | `ihe-iti`, `nl-generic-functions`, `ferropix-operator-api` |
| `app/ferropix-console` | the console (Laravel for Rust, Inertia and React) | `ferropix-operator-api` |
| `tools/ferropix-testkit` | the PostgreSQL and stub-provider containers behind `FERROPIX_E2E`, the MLLP sender, the synthetic fixtures (no real identifier, ever) | path-only dev-dependency |
| `fuzz/` | the fuzz targets of section 11 | |

`ferropix-*` members are `publish = false`; `ihe-iti` and
`nl-generic-functions` keep their own version lines
(`.claude/rules/crates-publishing.md`).

## 14. Build order

The milestones carry the order; every issue cites the section it builds.

- **v0.0.3, the server on PostgreSQL with PIXm and PDQm:** the workspace
  members of section 13 (the server, the operator-api crate, the testkit),
  the configuration tree (section 3), the store and its migrations
  (section 4), the deterministic match and the scorer (sections 5.1, 5.2,
  with the candidates recorded and no review surface yet), the PIXm
  Manager by `GET` and `POST` with ITI-104 (#52, section 6.1), the PDQm
  Supplier (section 6.2), authorization, audit, health, the request log
  and the usage report (section 9), the server image, the compose
  quickstart, the SLSA release lanes (section 10) and the five CI lanes
  (section 11).
- **v0.0.4, HL7 v2 and the console:** the ITI TF-2 texts vendored, the
  MLLP listener with ITI-8, ITI-9 and ITI-21 (section 7), the console with
  its sign-in, shell, dashboard, search, patient record, domains, audit
  trail and settings (section 12), the FerroUI components it needs
  (section 12.7), its image and release lane, the console CI
  lanes, and the Helm chart.
- **v0.0.5, PMIR, review and pseudonyms:** the PMIR Registry with the feed
  sender and ITI-94 (section 6.3), the review queue, the compare and decide
  screen, merge and unmerge with their previews and the steward decisions
  behind them (sections 4.3, 5.3, 12.3), `auto_link`, the pseudonymisation
  domains and the pseudonyms (section 8), ITI-10.

## 15. Decision register

| # | Decision | Chosen | Ground |
|---|---|---|---|
| D1 | The store | PostgreSQL 19 by default and 18 as the oldest accepted, one schema `pix`, write-once versions, a temporal link table | owner 2026-10-21, moved to PostgreSQL 19 on 2026-11-21, 18 accepted again by the owner on 2026-12-10; FerroEHR's storage discipline; no specification governs it |
| D2 | What a `Patient` is | the person (the cross-reference), with every linked identifier | PIXm 3.1.0 §2:3.104.4.1.3 leaves it open; one resource serves ITI-83 `targetId`, ITI-78, ITI-119 and PMIR |
| D3 | A merged identifier in ITI-83 | answered with the survivor's identifiers | PIXm 3.1.0 §2:3.83.4.2.2.5 defers to policy; §2:3.104.4.2.3 replaces the subsumed identifier's references |
| D4 | A removed identifier | `not-found` everywhere; the versions stay | PIXm 3.1.0 §2:3.104.4.3.3; the audit trail needs the history |
| D5 | Unmerge | a steward may, through the console; a feed may not (`405`) | PMIR 1.6.0 §2:3.93.4.1.3 admits a local policy |
| D6 | Automatic probabilistic linking | off by default; deterministic linking always on, above the same floor | no specification governs it; a wrong link is a clinical risk, a queued pair is not |
| D7 | Identifier values at rest | sealed (AES-256-GCM) with an HMAC for equality; demographics plain | no specification governs it; ITI-78 string search needs the demographics, equality is all the identifier lookups need |
| D8 | Where the console's audit trail reads | `steward_action`, the server's own table; BALP sent as well | the ATNA repository is the deployment's and may be unreadable by the console |
| D9 | A person id in a console URL | allowed; a business identifier never | FerroEHR's `ehr_id` precedent; FerroUI's rule names patient identifiers, and a `uuidv7` surrogate identifies no one outside FerroPIX |
| D10 | Reveal | a server round trip with a reason, audited as a disclosure, timed | no specification governs it; BALP 1.1.4 §1:52.4.1.6 wants the patient as the subject of a disclosure record |
| D11 | The v2 parser | FerroBRIDGE's crates, pinned exactly; the TF-2 texts vendored before the first v2 issue | `CLAUDE.md` §Scope; `.claude/rules/spec-adherence.md` |
| D12 | Helm | a chart after the images, as FerroEHR ships one | owner 2026-10-21: Helm only if a sibling ships one |
| D13 | FerroUI gaps | six components and the FerroPIX brand theme, filed on FerroUI, built there; the confirm-with-preview composed from existing parts | owner 2026-10-21; `.claude/memory/ferroui-lockstep.md` |
| D14 | The identifier search field | masked as typed, posted, never in a URL | #52; owner 2026-10-21 |
| D15 | A start under another sealing key | refused, with the key id of every row and of the store recorded; `db reseal` resumable and refusing every start until done | no specification governs it; a wrong key would answer every identifier as unknown, a silent wrong answer |
| D16 | The store's errors | the SQLSTATE, the constraint and the message of a refusal; never PostgreSQL's detail, which quotes the row | no specification governs it; PostgreSQL fills the detail of a refusal with the values of the offending row |
| D17 | The score's midpoint | a fixed 10 bits (prior odds of one in 1,024), never derived from a deployment's thresholds or weights | no specification governs it; PDQm 3.2.0 §2:3.119.4.2.2.4 asks for a score in `[0, 1]`, and a fixed midpoint keeps a score comparable across deployments |
| D18 | A duplicate resolution naming a survivor the store lacks | refused; a subsumed identifier the store lacks is inserted and subsumed | no specification governs it; PIXm 3.1.0 §2:3.104.4.2.3 replaces references to the subsumed identifier with the survivor's, which needs a survivor to point at |
| D19 | An identifier value before it is sealed | normalised by its domain's rule: a BSN without separators and with its leading zero, any other trimmed with its case kept; an empty value refuses the feed | no specification governs it; section 5.1 links on the same normalised value, and FHIR R4 compares `Identifier.value` as written |
| D20 | The identifiers a version carries | rows of `carried_identifier`, found by HMAC and sealed as a record's own; never in the demographics | no specification governs it; a BSN in plain `jsonb` would defeat the sealing of section 4.2 |
| D21 | The demographics a `Patient` shows | the current version of an `authoritative` domain's record first, then the most recently received; no ranking key | no specification governs it; the national number's Source is the best-vetted, and a rule without a key cannot be misconfigured |
| D22 | ITI-78 paging | a cursor of the last person id in the `next` link, 20 a page by default, at most 100 | FHIR R4 leaves paging links to the server (http.html, paging); a cursor keeps every person on exactly one page while the set changes, an offset does not |
| D23 | Who ITI-119 returns | each person once, at the best score of its records, `certainly-not` left out | PDQm 3.2.0 §2:3.119.4.1.3 leaves the matching to the Supplier; a pair below `possible_at` is no match by the scorer's own grades |
| D24 | The PDQm audit record | written before the answer, for refusals too; `503` when it cannot be stored | BALP 1.1.4 §1:52.4.1.6 wants one record per patient; an answer whose disclosure is not recorded is withheld, as the spool already refuses an unaudited transaction |
| D25 | The operator API's paging | the domains by a cursor of the last system, the trail by a cursor of the last action id, the two searches by an offset; at most 200, 200 and 50 a page, an export at most 10,000 actions with the cursor of the rest in a header | no specification governs it; a search's persons are ranked by score, so an offset is their only stable order, and the other lists keep a cursor as ITI-78 does (D22) |
| D26 | What an operator read records | a read that shows a person (the person page, the queue, a pair, the merge preview, a search) a `view` steward action per person shown; a person page, a pair and a preview a BALP Patient Read record per person; a search and the queue one BALP Patient Query record per person shown, or a Query record when none was; an export an `export` steward action and an Export record; the dashboard, the domains, the matching configuration and the trail nothing; each written before the answer, a request refused before it runs writing none | no specification governs it; BALP 1.1.4 §1:52.4.1.6 wants a record per patient for an access, and §12.1 holds that the trail the console reads (D8) says who saw each person |
| D27 | An identifier search over an identifier two persons carry | every person listed, each masked; a search that names no domain asks every one that is not retired in one snapshot, lists a person once and names the domains (#1208) | no specification governs it; ITI-83 answers the ambiguity alone, and the steward is the one who resolves it |
| D28 | The dashboard's counts | a record linked in 24 hours is one created in that time that the scorer linked alone, with a `probabilistic` link opened in that time (#112); "today" is the UTC day; the queue depth is the open candidates at the end of each UTC day | no specification governs it; the console draws a rate and two series from counts the store holds without a log |
| D29 | The trail export | `text/csv` (RFC 4180), a cell a spreadsheet would read as a formula prefixed with `'` | no specification governs it; a steward's reason is free text and the export is opened in a spreadsheet |
| D30 | The reveal's record | the `reveal` steward action and the BALP Privacy Disclosure record in one transaction committed only once the record is stored, the value answered after the commit; the action and the record name the domain, never the value; the steward's reason a `reason` detail of the disclosed entity, `purposeOfEvent` left to the token's coded purposes; 15 seconds shown by default, 30 at most | BALP 1.1.4 §3:5.7.7 and its `PrivacyDisclosure.Source` profile fix the event, the agents and the patient; where a free-text reason goes, and the order of the writes, no specification governs: our own design (D10) |
| D31 | The domain writes | an administrator adds a `local` or `authoritative` domain whose Source an issuer lists, renames it, gives it another Source or retires it; a retired domain stays retired; the guard takes the store's Sources at the commit | PIXm 3.1.0 §2:3.104.5 has the Manager check the Source of every change; the master domain is the server's own, and an unretire would revive identifiers PIXm already answers as unknown (§2:3.83.4.2.2.3) |
| D32 | The XCPD Responding Gateway | synchronous ITI-55 over the cross-reference and the scorer; the answering domains and the initiating communities listed in `[xcpd]`; no bearer token on the SOAP endpoint | ITI TF-2 §3.55.4.1.3.1 leaves matching to the gateway; ITI TF-1 Table 27.1.3-1 groups the gateways with ATNA, whose mutual TLS the deployment terminates; which domains answer and which communities are served no specification governs: our own design |
| D33 | XCPD's asynchronous exchange and the Deferred Response Option | the asynchronous exchange answered, posted only to a `ReplyTo` under a configured prefix with bounded retry from the durable outbox (D34); the Deferred Response Option not offered, a Deferred request answered `NS250` | ITI TF-2 §3.55.6 requires Asynchronous Web Services Exchange of the Responding Gateway, and §3.55.4.1.3 prescribes `NS250` for a gateway without the Deferred Response Option, which is a named option; restricting the reply endpoints and the retry bounds no specification governs: our own design, against a request steering the server's posts |
| D34 | The outbound messages | one `outbox` table every sender shares (XCPD now, ITI-10 next), written before its request is acknowledged, the payload sealed under the store's key for its row id, claimed with `FOR UPDATE SKIP LOCKED` under a lease, retried with a doubling wait and abandoned with its failure when its attempts are spent; the sender finishes its message in flight on `SIGTERM` within the drain; `db reseal` rewrites the payloads; a message delivered or given up loses its payload at once (GDPR Art. 5(1)(e), #1351), and its row past `[outbox] retention` is pruned hourly through the `SECURITY DEFINER` function `pix.prune_outbox`, the server's role holding `EXECUTE` on it and no `DELETE` on the table | no specification governs it: our own design; an acknowledged message lost on a restart would be a silent failure, and a payload that names a patient is sealed as an identifier is (D7) |
| D35 | A refused ITI-93 entry in the response | the response `MessageHeader.response.code` `fatal-error`, its `details` a contained `OperationOutcome` with one issue per refused entry: the history entry as `expression`, the correlated status (an unmerge's `405`) in `diagnostics` | PMIR 1.6.0 §2:3.93.4.1.3 asks for a "correlated entry.response.code" while §2:3.93.4.2.2 allows the response one `MessageHeader` entry; FHIR R4 `MessageHeader.response.details` references the outcome of a message; the gap is reported upstream (#250) |
| D36 | Master identities in the cross-reference | an ITI-93 create carries a UUID `Patient.id` that becomes the person's id, a create of a known person applies as an update, a non-UUID id is refused per entry as `invalid` (D35); a master identity survives any other person, between two of one kind the earlier `person.created_at` survives and the smaller id breaks only a tie; matching never merges two master identities and holds them apart as a candidate with the `master_identities` conflict; only the Source's own merge (`replaced-by`) joins them | PMIR 1.6.0 §2:3.93.4.1.1 has the Registry assign `Patient.id` while §2:3.93.4.2.2's one-`MessageHeader` response cannot return it, so the Source owns the master identity and the Registry keeps it (reported upstream, #262); the survival order and the conflict no specification governs: our own design |
| D37 | The changes of one ITI-93 message | applied in history order in one transaction with the message's BALP record, each change under a savepoint; a refused change rolls back to its savepoint, the others apply, and the response names it; a store failure or contention rolls back the whole message, answered `5xx`, and contention tries the whole message again; a message of more than 100 changes is refused `413` before any runs (#742) | PMIR 1.6.0 §2:3.93.4.1.3 correlates a response code with each entry and §2:3.93.4.2.2 allows "an error code, 4xx or 5xx"; whether the entries commit together no specification governs: our own design |
| D38 | Minting a pseudonym on the ITI-83 ask | a pseudonymisation domain is a `targetSystem` of ITI-83; the first ask of a consumer the domain names mints the person's pseudonym and answers it, no other caller reads it (#339, #1259), a query naming no `targetSystem` mints nothing and carries the caller's own domains alone; one pseudonym per `(person, domain)` under concurrency; each mint its own BALP Create record; PIXm resolves no pseudonym back, which stays the steward's audited resolution | PIXm 3.1.0 §2:3.83.4.1.3 has the Manager use the `targetSystem` to determine the identifiers that match, and §2:3.83.4.1.2.2 selects the answer from the domains it names; the clinical record carries only the pseudonym, so it must exist on the clinical domain's first ask (FerroHEALTH/FerroEHR#3380); who may mint and read no specification governs: our own design, holding the domains apart (GDPR Art. 4(5), Art. 25(2)) |
| D39 | What the top bar's search panel answers as the steward types | the console's pages, the identifier domains and the preferences whose names hold the words, the domains read from the operator API's domain list; never a person, so the panel writes no BALP record and no steward action; a patient search runs only on Enter or the panel's last row, posted, and records what D26 records | no specification governs it; BALP 1.1.4 §1:52.4.1.6 wants a Query record per patient search, and a search at every pause in typing would record searches the steward never submitted |
| D40 | The error body outside the FHIR and IHE routes | RFC 9457 problem details, `application/problem+json`, through the `problem` module of `ferrohealth-server`: the operator API, the health and metrics routes and the stack's own `408` (a body that had not arrived), `413`, `429`, `503` (load, and a handler past its timeout, RFC 9110 §15.6.4) and panic `500` there; FerroPIX's types defined once in a `ProblemTypes` registry under `https://ferropix.eu/docs/operate/problems.html#`, each `type` a section of that book page; a status that says all there is to say is `about:blank`; a detail is a fixed sentence, never a value of the request; the FHIR face and the XCPD gateway keep the `OperationOutcome` and the SOAP answer | RFC 9457 §3.1 and §4 define the members and ask that a type URI resolve to its documentation, §5 that a problem carry no more than the client needs; FHIR R4 `http.html` §3.1.0.4.2 prescribes the `OperationOutcome` on a FHIR route; the family adopts RFC 9457 for every other error body (owner, 2026-10-28, #379) |
| D41 | Where a write's audit record waits | inserted into `pix.audit_outbox` in the write's transaction, before COMMIT, DEFLATE-compressed and sealed under the store's key; delivered by `ihe-atna`'s forwarder, the delivered row deleted, a refused one moved to `pix.audit_quarantine`; a read's record stays on the segment spool, withdrawn and replaced by the record of the refusal when it is late (#742) | ITI TF-2 §3.20.4.1.1 asks a sender to store a record and send it when it can, and BALP 1.1.4 that the access be recorded; where the record waits no specification governs: our own design, so a committed change never lacks its record and a refused one never claims success |
| D42 | What a person of several records shows | the record D21 names leads, and beside it the person's master identity shows its links to related persons, and its `generalPractitioner` when the leading record has none; no other element of it is shown, and sent again unchanged, or with other links or another general practitioner alone, it does not lead anew; `active` is `false` when every record is one its Source calls inactive, and a Source that says so of one record while another stays in use is told by a `warning` | PMIR 1.6.0 §2:3.93.4.1.3 has the Registry persist the master identities, and FHIR R4 makes `Patient.active` a modifier; a master identity that led would hide a death or a new name a hospital sends after it, and a deleted value looks like one never stated, so filling in a death, an address, a telephone number or a contact would undo a correction; how records make one Patient is our own design |
| D43 | The death a person of several records shows | a death any record states is shown, over the silence of the leading record and over another Source's `deceasedBoolean` `false`, whose Source is warned over ITI-104 and ITI-93; the leading record's date first, then another date, then an authoritative record's word, then the latest received. `pix.serve` reads it from the last word of each record: it ends when its own Source takes it back. A record is of the person its last link names, so a death stays when the record is removed or its domain retired, a record moved to another person takes it along and an erased one leaves nothing. A record its Source replaced by another (ITI-104 `replaced-by`, ADT^A40) speaks until the survivor says a word itself. A master identity's death does not come back after a Source took its own back, also once that record left (D42). The upgrade shows none of a record that was gone before it (`death_held`) | FHIR R4 `Patient.deceased[x]` is a modifier element and no value is no statement, so silence contradicts nothing; of two words that differ a reader who sees the death can ask, and one who sees nothing cannot; how records make one Patient is our own design (#1420) |
