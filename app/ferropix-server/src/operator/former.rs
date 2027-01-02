// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What a pair that no name tells apart rests on beside the two records as they stand (#1520):
//! the name a record had before that the other one has now, and a third child who had it.
//!
//! A steward sees no more of a patient's past than the question needs, so a name that answers
//! nothing stays unsaid, and of a child whom no pair leads to only that there is one and whether
//! a death is known. No specification governs the review queue: our own design.

use std::collections::{BTreeMap, BTreeSet};

use ferropix_operator_api::candidate::{AnotherChild, Candidate, Evidence, FormerName};
use fhir_types::r4::patient::Patient;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::feed::pair::with_replaced;
use crate::feed::waiting::reports::reported;
use crate::matching::conflict;
use crate::matching::subject::Subject;
use crate::operator::pair::Beside;
use crate::operator::person::UTC;
use crate::operator::{OperatorError, demographics};
use crate::store::demographics::patient;

/// A record at the version a page shows.
type Shown = (Uuid, i32);

/// What one record said over time, its merged records included.
struct History {
    /// Its patient at the version shown.
    now: Patient,
    /// Each patient it stated up to that version.
    stated: Vec<Stated>,
}

/// One patient a record stated.
struct Stated {
    /// The person the record was in before it was merged into the one shown, if it was.
    merged_from: Option<Uuid>,
    /// The patient.
    patient: Patient,
    /// When a message first stated it.
    first: String,
    /// When a message last stated it.
    last: String,
}

/// A row of [`histories`].
#[derive(sqlx::FromRow)]
struct StatedRow {
    of: Uuid,
    merged_from: Option<Uuid>,
    shown: bool,
    demographics: String,
    first: String,
    last: String,
}

/// Returns whether a pair with `evidence` waits because a name does not tell.
fn rests_on_a_name(evidence: &Evidence) -> bool {
    let mut conflicts = evidence.conflicts.iter();
    conflicts.any(|one| one == "unnamed" || one == "number_alone")
}

/// Writes into `candidate`, of the records `a` and `b`, and into the pairs `beside` it the names
/// from before, and a third child where the open question `waits` on one. Returns the persons
/// that it shows something of beside those the document names.
///
/// # Errors
///
/// Returns [`OperatorError`] when the store cannot be read or a stored value does not read.
pub(super) async fn tell(
    connection: &mut PgConnection,
    candidate: &mut Candidate,
    (a, b): (Shown, Shown),
    beside: &[Beside],
    waits: bool,
) -> Result<BTreeSet<Uuid>, OperatorError> {
    let asked = rests_on_a_name(&candidate.evidence);
    let mut records = vec![a, b];
    let named = beside.iter().filter(|one| rests_on_a_name(&one.evidence));
    records.extend(named.map(|one| one.record));
    let mut seen = BTreeSet::new();
    if !asked && records.len() == 2 {
        return Ok(seen);
    }
    let histories = histories(connection, &records).await?;
    let of = |record: Shown| {
        histories
            .get(&record.0)
            .ok_or(OperatorError::Unadmitted("record without its version"))
    };
    let (first, second) = (of(a)?, of(b)?);
    if asked {
        candidate.a.before = former(first, &second.now, &mut seen);
        candidate.b.before = former(second, &first.now, &mut seen);
    }
    for (one, other) in beside.iter().zip(&mut candidate.others) {
        if rests_on_a_name(&one.evidence) {
            let shared = if one.shares_a { first } else { second };
            other.before = former(of(one.record)?, &shared.now, &mut seen);
        }
    }
    let unnamed = candidate.evidence.conflicts.iter();
    if waits && unnamed.into_iter().any(|one| one == "unnamed") {
        let mut persons = vec![candidate.a.person.clone(), candidate.b.person.clone()];
        persons.extend(candidate.others.iter().map(|one| one.person.clone()));
        let found = third(connection, (a, &first.now), (b, &second.now), &persons).await?;
        candidate.another_child = (!found.is_empty()).then(|| AnotherChild {
            died: found.values().any(|died| *died),
        });
        seen.extend(found.into_keys());
    }
    Ok(seen)
}

/// Reads what each of `records` and every record merged into it stated.
async fn histories(
    connection: &mut PgConnection,
    records: &[Shown],
) -> Result<BTreeMap<Uuid, History>, OperatorError> {
    let ids: Vec<Uuid> = records.iter().map(|(record, _)| *record).collect();
    let (of, held): (Vec<Uuid>, Vec<Uuid>) = with_replaced(&mut *connection, &ids)
        .await?
        .into_iter()
        .unzip();
    let versions: BTreeMap<Uuid, i32> = records.iter().copied().collect();
    let shown: Vec<Option<i32>> = of
        .iter()
        .zip(&held)
        .map(|(of, held)| versions.get(of).copied().filter(|_| of == held))
        .collect();
    let rows: Vec<StatedRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT h.of, e.from_person AS merged_from,
                coalesce(bool_or(v.version = h.shown), false) AS shown,
                v.demographics::text AS demographics,
                to_char(min(v.received_at) AT TIME ZONE 'UTC', '{UTC}') AS first,
                to_char(max(v.received_at) AT TIME ZONE 'UTC', '{UTC}') AS last
         FROM unnest($1::uuid[], $2::uuid[], $3::integer[]) AS h (of, record, shown)
         JOIN pix.source_record_version v
           ON v.record_id = h.record AND (h.shown IS NULL OR v.version <= h.shown)
         LEFT JOIN LATERAL (
             SELECT e.from_person FROM pix.merge_effect e
             JOIN pix.source_record r ON r.id = e.record_id AND r.replaced_by = e.replaced_by
             WHERE e.record_id = h.record AND h.record <> h.of
             ORDER BY e.merge_id DESC LIMIT 1
         ) e ON true
         GROUP BY h.of, h.record, e.from_person, v.demographics
         ORDER BY h.of, first, last"
    )))
    .bind(&of)
    .bind(&held)
    .bind(&shown)
    .fetch_all(connection)
    .await?;
    let mut now: BTreeMap<Uuid, Patient> = BTreeMap::new();
    let mut stated: BTreeMap<Uuid, Vec<Stated>> = BTreeMap::new();
    for row in rows {
        let patient = patient(&row.demographics)?;
        if row.shown {
            now.insert(row.of, patient.clone());
        }
        stated.entry(row.of).or_default().push(Stated {
            merged_from: row.merged_from,
            patient,
            first: row.first,
            last: row.last,
        });
    }
    Ok(now
        .into_iter()
        .map(|(record, now)| {
            let stated = stated.remove(&record).unwrap_or_default();
            (record, History { now, stated })
        })
        .collect())
}

/// Returns `patient` with the names `kept` of it alone, as the matching reads it.
fn named(patient: &Patient, kept: impl Fn(&str) -> bool) -> Subject {
    let mut one = patient.clone();
    one.name.retain(|name| {
        let code = name.r#use.as_ref().and_then(|code| code.value.as_deref());
        kept(code.unwrap_or_default())
    });
    Subject::from_patient(&one, BTreeSet::new())
}

/// Returns the names `history` had that its record does not have now and `other` does, each once
/// with its days, and adds the earlier person of a merged record that had one to `seen`. A name
/// its Source calls `old` is one it does not have now.
fn former(history: &History, other: &Patient, seen: &mut BTreeSet<Uuid>) -> Vec<FormerName> {
    let now = named(&history.now, |code| code != "old");
    let other = Subject::from_patient(other, BTreeSet::new());
    let mut found: BTreeMap<String, FormerName> = BTreeMap::new();
    for stated in &history.stated {
        for name in &stated.patient.name {
            let mut one = stated.patient.clone();
            one.name = vec![name.clone()];
            let then = Subject::from_patient(&one, BTreeSet::new());
            let mut renamed = now.clone();
            renamed.was_called(&then.names);
            let same = conflict::shared_name(&then, &other, |_, _| true)
                || (then.stand_in && other.stand_in);
            let Some(written) = demographics::leading_name(&demographics::of(&one)) else {
                continue;
            };
            if renamed.once.is_empty() || !same {
                continue;
            }
            seen.extend(stated.merged_from);
            let entry = found.entry(written).or_insert_with_key(|name| FormerName {
                name: name.clone(),
                first: stated.first.clone(),
                last: stated.last.clone(),
            });
            if stated.first < entry.first {
                entry.first.clone_from(&stated.first);
            }
            if stated.last > entry.last {
                entry.last.clone_from(&stated.last);
            }
        }
    }
    let mut names: Vec<FormerName> = found.into_values().collect();
    names.sort_by(|one, next| one.first.cmp(&next.first));
    names
}

/// Returns the person of each child that is in none of `persons`, was born on the day of the two
/// records, carries or once carried a number one of them carries, is called otherwise and had the
/// name of the two before, with whether a death of it is known.
///
/// A child the steward kept from the record of another Source than its own is ruled out: the late
/// record is not about it. A child whose record was removed is not.
async fn third(
    connection: &mut PgConnection,
    (a, one): (Shown, &Patient),
    (b, two): (Shown, &Patient),
    persons: &[String],
) -> Result<BTreeMap<Uuid, bool>, OperatorError> {
    let day = one
        .birth_date
        .as_ref()
        .and_then(|date| date.value.as_deref());
    let rows: Vec<(Uuid, i32, Uuid)> = sqlx::query_as(
        "WITH RECURSIVE carrying (id) AS (
             SELECT DISTINCT c.record_id
             FROM pix.carried_identifier n
             JOIN pix.carried_identifier c
               ON c.domain_id = n.domain_id AND c.identifier_hmac = n.identifier_hmac
             WHERE ((n.record_id = $1 AND n.version = $2) OR (n.record_id = $3 AND n.version = $4))
               AND NOT EXISTS (
                   SELECT 1 FROM pix.shared_number s
                   WHERE s.domain_id = n.domain_id AND s.identifier_hmac = n.identifier_hmac)
         ), stands (id) AS (
             SELECT id FROM carrying
             UNION
             SELECT r.replaced_by FROM stands s
             JOIN pix.source_record r ON r.id = s.id AND r.replaced_by IS NOT NULL
         )
         SELECT r.id, r.head_version, latest.person_id
         FROM stands s
         JOIN pix.source_record r ON r.id = s.id AND r.replaced_by IS NULL
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         JOIN LATERAL (
             SELECT l.person_id FROM pix.link l WHERE l.record_id = r.id
             ORDER BY upper_inf(l.valid) DESC, lower(l.valid) DESC LIMIT 1
         ) latest ON true
         WHERE r.id NOT IN ($1, $3) AND v.demographics ->> 'birthDate' = $5
           AND latest.person_id::text <> ALL($6)
           AND NOT EXISTS (
               SELECT 1 FROM pix.candidate c
               JOIN pix.source_record o
                 ON o.id = CASE WHEN c.record_a = r.id THEN c.record_b ELSE c.record_a END
               WHERE c.status = 'not-a-match' AND o.id IN ($1, $3) AND o.domain_id <> r.domain_id
                 AND r.id IN (c.record_a, c.record_b))
         ORDER BY r.id",
    )
    .bind(a.0)
    .bind(a.1)
    .bind(b.0)
    .bind(b.1)
    .bind(day)
    .bind(persons)
    .fetch_all(&mut *connection)
    .await?;
    let mut found = BTreeMap::new();
    if rows.is_empty() {
        return Ok(found);
    }
    let records: Vec<Shown> = rows.iter().map(|(id, head, _)| (*id, *head)).collect();
    let histories = histories(connection, &records).await?;
    let subject = Subject::from_patient(one, BTreeSet::new());
    for (record, _, person) in rows {
        let Some(history) = histories.get(&record) else {
            continue;
        };
        let now = named(&history.now, |code| code != "old");
        // Nothing of a merged record is shown here, only that the child is there.
        let mut unshown = BTreeSet::new();
        let called = [one, two]
            .iter()
            .any(|two| !former(history, two, &mut unshown).is_empty());
        if called && conflict::otherwise_named(&now, &subject) {
            *found.entry(person).or_insert(false) |= reported(&history.now).is_some();
        }
    }
    Ok(found)
}
