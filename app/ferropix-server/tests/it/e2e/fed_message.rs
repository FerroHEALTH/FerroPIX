// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! A message about one patient under a number, as an ITI-104 revision or an ITI-8 message, and
//! the server it is sent to, for the cases behind `FERROPIX_E2E`. Every name, date and
//! identifier is synthetic.
#![expect(
    clippy::disallowed_types,
    reason = "the test seam: the bodies and answers are JSON values"
)]

use std::collections::BTreeSet;

use ferropix_server::hl7v2::cursor::Cursors;
use ferropix_server::store::Store;
use ferropix_testkit::synthetic::HOSPITAL_DOMAIN;
use http::Method;
use serde_json::{Value, json};

use super::feeds::condition;
use super::hl7v2::left_out::told;
use super::hl7v2::{V2, adt, bsn_cx, code};
use super::new_year::{Clock, at};
use super::pixm::{Answer, Harness};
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
    /// The sex, as FHIR R4 has it, empty when it is left out in ITI-8.
    sex: &'static str,
    /// The national number stated beside the hospital's own.
    national: Option<usize>,
    /// Whether it says that the patient died or lives, `None` when it says neither.
    dead: Option<bool>,
    /// The first and the last day of the number, each empty when it is not stated.
    days: (&'static str, &'static str),
    /// When its event was recorded, EVN-2 of ITI-8; ITI-104 has no place for it.
    recorded: &'static str,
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
    dead: None,
    days: ("", ""),
    recorded: "20261025100000",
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
    dead: None,
    days: ("", ""),
    recorded: "20261025100000",
};

impl Message {
    /// The message with the first and the last day `days`.
    pub(super) const fn on(self, days: (&'static str, &'static str)) -> Self {
        Self { days, ..self }
    }

    /// The message of an event recorded at `recorded`, `YYYYMMDDhhmmss`.
    pub(super) const fn recorded(self, recorded: &'static str) -> Self {
        Self { recorded, ..self }
    }

    /// The message under the hospital's own number.
    pub(super) const fn local(self) -> Self {
        Self {
            local: true,
            ..self
        }
    }

    /// The system and the value of the number.
    pub(super) fn number(self) -> (&'static str, String) {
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
        Self {
            dead: Some(true),
            ..self
        }
    }

    /// Whether it says that the patient died.
    pub(super) fn says_died(self) -> bool {
        self.dead == Some(true)
    }

    /// Whether it states the first day of the number.
    pub(super) const fn says_since(self) -> bool {
        !self.days.0.is_empty()
    }

    /// It with the word that the patient lives.
    pub(super) const fn lives(self) -> Self {
        Self {
            dead: Some(false),
            ..self
        }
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
        if let Some(dead) = self.dead {
            patient["deceasedBoolean"] = json!(dead);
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
        let sex = match self.sex {
            "male" => "|M",
            "" => "|",
            _ => "|F",
        };
        // PID-30, the death indicator, behind the sex of PID-8.
        let died = self.dead.map_or_else(String::new, |dead| {
            format!("{}{}", "|".repeat(22), if dead { "Y" } else { "N" })
        });
        let sender = if self.local {
            "|ADT|EAST|"
        } else {
            "|REGISTRY|CITY|"
        };
        // XPN-7 says what the name is, behind the given names of XPN-2 and XPN-3.
        let second = 5 - self.given.matches('^').count();
        adt("A08", control, &number, 0, &digits(self.born))
            .replacen("EVN||20261025100000", &format!("EVN||{}", self.recorded), 1)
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
pub(super) const AHEAD: (&str, &str) = ("", "2999-12-31");

/// The same day once it is over ([`Sent::new_year`]).
pub(super) const OVER: (&str, &str) = ("", "2020-12-31");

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
            "Patient.deceased" | "PID^1^30" => "death",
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
    pub(super) async fn clock(&self, moment: &str) {
        Clock::of(&self.v2.pix).to(at(moment)).await;
    }

    /// Moves the clock past the last day [`AHEAD`], which is [`OVER`] from then on.
    pub(super) async fn new_year(&self) {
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
        let answer = self.removal(message).await;
        assert!(answer.status.is_success(), "{}", answer.body);
    }

    /// The answer of ITI-104 to the removal of the number of `message`.
    pub(super) async fn removal(&self, message: Message) -> Answer {
        let pix = &self.v2.pix;
        let (system, value) = message.number();
        let uri = format!("/fhir/Patient?{}", condition(system, &value));
        let source = pix.source();
        pix.send(Method::DELETE, &uri, Some(&source), &[], None)
            .await
    }

    /// The given name, the family name and the birth date each record holds, and whether
    /// the number is its key.
    pub(super) async fn held(&self) -> BTreeSet<(String, String, String, bool)> {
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
    pub(super) async fn described(&self) -> Vec<String> {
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
