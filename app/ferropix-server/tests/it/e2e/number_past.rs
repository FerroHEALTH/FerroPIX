// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whose a message is that changes who the patient under a number is, and what a number
//! with a past asks of it, behind `FERROPIX_E2E`: each order of messages over ITI-104 and
//! over ITI-8 (#1414, #1416, #1418, #1419, #1427). No specification governs this: our own
//! design. Every name, date and identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use std::collections::BTreeSet;

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::store::Store;
use ferropix_testkit::containers::e2e_enabled;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::Method;
use serde_json::{Value, json};

use super::decisions::{body, candidate, decide, queue};
use super::feeds::condition;
use super::hl7v2::left_out::told;
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::new_year::{Clock, at};
use super::pixm::Harness;
use super::told::warned;
use super::{BSN_SYSTEM, bsn};

/// How a message is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Face {
    /// As an ITI-104 revision.
    Fhir,
    /// As an ITI-8 message.
    V2,
}

pub(super) const FACES: [Face; 2] = [Face::Fhir, Face::V2];

/// A message about one patient under the number at `0`, or under one the hospital gave.
#[derive(Debug, Clone, Copy)]
pub(super) struct Message {
    /// Whether the number is the hospital's own, of a `local` domain.
    local: bool,
    /// The family name.
    family: &'static str,
    /// The given names, `^` between two.
    given: &'static str,
    /// The use of the name as FHIR R4 has it, empty when it is not stated.
    named: &'static str,
    /// The birth date, `YYYY-MM-DD` or less of it.
    born: &'static str,
    /// The sex, as FHIR R4 has it.
    sex: &'static str,
    /// The national number stated beside the hospital's own.
    national: Option<usize>,
    /// Whether it says that the patient died.
    dead: bool,
    /// The first and the last day of the number, each empty when it is not stated.
    days: (&'static str, &'static str),
}

/// Mira, whose number has no period.
pub(super) const MIRA: Message = Message {
    local: false,
    family: "Zandvliet",
    given: "Mira",
    named: "",
    born: "1950-01-02",
    sex: "female",
    national: None,
    dead: false,
    days: ("", ""),
};

/// Ilse, whose number has no period.
pub(super) const ILSE: Message = Message {
    local: false,
    family: "Verschuur",
    given: "Ilse",
    named: "",
    born: "1950-11-30",
    sex: "female",
    national: None,
    dead: false,
    days: ("", ""),
};

impl Message {
    /// The message with the first and the last day `days`.
    const fn on(self, days: (&'static str, &'static str)) -> Self {
        Self { days, ..self }
    }

    /// The message under the hospital's own number.
    pub(super) const fn local(self) -> Self {
        Self {
            local: true,
            ..self
        }
    }

    /// The system and the value of the number.
    fn number(self) -> (&'static str, String) {
        if self.local {
            (HOSPITAL_DOMAIN, "H-1".to_owned())
        } else {
            (BSN_SYSTEM, bsn(0).expose().to_owned())
        }
    }

    /// The message with the given name `given`.
    pub(super) const fn given(self, given: &'static str) -> Self {
        Self { given, ..self }
    }

    /// The message with its name marked as one of the use `named`.
    pub(super) const fn named(self, named: &'static str) -> Self {
        Self { named, ..self }
    }

    /// The message with the family name `family`.
    pub(super) const fn family(self, family: &'static str) -> Self {
        Self { family, ..self }
    }

    /// The message with the birth date `born`.
    pub(super) const fn born(self, born: &'static str) -> Self {
        Self { born, ..self }
    }

    /// The message with the sex `sex`.
    pub(super) const fn sex(self, sex: &'static str) -> Self {
        Self { sex, ..self }
    }

    /// The message with the national number at `index` beside its own.
    pub(super) const fn national(self, index: usize) -> Self {
        Self {
            national: Some(index),
            ..self
        }
    }

    /// The message that says that the patient died as well.
    pub(super) const fn died(self) -> Self {
        Self { dead: true, ..self }
    }

    /// The `Patient` that states it.
    pub(super) fn patient(self) -> Value {
        let (system, value) = self.number();
        let mut number = json!({"system": system, "value": value});
        for (name, day) in [("start", self.days.0), ("end", self.days.1)] {
            if !day.is_empty() {
                number["period"][name] = json!(day);
            }
        }
        let national = self
            .national
            .map(|index| json!({"system": BSN_SYSTEM, "value": bsn(index).expose()}));
        let numbers: Vec<Value> = [number].into_iter().chain(national).collect();
        let mut name = json!({"family": self.family});
        if !self.given.is_empty() {
            name["given"] = self.given.split('^').collect();
        }
        if !self.named.is_empty() {
            name["use"] = json!(self.named);
        }
        let mut patient = json!({
            "resourceType": "Patient",
            "identifier": numbers,
            "name": [name],
            "gender": self.sex,
            "birthDate": self.born
        });
        if self.dead {
            patient["deceasedBoolean"] = json!(true);
        }
        patient
    }

    /// The ADT^A08 `control` that states it.
    pub(super) fn adt(self, control: &str) -> String {
        let digits = |day: &str| day.replace('-', "");
        let (first, last) = (digits(self.days.0), digits(self.days.1));
        let own = if self.local {
            "H-1^^^&2.999.1.1&ISO".to_owned()
        } else {
            bsn_cx(0)
        };
        let number = format!("{own}^^^{first}^{last}");
        let national = self.national.map(|index| format!("~{}", bsn_cx(index)));
        let number = format!(
            "{}{}",
            number.trim_end_matches('^'),
            national.unwrap_or_default()
        );
        // HL7 table 0200, as the v2-to-FHIR guide maps it to the use of a name.
        let named = match self.named {
            "temp" => "TEMP",
            "anonymous" => "MSK",
            _ => "L",
        };
        let sex = if self.sex == "male" { "|M" } else { "|F" };
        // PID-30, the death indicator, behind the sex of PID-8.
        let died = if self.dead {
            format!("{}Y", "|".repeat(22))
        } else {
            String::new()
        };
        let sender = if self.local {
            "|ADT|EAST|"
        } else {
            "|REGISTRY|CITY|"
        };
        // XPN-7 says what the name is, behind the given names of XPN-2 and XPN-3.
        let second = 5 - self.given.matches('^').count();
        adt("A08", control, &number, 0, &digits(self.born))
            .replacen("|F\rPV1", &format!("{sex}{died}\rPV1"), 1)
            .replacen("|ADT|EAST|", sender, 1)
            .replacen(
                "Proefsma^Ada^^^^^L",
                &format!(
                    "{}^{}{}{named}",
                    self.family,
                    self.given,
                    "^".repeat(second)
                ),
                1,
            )
    }
}

/// The code of the refusal `outcome`: the one coding of its one issue, in the system the
/// site serves.
fn coded(outcome: &Value) -> String {
    let coding = &outcome["issue"][0]["details"]["coding"];
    assert_eq!(
        json!([{
            "system": "https://ferropix.eu/fhir/CodeSystem/feed-refusal",
            "code": coding[0]["code"]
        }]),
        *coding,
        "{outcome}"
    );
    coding[0]["code"].as_str().unwrap_or_default().to_owned()
}

/// The code of ERR-5 of `answer`, empty when it has none.
fn applied_code(answer: &str) -> String {
    let err = answer
        .split('\r')
        .find(|segment| segment.starts_with("ERR|"));
    let field = err
        .and_then(|err| err.split('|').nth(5))
        .unwrap_or_default();
    let code = field.strip_suffix("^^99PIX");
    assert!(code.is_some() || field.is_empty(), "{answer}");
    code.unwrap_or_default().to_owned()
}

/// A last day alone that no clock has reached.
const AHEAD: (&str, &str) = ("", "2999-12-31");

/// The same day once it is over ([`Sent::new_year`]).
const OVER: (&str, &str) = ("", "2020-12-31");

/// A server that takes both, and how many messages it was sent.
pub(super) struct Sent {
    pub(super) v2: V2,
    face: Face,
    count: usize,
    /// The code of the message refused last, empty when it had none.
    refusal: String,
}

impl Sent {
    /// Starts one that is sent its messages over `face`.
    pub(super) async fn start(face: Face) -> Self {
        let v2 = Box::pin(V2::start(Cursors::default())).await;
        Self {
            v2,
            face,
            count: 0,
            refusal: String::new(),
        }
    }

    /// Sends `message`, and returns the fields its Source is warned at, or `None` when it
    /// is refused.
    pub(super) async fn send(&mut self, message: Message) -> Option<BTreeSet<&'static str>> {
        self.count += 1;
        let places: Vec<String> = match self.face {
            Face::Fhir => {
                let body = serde_json::from_value(message.patient()).expect("a patient");
                let (system, value) = message.number();
                let answer = self.v2.pix.feed(system, &value, &body).await;
                if !answer.status.is_success() {
                    assert_eq!(422, answer.status.as_u16(), "{}", answer.body);
                    self.refusal = coded(&answer.json());
                    return None;
                }
                let warnings = warned(&answer.json()["issue"]);
                warnings.into_iter().map(|(place, _)| place).collect()
            }
            Face::V2 => {
                let control = format!("P-{}", self.count);
                let answer = self.v2.send(&message.adt(&control)).await;
                self.refusal = applied_code(&answer);
                // Kept for a data steward: nothing of it is in the index yet (#1428).
                if answer.contains("kept for a data steward") {
                    assert_eq!("AA", code(&answer), "{answer}");
                    assert!(answer.contains("|W|"), "{answer}");
                    return None;
                }
                if code(&answer) != "AA" {
                    assert_eq!("AE", code(&answer), "{answer}");
                    return None;
                }
                told(&answer).into_iter().map(|[place, ..]| place).collect()
            }
        };
        let field = |place: &String| match place.as_str() {
            "Patient.name" | "PID^1^5" => "name",
            "Patient.birthDate" | "PID^1^7" => "birth date",
            _ => "number",
        };
        Some(places.iter().map(field).collect())
    }

    /// Sends `message`, which is taken with a warning at each of `fields`.
    pub(super) async fn taken(&mut self, message: Message, fields: &[&'static str]) {
        let told = self.send(message).await;
        let fields = fields.iter().copied().collect();
        assert_eq!(Some(fields), told, "{:?}: P-{}", self.face, self.count);
    }

    /// Sends `message`, which is not applied and changes nothing.
    pub(super) async fn refused(&mut self, message: Message) {
        let before = self.held().await;
        let told = self.send(message).await;
        assert_eq!(None, told, "{:?}: P-{}", self.face, self.count);
        assert_eq!(before, self.held().await, "{:?}", self.face);
    }

    /// Sends `message`, which is not applied, for the reason `code` names.
    pub(super) async fn refused_for(&mut self, message: Message, code: &str) {
        self.refused(message).await;
        assert_eq!(code, self.refusal, "{:?}: P-{}", self.face, self.count);
    }

    /// The store of the server under test.
    pub(super) fn store(&self) -> &Store {
        &self.v2.pix.store
    }

    /// The server that takes ITI-104.
    pub(super) const fn pix(&self) -> &Harness {
        &self.v2.pix
    }

    /// Sends the HL7 v2 message `text`, which is kept for a steward.
    pub(super) async fn waits(&self, text: &str) {
        let answer = self.v2.send(text).await;
        assert_eq!("AA", code(&answer), "{answer}");
        assert!(answer.contains("kept for a data steward"), "{answer}");
    }

    /// Sends the HL7 v2 message `text`, which is taken.
    pub(super) async fn takes(&self, text: &str) {
        let answer = self.v2.send(text).await;
        assert_eq!("AA", code(&answer), "{answer}");
        assert!(!answer.contains("kept for a data steward"), "{answer}");
    }

    /// Moves the clock of the store to `moment`.
    async fn clock(&self, moment: &str) {
        Clock::of(&self.v2.pix).to(at(moment)).await;
    }

    /// Moves the clock past the last day [`AHEAD`], which is [`OVER`] from then on.
    async fn new_year(&self) {
        self.clock("3000-01-02T00:30:00Z").await;
        sqlx::query(
            "UPDATE pix.source_record SET own_period = replace(own_period, '2999', '2020')",
        )
        .execute(self.v2.pix.store.pool())
        .await
        .expect("the day is over");
    }

    /// Removes the number of `message`, which ITI-104 alone can.
    pub(super) async fn remove(&self, message: Message) {
        let pix = &self.v2.pix;
        let (system, value) = message.number();
        let uri = format!("/fhir/Patient?{}", condition(system, &value));
        let source = pix.source();
        let answer = pix
            .send(Method::DELETE, &uri, Some(&source), &[], None)
            .await;
        assert!(answer.status.is_success(), "{}", answer.body);
    }

    /// The given name, the family name and the birth date each record holds, and whether
    /// the number is its key.
    async fn held(&self) -> BTreeSet<(String, String, String, bool)> {
        let rows: Vec<(String, String, String, bool)> = sqlx::query_as(
            "SELECT (SELECT coalesce(string_agg(one.given, '^' ORDER BY one.at), '')
                     FROM jsonb_array_elements_text(v.demographics #> '{name,0,given}')
                          WITH ORDINALITY AS one (given, at)),
                    v.demographics #>> '{name,0,family}', v.demographics ->> 'birthDate',
                    r.former = 0
             FROM pix.source_record r
             JOIN pix.source_record_version v ON v.record_id = r.id AND v.version = r.head_version",
        )
        .fetch_all(self.v2.pix.store.pool())
        .await
        .expect("the records read");
        rows.into_iter().collect()
    }

    /// Holds that the patient of `message` has the number now, among `records` records.
    pub(super) async fn has(&self, message: Message, records: usize) {
        let held = self.held().await;
        let text = |text: &str| text.to_owned();
        let (given, family) = (text(message.given), text(message.family));
        let row = (given, family, text(message.born), true);
        assert!(held.contains(&row), "{:?}: {row:?} in {held:?}", self.face);
        assert_eq!(records, held.len(), "{:?}: {held:?}", self.face);
    }

    /// What the audit records of the changes say.
    async fn described(&self) -> Vec<String> {
        let mut found = Vec::new();
        let records: Vec<Value> = match self.face {
            Face::Fhir => {
                let texts = self.v2.pix.audit_texts().await;
                let read = |text: &String| serde_json::from_str(text).expect("JSON");
                texts.iter().map(read).collect()
            }
            Face::V2 => self.v2.records().await,
        };
        for record in records {
            found.extend(record["outcomeDesc"].as_str().map(str::to_owned));
        }
        found
    }
}

#[tokio::test]
async fn another_given_name_with_another_birth_date_of_one_year_is_another_patient() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.refused(ILSE).await;
        sent.refused(ILSE.born("1950-11")).await;
        sent.refused(ILSE.born("1950-01-03")).await;
        sent.has(MIRA, 1).await;
        // Each to the precision both state.
        sent.taken(MIRA.born("1950-01"), &[]).await;
        sent.refused(ILSE.born("1950-11-30")).await;
        sent.refused(ILSE.born("1950-11")).await;
        sent.taken(MIRA.given("Milou").born("1950-01-20"), &["name"])
            .await;
    }
}

#[tokio::test]
async fn one_correction_at_a_time_is_taken_as_before() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.taken(MIRA.born("1950-01-20"), &[]).await;
        sent.taken(MIRA, &[]).await;
        sent.taken(MIRA.given("Mirabel"), &["name"]).await;
        sent.taken(MIRA, &["name"]).await;
        sent.taken(MIRA.born("1959-01-02"), &["birth date"]).await;
        sent.taken(MIRA, &["birth date"]).await;
        sent.taken(MIRA.family("Verschuur"), &[]).await;
        sent.has(MIRA.family("Verschuur"), 1).await;
    }
}

#[tokio::test]
async fn another_family_name_with_another_birth_date_is_stored_and_told() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        let other = MIRA.family("Verschuur").born("1950-11-30");
        sent.taken(other, &["name", "birth date"]).await;
        sent.has(other, 1).await;
        let described = sent.described().await;
        let [one] = described.as_slice() else {
            panic!("{face:?}: one record says so: {described:?}");
        };
        assert!(
            one.starts_with("family name and birth date of Patient/"),
            "{face:?}: {one}"
        );
        for value in ["Verschuur", "Zandvliet", "1950"] {
            assert!(!one.contains(value), "{face:?}: no value is recorded");
        }
    }
}

#[tokio::test]
async fn a_message_from_before_a_correction_is_not_written_over_who_began_on_one_day() {
    if !e2e_enabled() {
        return;
    }
    let first = ("2020-02-01", "");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        // Her birth date was corrected, and then she was found to be the wrong person.
        sent.taken(MIRA.on(first), &[]).await;
        sent.taken(MIRA.born("1950-01-20").on(first), &[]).await;
        sent.remove(MIRA).await;
        sent.taken(ILSE.given("Mira").on(first), &[]).await;
        sent.refused(MIRA.on(first)).await;
        sent.has(ILSE.given("Mira"), 2).await;
        // She who has it now is corrected with her first day.
        let corrected = ILSE.given("Mira").born("1950-11-13").on(first);
        sent.taken(corrected, &[]).await;
        sent.has(corrected, 2).await;
    }
}

#[tokio::test]
async fn the_next_patient_is_not_written_over_a_second_record_of_the_former_one() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for joined in [false, true] {
            let mut sent = Sent::start(face).await;
            sent.taken(MIRA.on(("2019-01-01", "2020-01-31")), &["number"])
                .await;
            let married = MIRA.family("Hoekstra");
            sent.taken(married, &["number"]).await;
            sent.has(married, 2).await;
            if joined {
                let waiting = queue(&sent.v2.pix, "").await;
                let pair = candidate(&sent.v2.pix, &waiting.rows[0].id).await;
                let link = body("link", &pair, "");
                let answer = decide(&sent.v2.pix, &pair.id, &link).await;
                assert!(answer.status.is_success(), "{}", answer.body);
            }
            let next = ILSE.given("Mira").on(("2020-02-01", ""));
            sent.refused(next).await;
            // What the refusal says: the one who has it now, unchanged with the first day,
            // and then the change.
            let known = married.on(("2020-02-01", ""));
            sent.taken(known, &[]).await;
            sent.taken(known.family("Verschuur"), &[]).await;
            // The next patient, once the last day of the one before was sent.
            let over = known.family("Verschuur").on(("2020-02-01", "2021-01-31"));
            sent.taken(over, &["number"]).await;
            let next = next.on(("2021-02-01", ""));
            sent.taken(next, &["number"]).await;
            sent.has(next, 3).await;
        }
    }
}

#[tokio::test]
async fn a_late_message_after_a_removal_does_not_open_the_number_to_the_next_patient() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.remove(MIRA).await;
        sent.taken(MIRA, &[]).await;
        let next = ILSE.given("Mira");
        sent.refused(next).await;
        sent.refused(next.on(("2020-02-01", ""))).await;
        sent.has(MIRA, 1).await;
        // She was sent again rightly: unchanged with the first day, then the change.
        let first = ("2019-01-01", "");
        sent.taken(MIRA.on(first), &[]).await;
        sent.taken(MIRA.family("Verschuur").on(first), &[]).await;
        // Or she is removed again, and the next patient has a record of their own.
        sent.remove(MIRA).await;
        sent.taken(next, &[]).await;
        sent.has(next, 2).await;
    }
}

#[tokio::test]
async fn an_ordinary_hospital_has_no_message_refused() {
    if !e2e_enabled() {
        return;
    }
    let unnamed = MIRA.given("Baby girl").born("2026-10-20");
    for face in FACES {
        for days in [("", ""), ("2020-02-01", "")] {
            // One birth date is corrected, and the message comes twice.
            let mut sent = Sent::start(face).await;
            let mistyped = MIRA.born("1950-02-01").on(days);
            sent.taken(mistyped, &[]).await;
            sent.taken(mistyped, &[]).await;
            let right = MIRA.on(days);
            sent.taken(right, &[]).await;
            sent.taken(right, &[]).await;
            // She marries, and a message from before it comes late and is sent again.
            let married = right.family("Verschuur");
            sent.taken(married, &[]).await;
            sent.taken(right, &[]).await;
            sent.taken(married, &[]).await;
            sent.has(married, 1).await;
            // A backlog comes out of order: the oldest message last but two.
            sent.taken(mistyped, &["name", "birth date"]).await;
            sent.taken(right, &[]).await;
            sent.taken(married, &[]).await;
            sent.has(married, 1).await;

            // A newborn gets a name, then the family name of the father.
            let mut sent = Sent::start(face).await;
            let unnamed = unnamed.on(days);
            sent.taken(unnamed, &[]).await;
            sent.taken(unnamed.given("Mirabel"), &["name"]).await;
            let named = unnamed.given("Mirabel").family("Verschuur");
            sent.taken(named, &[]).await;
            sent.taken(named, &[]).await;
            sent.has(named, 1).await;
        }
    }
}

#[tokio::test]
async fn a_name_given_for_want_of_one_is_no_given_name() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for named in ["temp", "anonymous"] {
            let mut sent = Sent::start(face).await;
            let unnamed = MIRA.given("Baby girl").born("2026-10-20").named(named);
            sent.taken(unnamed, &[]).await;
            // She gets her name, and her birth date is put right by the same message.
            let mirabel = MIRA.given("Mirabel").born("2026-10-19");
            sent.taken(mirabel, &["name", "birth date"]).await;
            sent.has(mirabel, 1).await;
            // That the name is gone again is no proof that it is she.
            sent.refused(unnamed).await;
            sent.has(mirabel, 1).await;
            sent.taken(unnamed.born("2026-10-19"), &["name"]).await;
            // Her name alone is told as well.
            sent.taken(mirabel, &["name"]).await;
            // One who had a name of their own is another patient, as before.
            sent.refused(ILSE.born("2026-10-20")).await;
        }
    }
}

#[tokio::test]
async fn a_nameless_patient_is_not_written_over_by_anybody() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for named in ["temp", "anonymous"] {
            let mut sent = Sent::start(face).await;
            let unnamed = MIRA.given("Baby girl").born("2026-10-20").named(named);
            sent.taken(unnamed, &[]).await;
            // An adult, a child born eight days before, and a boy of the day before.
            sent.refused(ILSE).await;
            sent.refused(ILSE.born("2026-10-12")).await;
            sent.refused(ILSE.given("Milan").born("2026-10-19").sex("male"))
                .await;
            sent.refused(MIRA.given("Mirabel").born("2025")).await;
            sent.has(unnamed, 1).await;
            // A child born seven days before can be she, and her Source is told.
            let mirabel = MIRA.given("Mirabel").born("2026-10-13");
            sent.taken(mirabel, &["name", "birth date"]).await;
            sent.has(mirabel, 1).await;
        }
    }
}

#[tokio::test]
async fn a_name_in_place_of_a_stand_in_is_told_and_audited() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for named in ["temp", "anonymous"] {
            let mut sent = Sent::start(face).await;
            let unnamed = MIRA.given("Baby girl").born("2026-10-20").named(named);
            sent.taken(unnamed, &[]).await;
            // Another child of the ward, born on one day, looks the same.
            let child = ILSE.born("2026-10-20");
            sent.taken(child, &["name"]).await;
            sent.has(child, 1).await;
            let described = sent.described().await;
            let [one] = described.as_slice() else {
                panic!("{face:?}: one record says so: {described:?}");
            };
            assert!(one.starts_with("given name of Patient/"), "{face:?}: {one}");
            for value in ["Baby", "Ilse", "2026"] {
                assert!(!one.contains(value), "{face:?}: no value is recorded");
            }
        }
    }
}

#[tokio::test]
async fn a_last_day_alone_is_no_proof_of_the_patient() {
    if !e2e_enabled() {
        return;
    }
    let last = ("", "2999-12-31");
    for face in FACES {
        // The number passed on, and the insurer states one last day for all its patients.
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(("", "2020-01-31")), &["number"]).await;
        let present = ILSE.on(last);
        sent.taken(present, &["number"]).await;
        sent.has(present, 2).await;
        sent.refused(ILSE.given("Milou").on(last)).await;
        sent.refused(MIRA.given("Ilse").on(last)).await;
        sent.has(present, 2).await;
        // Her first day makes it hers.
        let days = ("2020-02-01", "2999-12-31");
        sent.taken(ILSE.on(days), &[]).await;
        sent.taken(ILSE.given("Milou").on(days), &["name"]).await;
        sent.has(ILSE.given("Milou"), 2).await;

        // The number was removed once.
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(last), &[]).await;
        sent.remove(MIRA).await;
        sent.taken(MIRA.on(last), &[]).await;
        sent.refused(ILSE.given("Mira").on(last)).await;
        sent.refused(MIRA.family("Verschuur").on(last)).await;
        sent.has(MIRA, 1).await;
    }
}

#[tokio::test]
async fn the_refusal_of_another_patient_leads_each_sender_to_a_right_record() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        // The same patient: the new name with the birth date as it was, then both.
        let mut sent = Sent::start(face).await;
        let unnamed = MIRA.given("Baby girl").born("2026-10-20");
        sent.taken(unnamed, &[]).await;
        let mirabel = MIRA.given("Mirabel").born("2026-10-19");
        sent.refused(mirabel).await;
        sent.taken(mirabel.born("2026-10-20"), &["name"]).await;
        sent.taken(mirabel, &[]).await;
        sent.has(mirabel, 1).await;
        // The number passed on: the one who has it, unchanged with the last day, then the next.
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA, &[]).await;
        sent.refused(ILSE).await;
        sent.taken(MIRA.on(("", "2020-01-31")), &["number"]).await;
        sent.taken(ILSE, &["number"]).await;
        sent.has(ILSE, 2).await;
    }
}

#[tokio::test]
async fn the_refusal_that_asks_whose_it_is_leads_the_next_patient_to_a_record_of_their_own() {
    if !e2e_enabled() {
        return;
    }
    let next = ILSE.given("Mira");
    for face in FACES {
        for days in [("", ""), ("2021-02-01", "")] {
            // The number was removed once.
            let mut sent = Sent::start(face).await;
            sent.taken(MIRA, &[]).await;
            sent.remove(MIRA).await;
            sent.taken(MIRA, &[]).await;
            sent.refused(next.on(days)).await;
            sent.taken(MIRA.on(("", "2021-01-31")), &["number"]).await;
            sent.taken(next.on(days), &["number"]).await;
            sent.has(next, 2).await;
            // It passed on before.
            let mut sent = Sent::start(face).await;
            let first = MIRA.given("Nora").born("2001-05-06");
            sent.taken(first.on(("2019-01-01", "2020-01-31")), &["number"])
                .await;
            sent.taken(MIRA, &["number"]).await;
            sent.refused(next.on(days)).await;
            sent.taken(MIRA.on(("", "2021-01-31")), &["number"]).await;
            sent.taken(next.on(days), &["number"]).await;
            sent.has(next, 3).await;
        }
    }
}

#[tokio::test]
async fn another_birth_date_of_a_patient_who_stays_nameless_is_told() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        let unnamed = MIRA.given("Baby girl").born("2026-10-20").named("temp");
        sent.taken(unnamed, &[]).await;
        // Two children of one ward are both "Baby girl", so the date alone tells them apart.
        let other = unnamed.born("2026-10-22");
        sent.taken(other, &["birth date"]).await;
        sent.taken(other, &[]).await;
        sent.has(other, 1).await;
    }
}

/// A patient whose number has one last day, a message that states it again, and the fields its
/// Source is warned at.
type SentOn = (Message, Message, &'static [&'static str]);

/// The changes of the only patient of a number, and a message that changes nothing.
fn sent_on() -> [SentOn; 6] {
    let baby = MIRA.given("Baby girl").born("2026-10-20");
    let year = MIRA.born("1950");
    let nameless = baby.named("temp");
    [
        (MIRA, MIRA.family("Verschuur"), &[]),
        (MIRA, MIRA.born("1950-02-01"), &[]),
        (baby, baby.given("Mirabel"), &["name"]),
        (
            nameless,
            nameless.given("Mirabel").named("").born("2026-10-19"),
            &["name", "birth date"],
        ),
        (year, year, &[]),
        (year, MIRA, &[]),
    ]
}

/// Holds that each message over `face` stays with the patient in the hours in which the day ends
/// somewhere: the Source still states it.
async fn stays_while_the_day_ends(face: Face) {
    for (held, change, told) in sent_on() {
        let mut sent = Sent::start(face).await;
        sent.taken(held.on(AHEAD), &[]).await;
        sent.clock("2999-12-31T20:00:00Z").await;
        sent.taken(change.on(AHEAD), told).await;
        sent.has(change, 1).await;
    }
}

/// Holds that each message over `face` stays with the patient from the day after, and that the
/// Source is warned that the day is over.
async fn stays_after_the_day(face: Face) {
    for (held, change, told) in sent_on() {
        let mut sent = Sent::start(face).await;
        sent.taken(held.on(AHEAD), &[]).await;
        sent.new_year().await;
        let told: Vec<_> = told.iter().copied().chain(["number"]).collect();
        sent.taken(change.on(OVER), &told).await;
        sent.has(change, 1).await;
    }
}

#[tokio::test]
async fn the_last_day_of_a_number_is_of_its_only_patient_while_it_ends() {
    if e2e_enabled() {
        stays_while_the_day_ends(Face::Fhir).await;
    }
}

#[tokio::test]
async fn in_iti_8_the_last_day_of_a_number_is_of_its_only_patient_while_it_ends() {
    if e2e_enabled() {
        stays_while_the_day_ends(Face::V2).await;
    }
}

#[tokio::test]
async fn a_last_day_that_is_over_is_still_of_the_only_patient_of_the_number() {
    if e2e_enabled() {
        stays_after_the_day(Face::Fhir).await;
    }
}

#[tokio::test]
async fn in_iti_8_a_last_day_that_is_over_is_still_of_the_only_patient_of_the_number() {
    if e2e_enabled() {
        stays_after_the_day(Face::V2).await;
    }
}

#[tokio::test]
async fn a_last_day_that_is_over_is_not_of_a_mistyped_number() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(AHEAD), &[]).await;
        sent.new_year().await;
        sent.refused(ILSE.on(OVER)).await;
        sent.has(MIRA, 1).await;
    }
}

#[tokio::test]
async fn a_last_day_that_is_over_is_no_proof_under_a_number_with_a_past() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for removed in [false, true] {
            let mut sent = Sent::start(face).await;
            if removed {
                sent.taken(MIRA, &[]).await;
                sent.remove(MIRA).await;
                sent.taken(MIRA.on(AHEAD), &[]).await;
            } else {
                let first = ILSE.on(("2019-01-01", "2020-01-31"));
                sent.taken(first, &["number"]).await;
                sent.taken(MIRA.on(AHEAD), &["number"]).await;
            }
            let before = if removed { 1 } else { 2 };
            sent.has(MIRA, before).await;
            sent.new_year().await;
            // It begins a patient of its own, and writes over nobody.
            let married = MIRA.family("Smit");
            sent.taken(married.on(OVER), &["number"]).await;
            sent.has(married, before + 1).await;
        }
    }
}

#[tokio::test]
async fn a_last_day_two_patients_were_stored_with_is_of_neither() {
    if !e2e_enabled() {
        return;
    }
    // They share a given name, so nothing else keeps the one from the other's record.
    let next = ILSE.given("Mira");
    for face in FACES {
        let mut sent = Sent::start(face).await;
        sent.taken(MIRA.on(AHEAD), &[]).await;
        sent.clock("3000-01-02T00:30:00Z").await;
        sent.taken(next, &["number"]).await;
        sent.taken(next.on(AHEAD), &[]).await;
        sent.has(next, 2).await;
        sent.new_year().await;
        // Her marriage and her corrected birth date are not the former patient's.
        sent.refused(next.family("Smit").on(OVER)).await;
        sent.refused(next.born("1950-11-29").on(OVER)).await;
        sent.has(next, 2).await;
        // The former patient, unchanged, is still told from her.
        sent.taken(MIRA.on(OVER), &["number"]).await;
        sent.has(next, 2).await;
    }
}

#[tokio::test]
async fn the_name_of_a_nameless_child_comes_with_a_birth_date_of_the_same_week() {
    if !e2e_enabled() {
        return;
    }
    for face in FACES {
        for named in ["temp", "anonymous"] {
            // Across New Year too.
            let mut sent = Sent::start(face).await;
            let unnamed = MIRA.given("Baby girl").born("2026-01-03").named(named);
            sent.taken(unnamed, &[]).await;
            let mirabel = MIRA.given("Mirabel").born("2025-12-27");
            // Eight days before is another child, and so is a boy of any day.
            sent.refused(mirabel.born("2025-12-26")).await;
            sent.refused(mirabel.sex("male")).await;
            sent.refused(mirabel.born("2026-01-03").sex("male")).await;
            sent.taken(mirabel, &["name", "birth date"]).await;
            sent.has(mirabel, 1).await;

            // The sex was mistyped: the name with the rest as it was, then the rest.
            let mut sent = Sent::start(face).await;
            let unnamed = unnamed.sex("male");
            sent.taken(unnamed, &[]).await;
            sent.refused(mirabel).await;
            sent.taken(mirabel.born("2026-01-03").sex("male"), &["name"])
                .await;
            sent.taken(mirabel, &["birth date"]).await;
            sent.has(mirabel, 1).await;
        }
    }
}
