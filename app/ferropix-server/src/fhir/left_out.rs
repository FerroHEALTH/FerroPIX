// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! What the FHIR face tells a Source of an identifier that does not find its
//! patient, of a link whose statement the store does not hold, of a security
//! label it does not keep, of an element whose value is not read and of a change of who
//! the patient is, in the answer to ITI-104 and to ITI-93.
//!
//! PIXm 3.1.0 §2:3.104.4.1.4 leaves the answer to FHIR R4, and PMIR 1.6.0
//! §2:3.93.4.2.2 the outcome to `MessageHeader.response`: an issue of severity
//! `warning` beside the success is our own design ([`crate::feed::untaken`]).

use std::borrow::Cow;

use fhir_types::r4::patient::{Patient, PatientDeceased, PatientLink};
use fhir_types::r4::reference::Reference;
use ihe_iti::outcome::IssueType;
use url::Url;

use crate::feed::Applied;
use crate::feed::known::Known;
use crate::feed::untaken::Why;
use crate::fhir::registry::{Surviving, surviving_id};
use crate::matching::features::{Born, Changed};
use crate::matching::unread;
use crate::pdqm::PdqError;
use crate::pdqm::patient::persons;
use crate::store::identifier::Rule;
use crate::store::record::in_use;
use crate::store::{Store, StoreError, demographics, xref};

/// Returns the issue type and the diagnostics of `why`, which quote nothing.
pub(super) const fn words(why: Why) -> (IssueType, &'static str) {
    match why {
        Why::Unnamed => (
            IssueType::Required,
            "the identifier is not stored: it has no system or no value",
        ),
        Why::UnknownDomain => (
            IssueType::CodeInvalid,
            "the identifier is not stored: its system names no domain in use here",
        ),
        Why::NotFed => (
            IssueType::BusinessRule,
            "the patient is not found by this identifier unless it was fed or merged on its own: a message feeds one identifier of the Source's domain",
        ),
        Why::Over => (
            IssueType::BusinessRule,
            "the identifier is not stored: its use is old or its period is over",
        ),
        Why::Ended => (
            IssueType::BusinessRule,
            "the patient is not found by this identifier any more: its use is old or its period is over; the record is kept",
        ),
        Why::Older => (
            IssueType::BusinessRule,
            "the period is not stored: a later message stated another one for this identifier",
        ),
        Why::Before => (
            IssueType::BusinessRule,
            "the period is not stored: it ended before the first day held of this identifier; if that first day is wrong, send the right one alone, and then the last day",
        ),
        Why::Unordered => (
            IssueType::BusinessRule,
            "the period is not stored: another one is held, and it is not known which is the later one; if this one is right, send the patient again with it",
        ),
        Why::Lifted => (
            IssueType::BusinessRule,
            "the last day sent before is taken away: this message states the identifier without one; if the identifier does end, send the patient again with the last day",
        ),
        Why::Replaced(_) => (
            IssueType::BusinessRule,
            "the last day held of this identifier is replaced by the one of this message, and it is not known which is the later one; if the day held was right, send the patient again with it",
        ),
        Why::KnownDays => (
            IssueType::BusinessRule,
            "the period is not stored: the patient held has no given name or no full birth date, so this message is taken as one that repeats them and stores nothing; to store it, remove this identifier, then send the patient again with the first day in Patient.identifier.period; when it was another patient's before, it cannot be removed and no message stores this",
        ),
        Why::Known => (
            IssueType::BusinessRule,
            "the identifier or its period is not stored: the patient held has no given name or no full birth date, so this message is taken as one that repeats them and stores nothing; to store it, remove the identifier the message feeds, then send the patient again with the first day of that one in its period; when it was another patient's before, it cannot be removed and no message stores this",
        ),
        Why::PassedOn => (
            IssueType::BusinessRule,
            "another patient had this identifier, and this message began a new patient; if it is the same person, let a steward join the two; to keep one patient from the start, list the identifier twice, with the period it had and with its new one",
        ),
        Why::Early => (
            IssueType::BusinessRule,
            "the identifier is not given to the surviving record: its period has not begun; send the surviving patient with it",
        ),
        Why::Declined => (
            IssueType::BusinessRule,
            "an identifier of the subsumed patient is not given to the surviving record: a person has one of its domain, and the surviving patient has another or the message names two",
        ),
        Why::Dropped => (
            IssueType::BusinessRule,
            "this record no longer holds an identifier of a patient merged into it: the message does not list it; if it is the patient's, send the patient again with it",
        ),
    }
}

/// Returns what [`words`] does, with the last day that another one replaced, which the Source
/// of the identifier sent itself.
pub(super) fn words_with_day(why: Why) -> (IssueType, Cow<'static, str>) {
    let (issue, text) = words(why);
    let text = match why {
        Why::Replaced(day) => Cow::from(format!("{text}: {day}")),
        _ => Cow::from(text),
    };
    (issue, text)
}

/// What a `replaces` link is told whose two patients are not one person.
const MERGES_NOTHING: (IssueType, &str) = (
    IssueType::NotSupported,
    "the link is not stored and merges nothing: two patients are merged by a link of type replaced-by on the one that is replaced",
);

/// What a `refer` or `seealso` link is told that names no record of the person.
const NOT_STORED: (IssueType, &str) = (
    IssueType::NotSupported,
    "the link is not stored: what it names is no record of this patient here, and no reference to a RelatedPerson that a seealso link keeps",
);

/// What a `seealso` link is told whose relative reference names a related person of no server.
const RELATIVE: (IssueType, &str) = (
    IssueType::NotSupported,
    "the link is not stored: its reference is relative, and nothing says which server holds the RelatedPerson; send the full http or https URL of the RelatedPerson",
);

/// What a `seealso` link is told that names a related person at FerroPIX itself.
const AT_THIS_SERVER: (IssueType, &str) = (
    IssueType::NotSupported,
    "the link is not stored: its reference names a RelatedPerson at FerroPIX, which holds none; send the full http or https URL of the RelatedPerson at the server that holds it",
);

/// What a link to a related person is told of which the reference alone is kept.
const REFERENCE_ALONE: (IssueType, &str) = (
    IssueType::NotSupported,
    "the link is stored with its reference alone: what it says beside it of the related person, such as an identifier or a name, is not stored",
);

/// What a security label is told that the store does not keep. It names no label,
/// since one can tell the illness it is to protect.
pub(super) const LABEL: (IssueType, &str) = (
    IssueType::NotSupported,
    "a security label is not stored: one code of HL7 v3 Confidentiality is kept, the strictest, and no label of another kind; do not rely on this server to act on it",
);

/// What `Patient.active` `false` is told while the person is served as active.
pub(super) const STILL_ACTIVE: (IssueType, &str) = (
    IssueType::BusinessRule,
    "the patient is served with active true: another record of the patient is not called inactive; this record is kept, and is found as before; remove it if it was made in error",
);

/// What a Source that says that the patient lives is told while another one's death is shown.
pub(super) const SERVED_DEAD: (IssueType, &str) = (
    IssueType::BusinessRule,
    "the patient still counts as dead: another source states a death; what this message states is kept; ask that source to send Patient.deceasedBoolean false if the patient lives",
);

/// Returns the place in the `patient` of each thing beside the identifiers, links and labels that its
/// message, which did `applied`, is warned of, with what its Source is told.
pub(super) fn warned(
    patient: &Patient,
    applied: &Applied,
) -> impl Iterator<Item = (&'static str, (IssueType, &'static str))> {
    not_read(patient)
        .chain(changed(applied.changed))
        .chain(known(applied.known))
        .chain(still_dead(applied.still_dead))
}

/// Returns the place in the `Patient` of a death that stays, with what the
/// Source of a message that says nothing of it is told.
fn still_dead(still_dead: bool) -> Option<(&'static str, (IssueType, &'static str))> {
    let text = "the patient still counts as dead: the message does not state the death that is held, and that does not end it; if the patient lives, send Patient.deceasedBoolean false";
    still_dead.then_some(("Patient.deceased", (IssueType::BusinessRule, text)))
}

/// Returns the place in the `Patient` of each thing beside the identifiers that a message taken
/// as `known` states and that is not stored, with what its Source is told of it.
fn known(known: Option<Known>) -> impl Iterator<Item = (&'static str, (IssueType, &'static str))> {
    let death = known.is_some_and(|known| known.death).then_some((
        "Patient.deceased",
        "whether the patient died is not stored as this message states it: the patient held has no given name or no full birth date, so the message is taken as one that repeats them and stores nothing; to store it, remove the identifier, then send the patient again with the first day in Patient.identifier.period; when it was another patient's before, it cannot be removed and no message stores this",
    ));
    let label = known.is_some_and(|known| known.confidentiality).then_some((
        "Patient.meta.security",
        "the confidentiality is not stored: the patient held has no given name or no full birth date, so this message is taken as one that repeats them and stores nothing; to store it, remove the identifier, then send the patient again with the first day in Patient.identifier.period; when it was another patient's before, it cannot be removed and no message stores this",
    ));
    death
        .into_iter()
        .chain(label)
        .map(|(place, text)| (place, (IssueType::BusinessRule, text)))
}

/// Returns the place in the `Patient` of each thing that says who the patient is and that
/// a message `changed`, with what its Source is told of it.
fn changed(changed: Changed) -> impl Iterator<Item = (&'static str, (IssueType, &'static str))> {
    let given = changed.given.then_some((
        "Patient.name",
        "the given name of this record was changed: if the message is about another patient, it was written over the one who had the identifier; check the identifier, send that patient again, and this one under their own identifier",
    ));
    // A changed given name is told at the same place, and says the same.
    let family = (changed.born == Born::WithFamily && !changed.given).then_some((
        "Patient.name",
        "the family name and the birth date of this record were changed together: if the message is about another patient, it was written over the one who had the identifier; check the identifier, send that patient again, and this one under their own identifier",
    ));
    let born = (changed.born != Born::Kept).then_some((
        "Patient.birthDate",
        "the birth date of this record was changed: if the message is about another patient, it was written over the one who had the identifier; check the identifier, send that patient again, and this one under their own identifier",
    ));
    given
        .into_iter()
        .chain(family)
        .chain(born)
        .map(|(place, text)| (place, (IssueType::BusinessRule, text)))
}

/// Whether `patient`, which its Source calls inactive with no link that replaces it,
/// is served as active after `applied`.
///
/// FHIR R4 `Patient.active` is a modifier element, so a Source that says the record is
/// not to be used is told when a reader still sees an active one.
pub(super) async fn still_active(store: &Store, applied: &Applied, patient: &Patient) -> bool {
    let inactive = patient.active.as_ref().and_then(|active| active.value) == Some(false);
    let replaced = |link: &PatientLink| link.r#type.value.as_deref() == Some("replaced-by");
    let Some(person) = applied.person else {
        return false;
    };
    if !inactive || patient.link.iter().any(replaced) {
        return false;
    }
    let served: Result<Option<Option<bool>>, sqlx::Error> =
        sqlx::query_scalar("SELECT active FROM pix.person_served WHERE person_id = $1")
            .bind(person.uuid())
            .fetch_optional(store.pool())
            .await;
    // NOTE: no specification governs this: our own design; the change is committed, so a store
    // that cannot be read is told as one that serves the patient as active.
    match served {
        Ok(served) => served.flatten().unwrap_or(true),
        Err(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "whether a patient called inactive is served as active could not be read");
            true
        }
    }
}

/// Whether `patient`, of whom its Source says that they live, is served as dead after `applied`,
/// since another Source states a death. A death its own record holds is none of these: the feed
/// answers for that one.
///
/// FHIR R4 `Patient.deceased[x]` is a modifier element, so the Source is told.
pub(super) async fn served_dead(store: &Store, applied: &Applied, patient: &Patient) -> bool {
    let lives = matches!(
        &patient.deceased,
        Some(PatientDeceased::Boolean(flag)) if flag.value == Some(false)
    );
    let Some(person) = applied.person.filter(|_| lives) else {
        return false;
    };
    let record = applied.record.uuid();
    let dead: Result<Option<bool>, sqlx::Error> = sqlx::query_scalar(
        "SELECT (s.deceased IS NOT NULL OR pix.death(v.demographics) IS NOT NULL)
                AND NOT EXISTS (
                    SELECT 1 FROM pix.source_record o
                    JOIN pix.source_record_version h
                      ON h.record_id = o.id AND h.version = o.head_version
                    WHERE o.id = $2 AND pix.death(h.demographics) IS NOT NULL)
         FROM pix.person_served s
         JOIN pix.source_record r ON r.id = s.record_id
         JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version
         WHERE s.person_id = $1",
    )
    .bind(person.uuid())
    .bind(record)
    .fetch_optional(store.pool())
    .await;
    // NOTE: no specification governs this: our own design; the change is committed, so a store
    // that cannot be read is told as one that serves the patient as dead.
    match dead {
        Ok(dead) => dead.unwrap_or(false),
        Err(error) => {
            tracing::error!(error = %ferrohealth_server::run::chain(&error), "whether a patient said to live is served as dead could not be read");
            true
        }
    }
}

/// What a multiple birth is told that is not read.
const BIRTH_UNREAD: (IssueType, &str) = (
    IssueType::Value,
    "Patient.multipleBirth is not read: it has no value or no order from 1 to 65535; this record may wait for a data steward instead of joining another; send true, false or the order, or leave the element out or give the data-absent-reason unknown when you do not know",
);

/// What an administrative gender is told that is not read.
const GENDER_UNREAD: (IssueType, &str) = (
    IssueType::Value,
    "Patient.gender is not read: it has no value; this record may wait for a data steward instead of joining one that states a gender; send a code of administrative-gender, or leave the element out or give the data-absent-reason unknown when you do not know",
);

/// Returns each element of `patient` whose value is not read, with its issue type and
/// diagnostics ([`crate::matching::unread`]).
fn not_read(patient: &Patient) -> impl Iterator<Item = (&'static str, (IssueType, &'static str))> {
    let birth = unread::birth_in(patient).then_some(("Patient.multipleBirth", BIRTH_UNREAD));
    let gender = unread::sex_in(patient).then_some(("Patient.gender", GENDER_UNREAD));
    birth.into_iter().chain(gender)
}

/// Returns the place, from `0`, of each link of `patient` whose statement the
/// store does not hold, with its issue type and diagnostics.
///
/// `applied` is what became of the change and `base` the FHIR base. A
/// `replaced-by` link is the merge itself. Each other type says that another
/// record is of the same patient (FHIR R4 Patient §8.1.4), which the store holds
/// when that record is of the same person. A `seealso` link to a related
/// person is stored by its reference ([`demographics::related`]).
pub(super) async fn unused_links(
    store: &Store,
    base: &Url,
    applied: &Applied,
    patient: &Patient,
) -> Vec<(usize, (IssueType, &'static str))> {
    let mut unused = Vec::new();
    for (place, link) in patient.link.iter().enumerate() {
        let words = match link.r#type.value.as_deref() {
            Some("replaced-by") => continue,
            Some("replaces") => MERGES_NOTHING,
            Some("seealso") if names_relative(link) => RELATIVE,
            Some("seealso") if demographics::is_own(link, base) => AT_THIS_SERVER,
            _ => NOT_STORED,
        };
        if words != AT_THIS_SERVER
            && let Some(kept) = demographics::related(link)
        {
            let mut said = link.clone();
            said.other.r#type = None;
            if said != kept {
                unused.push((place, REFERENCE_ALONE));
            }
            continue;
        }
        // NOTE: no specification governs this: our own design; the change is committed, so a link
        // the store cannot be read for is told as not stored, and the message stays a success.
        let held = match same_person(store, base, applied, &link.other).await {
            Ok(held) => held,
            Err(error) => {
                tracing::error!(error = %ferrohealth_server::run::chain(&error), "the record a link of an applied message names could not be read");
                false
            }
        };
        if !held {
            unused.push((place, words));
        }
    }
    unused
}

/// Whether `link` names a related person by a relative reference.
fn names_relative(link: &PatientLink) -> bool {
    let reference = link.other.reference.as_ref();
    reference
        .and_then(|reference| reference.value.as_deref())
        .is_some_and(|reference| reference.starts_with("RelatedPerson/"))
}

/// Whether `other`, an identifier or a `Patient` of this server, names the person
/// the change `applied` is in.
async fn same_person(
    store: &Store,
    base: &Url,
    applied: &Applied,
    other: &Reference,
) -> Result<bool, PdqError> {
    let Some(person) = applied.person else {
        return Ok(false);
    };
    let mut connection = store.pool().acquire().await.map_err(StoreError::from)?;
    let mut named = Vec::new();
    if let Some(reference) = other.reference.as_ref().and_then(|r| r.value.as_deref())
        && let Surviving::Held(id) = surviving_id(base, reference)
    {
        named.push(id.uuid());
    }
    if let Some(identifier) = &other.identifier
        && let Some(system) = identifier.system.as_ref().and_then(|s| s.value.as_deref())
        && let Some(value) = identifier.value.as_ref().and_then(|v| v.value.as_deref())
        && let Some(domains) = &applied.domains
        && let Some(domain) = in_use(&domains.list, system)
        && let Ok(value) = Rule::of(system).normalise(value)
    {
        let domain = domain.id.uuid();
        let hmac = store.sealer().hmac(domain, &value);
        named.extend(xref::persons(&mut connection, domain, &hmac).await?);
    }
    if named.is_empty() {
        return Ok(false);
    }
    named.push(person.uuid());
    let held = persons(&mut connection, &named).await?;
    let mut active = named.iter().map(|id| {
        held.get(id)
            .map(|person| person.survivor.unwrap_or(person.id))
    });
    let first = active.next().flatten();
    Ok(first.is_some() && active.all(|other| other == first))
}
