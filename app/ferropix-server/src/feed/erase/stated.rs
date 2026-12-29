// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! Whether a text that stays after an erasure holds a number of the patient (#1352).
//!
//! A case number and the reason of an acceptance name no patient, and nothing empties them
//! later (GDPR Art. 5(1)(c), 17(1)). How a number is recognised is our own design.

/// From how many letters and digits on a number is found in every writing of it. A shorter
/// one is found as a word alone, since it would stand in most case numbers by chance.
const LONG: usize = 6;

/// Whether `text` holds the number `value`, with or without its zeros in front and, when it
/// is long enough, with other signs between its letters and digits.
pub(crate) fn holds(text: &str, value: &str) -> bool {
    let number = folded(value);
    let number = number.trim_start_matches('0');
    if number.chars().count() >= LONG {
        return folded(text).contains(number);
    }
    let (text, value) = (text.to_uppercase(), value.trim().to_uppercase());
    !value.is_empty()
        && text.match_indices(&value).any(|(at, found)| {
            let before = text.get(..at).and_then(|before| before.chars().next_back());
            let after = text
                .get(at.saturating_add(found.len())..)
                .and_then(|after| after.chars().next());
            !before.into_iter().chain(after).any(char::is_alphanumeric)
        })
}

/// The letters and digits of `text`, in capitals.
fn folded(text: &str) -> String {
    text.chars()
        .filter(|letter| letter.is_alphanumeric())
        .flat_map(char::to_uppercase)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::holds;

    #[test]
    fn a_long_number_is_found_in_every_writing() {
        for text in ["case HX-7701", "2027/hx7701", "H.X.7.7.0.1", "AHX-77012"] {
            assert!(holds(text, "HX-7701"), "{text}");
        }
        assert!(holds("case 12.34.567", "001234567"), "without its zeros");
        assert!(!holds("2027/7701", "HX-7701"));
    }

    #[test]
    fn a_short_number_is_found_as_a_word_alone() {
        for text in ["H-1", "case h-1, 2027", "(H-1)"] {
            assert!(holds(text, "H-1"), "{text}");
        }
        for text in ["H-12", "AH-1", "case 1", ""] {
            assert!(!holds(text, "H-1"), "{text}");
        }
        assert!(!holds("case 1", " "), "a blank is no number");
    }
}
