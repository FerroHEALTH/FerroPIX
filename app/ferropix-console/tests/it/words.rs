// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Every kind of action the server records has a word in every language of
//! the console, so the audit trail and a person's history never show a code.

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
