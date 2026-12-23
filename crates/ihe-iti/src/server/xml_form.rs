// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Whether a resource read from JSON has a FHIR XML form that reads back as
//! the same resource (FHIR R4 xml.html, <http://hl7.org/fhir/R4/xml.html>).
//!
//! Writing the document and reading it back decides that question. Most
//! resources hold nothing but elements the schema names and plain text, and
//! for those the answer follows from the values, with no document written.
//! [`is_plain`] tells them; it never says so of a resource it is unsure of,
//! and that one is written and read back as before.

use fhir_types::codec::{Object, Value};
use fhir_types::r4::schema::SCHEMAS;
use fhir_types::schema::{Kind, TypeSchema, ValueKind};

/// Whether `resource` has a FHIR XML form that reads back as itself.
pub(super) fn has_xml_form(resource: &Object) -> bool {
    is_plain(resource) || round_trips(resource)
}

/// Whether the FHIR XML of `resource` is written and reads back as itself.
fn round_trips(resource: &Object) -> bool {
    fhir_types::xml::to_xml(&SCHEMAS, resource)
        .ok()
        .and_then(|xml| fhir_types::xml::from_xml(&SCHEMAS, &xml).ok())
        .is_some_and(|read| read == *resource)
}

/// Whether `resource` certainly has an XML form that reads back as itself:
/// the schema names every member, each value is of its element's kind, no
/// object or array is empty, and every text is [`is_plain_text`].
///
/// A narrative and a repeating primitive with an id or an extension are left
/// to [`round_trips`], and so is a decimal, whose lexical form counts.
fn is_plain(resource: &Object) -> bool {
    let Some(Value::String(name)) = resource.get("resourceType") else {
        return false;
    };
    SCHEMAS
        .type_named(name)
        .filter(|_| SCHEMAS.is_resource(name))
        .is_some_and(|schema| {
            resource
                .iter()
                .all(|(key, value)| key == "resourceType" || member(schema, key, value))
        })
}

/// Whether the member `key` with `value` of an object of the type `schema`
/// is plain.
fn member(schema: &TypeSchema, key: &str, value: &Value) -> bool {
    let Some(member) = schema.member(key) else {
        return false;
    };
    match (member.sibling, member.field.many, value) {
        (true, false, Value::Object(sibling)) => primitive_sibling(sibling),
        (true, _, _) => false,
        (false, true, Value::Array(items)) => {
            !items.is_empty() && items.iter().all(|item| element(member.kind, item))
        }
        (false, true, _) => false,
        (false, false, value) => element(member.kind, value),
    }
}

/// Whether `value`, one occurrence of an element that travels as `kind`, is
/// plain.
fn element(kind: Kind, value: &Value) -> bool {
    match (kind, value) {
        (Kind::Attribute | Kind::Primitive(ValueKind::Text), Value::String(text)) => {
            is_plain_text(text)
        }
        (Kind::Primitive(ValueKind::Boolean), Value::Bool(_)) => true,
        (Kind::Complex(name), Value::Object(object)) => {
            SCHEMAS.type_named(name).is_some_and(|schema| {
                !object.is_empty()
                    && object
                        .iter()
                        .all(|(key, value)| self::member(schema, key, value))
            })
        }
        (Kind::Resource, Value::Object(resource)) => is_plain(resource),
        _ => false,
    }
}

/// Whether `sibling`, the id and extensions of a primitive that does not
/// repeat, is plain.
fn primitive_sibling(sibling: &Object) -> bool {
    !sibling.is_empty()
        && sibling
            .iter()
            .all(|(key, value)| match (key.as_str(), value) {
                ("id", Value::String(id)) => is_plain_text(id),
                ("extension", Value::Array(extensions)) => {
                    !extensions.is_empty()
                        && extensions
                            .iter()
                            .all(|extension| element(Kind::Complex("Extension"), extension))
                }
                _ => false,
            })
}

/// Whether an XML attribute holds `text` and gives it back unchanged.
///
/// That is a text with a character, no space at either end, and no character
/// XML does not admit, normalises or treats as the end of a line (XML 1.0
/// §2.2, §2.11 and §3.3.3, <https://www.w3.org/TR/xml/>).
fn is_plain_text(text: &str) -> bool {
    !text.is_empty()
        && !text.starts_with(' ')
        && !text.ends_with(' ')
        && text.chars().all(|character| {
            matches!(
                character,
                ' '..='~'
                    | '\u{a0}'..='\u{2027}'
                    | '\u{202a}'..='\u{d7ff}'
                    | '\u{e000}'..='\u{fefe}'
                    | '\u{ff00}'..='\u{fffd}'
                    | '\u{10000}'..='\u{10ffff}'
            )
        })
}

#[cfg(test)]
mod tests {
    use fhir_types::codec::{Object, Value};

    use super::{has_xml_form, is_plain, round_trips};

    /// A patient with every shape a feed sends: attributes, extensions of a
    /// type and of a primitive, choices, repeating and single elements, and a
    /// contained resource. Every value is invented.
    const PATIENT: &str = r##"{
        "resourceType": "Patient",
        "id": "example",
        "active": true,
        "extension": [{
            "url": "http://example.org/nationality",
            "valueCodeableConcept": {"coding": [{"system": "urn:oid:2.999.1", "code": "X"}]}
        }],
        "contained": [{"resourceType": "Organization", "id": "org", "name": "Example & Co"}],
        "identifier": [{"id": "a1", "system": "urn:oid:2.999.10.1", "value": "H-<1>"}],
        "name": [{
            "family": "van \"Voorbeeld\"",
            "_family": {"extension": [{
                "url": "http://hl7.org/fhir/StructureDefinition/humanname-own-prefix",
                "valueString": "van"
            }]},
            "given": ["Jørgen", "O'Example"]
        }],
        "birthDate": "1970-01-01",
        "_birthDate": {"id": "b1"},
        "deceasedBoolean": false,
        "managingOrganization": {"reference": "#org"}
    }"##;

    /// The values a member is replaced with: texts XML refuses, normalises or
    /// escapes, and values of every other shape.
    fn replacements() -> Vec<Value> {
        let texts = [
            "",
            " ",
            " a",
            "a ",
            "a  b",
            "a\tb",
            "a\nb",
            "a\r\nb",
            "a\u{0}",
            "a\u{8}",
            "a\u{7f}",
            "a\u{85}b",
            "a\u{a0}b",
            "a\u{2028}b",
            "a\u{2029}b",
            "\u{feff}a",
            "a\u{fffe}",
            "a\u{ffff}",
            "a\u{fffd}",
            "<a>",
            "a&b",
            "&amp;",
            "&#10;",
            "\"'",
            "]]>",
            "<!--",
            "😀",
            "é",
            "true",
            "1",
            "Organization",
        ];
        let documents = [
            "null",
            "true",
            "0",
            "-0",
            "1.0",
            "1.50",
            "1e3",
            "123456789012345678901",
            "[]",
            "{}",
            "[null]",
            "[[]]",
            "[{}]",
            "[\"a\"]",
            "[\"a\", null]",
            "[true]",
            "{\"id\": \"a\"}",
            "{\"extension\": []}",
            "{\"extension\": [{}]}",
            "{\"value\": \"a\"}",
            "{\"resourceType\": \"Patient\"}",
            "[{\"resourceType\": \"Nothing\"}]",
        ];
        texts
            .into_iter()
            .map(|text| Value::String(text.to_owned()))
            .chain(
                documents
                    .into_iter()
                    .map(|document| serde_json::from_str(document).expect("a JSON value")),
            )
            .collect()
    }

    /// The path of every member and item below `value`.
    fn places(value: &Value, at: &mut Vec<Step>, found: &mut Vec<Vec<Step>>) {
        let steps: Vec<(Step, &Value)> = match value {
            Value::Object(object) => object
                .iter()
                .map(|(key, value)| (Step::Member(key.clone()), value))
                .collect(),
            Value::Array(items) => items
                .iter()
                .enumerate()
                .map(|(index, value)| (Step::Item(index), value))
                .collect(),
            _ => Vec::new(),
        };
        for (step, value) in steps {
            at.push(step);
            found.push(at.clone());
            places(value, at, found);
            at.pop();
        }
    }

    /// One step into a value.
    #[derive(Debug, Clone)]
    enum Step {
        /// The member of an object.
        Member(String),
        /// The item of an array.
        Item(usize),
    }

    /// The value at `path` below `value`.
    fn at<'v>(value: &'v mut Value, path: &[Step]) -> &'v mut Value {
        path.iter().fold(value, |value, step| match (step, value) {
            (Step::Member(key), Value::Object(object)) => {
                object.get_mut(key).expect("the member is there")
            }
            (Step::Item(index), Value::Array(items)) => {
                items.get_mut(*index).expect("the item is there")
            }
            (step, value) => panic!("no {step:?} in {value:?}"),
        })
    }

    /// Holds `value` to the round trip: what is called plain survives it.
    /// Returns whether it was called plain and whether it survives.
    fn held(value: &Value, what: &str) -> (bool, bool) {
        let Value::Object(object) = value else {
            return (false, false);
        };
        let (plain, survives) = (is_plain(object), round_trips(object));
        assert!(
            !plain || survives,
            "{what}: called plain and does not survive: {value:?}"
        );
        assert_eq!(survives, has_xml_form(object), "{what}");
        (plain, survives)
    }

    fn patient() -> Value {
        serde_json::from_str(PATIENT).expect("the patient reads")
    }

    #[test]
    fn a_patient_of_every_plain_shape_is_plain_and_survives() {
        assert_eq!((true, true), held(&patient(), "the patient"));
    }

    #[test]
    fn whatever_replaces_a_value_the_answer_is_the_round_trips() {
        let mut found = Vec::new();
        places(&patient(), &mut Vec::new(), &mut found);
        let (whole, replacements) = (patient(), replacements());
        let (mut plain, mut refused) = (0_u32, 0_u32);
        for path in &found {
            for replacement in &replacements {
                let mut changed = whole.clone();
                *at(&mut changed, path) = replacement.clone();
                let answer = held(&changed, &format!("{path:?} replaced by {replacement:?}"));
                plain += u32::from(answer.0);
                refused += u32::from(!answer.1);
            }
        }
        assert!(plain > 100, "{plain} changed patients were plain");
        assert!(refused > 100, "{refused} changed patients were refused");
    }

    #[test]
    fn whatever_joins_an_object_the_answer_is_the_round_trips() {
        let keys = [
            "resourceType",
            "id",
            "_id",
            "url",
            "text",
            "value",
            "_value",
            "valueString",
            "valueBoolean",
            "extension",
            "_extension",
            "given",
            "_given",
            "_active",
            "div",
            "multipleBirthInteger",
            "nothing",
            "_nothing",
            "xmlns",
            "fhir_comments",
        ];
        let mut found = vec![Vec::new()];
        places(&patient(), &mut Vec::new(), &mut found);
        let (mut whole, joining) = (patient(), replacements());
        found.retain(|path| matches!(at(&mut whole, path), Value::Object(_)));
        for path in &found {
            for key in keys {
                for joined in &joining {
                    let mut changed = whole.clone();
                    let Value::Object(object) = at(&mut changed, path) else {
                        continue;
                    };
                    object.insert(key.to_owned(), joined.clone());
                    held(&changed, &format!("{key} of {joined:?} at {path:?}"));
                }
            }
        }
    }

    #[test]
    fn a_narrative_is_left_to_the_round_trip() {
        let with = |div: &str| -> Object {
            let Value::Object(mut object) = patient() else {
                panic!("a patient is an object");
            };
            let text = Object::from([
                ("status".to_owned(), Value::String("generated".to_owned())),
                ("div".to_owned(), Value::String(div.to_owned())),
            ]);
            object.insert("text".to_owned(), Value::Object(text));
            object
        };
        let read = with(r#"<div xmlns="http://www.w3.org/1999/xhtml"><p>closed</p></div>"#);
        assert!(
            !is_plain(&read) && has_xml_form(&read),
            "an XHTML narrative"
        );
        let refused = with(r#"<div xmlns="http://www.w3.org/1999/xhtml"><p>open"#);
        assert!(!has_xml_form(&refused), "a narrative that is no XHTML");
    }
}
