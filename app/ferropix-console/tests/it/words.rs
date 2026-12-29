// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Every kind of action the server records has a word in every language of
//! the console, so the audit trail and a person's history never show a code, and
//! every message shows each value it is given.

use ferropix_operator_api::actions::KINDS;

/// The keys of the object `name` in the words of a language, `text`, or
/// `None` when it holds no such object.
fn keys<'t>(text: &'t str, name: &str) -> Option<Vec<&'t str>> {
    let (_, after) = text.split_once(&format!("\n    {name}: {{\n"))?;
    let (object, _) = after.split_once("\n    }")?;
    let keys = object
        .lines()
        .filter_map(|line| line.trim().split_once(':'))
        .map(|(key, _)| key.trim_matches('\''))
        .collect();
    Some(keys)
}

#[test]
fn every_action_kind_has_a_word_in_every_language() {
    for (language, text) in [
        ("en", include_str!("../../resources/js/lang/en.ts")),
        ("nl", include_str!("../../resources/js/lang/nl.ts")),
    ] {
        let worded = keys(text, "actionKinds").expect("the language words the action kinds");
        for kind in KINDS {
            assert!(worded.contains(&kind), "{language} has no word for {kind}");
        }
        assert_eq!(
            KINDS.len(),
            worded.len(),
            "{language} words a kind the server does not record"
        );
    }
}

/// Every message of the words `text` that takes values, by its key, with the values it
/// takes and those its text names.
fn messages(text: &str) -> Vec<(&str, Vec<&str>, Vec<&str>)> {
    let indent = |line: &str| line.len() - line.trim_start().len();
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        let Some(((key, values), first)) = line
            .split_once(") =>")
            .and_then(|(head, first)| Some((head.trim().split_once(": (")?, first)))
        else {
            continue;
        };
        let rest = lines
            .iter()
            .skip(at + 1)
            .take_while(|next| indent(next) > indent(line));
        let body: Vec<&str> = std::iter::once(&first)
            .chain(rest)
            .flat_map(|line| line.split(|c: char| !c.is_alphanumeric()))
            .collect();
        let values: Vec<&str> = values
            .split(", ")
            .filter_map(|value| Some(value.split_once(':')?.0))
            .collect();
        let named = values
            .iter()
            .copied()
            .filter(|value| body.contains(value))
            .collect();
        found.push((key, values, named));
    }
    found
}

#[test]
fn every_message_names_each_of_its_values_and_the_same_in_every_language() {
    let en = messages(include_str!("../../resources/js/lang/en.ts"));
    let nl = messages(include_str!("../../resources/js/lang/nl.ts"));
    assert_ne!(0, en.len(), "the words hold messages");
    assert_eq!(en, nl);
    for (key, values, named) in en {
        assert_eq!(values, named, "{key} leaves out a value");
    }
}
