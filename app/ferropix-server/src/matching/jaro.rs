// SPDX-FileCopyrightText: Cadasto B.V.
// SPDX-License-Identifier: BUSL-1.1

//! The Jaro-Winkler similarity the name comparators read, computed on the
//! stack.
//!
//! A revision grades every pair its blocking read finds, about 300 on a
//! store of a million persons, and each pair compares its names both ways,
//! so the similarity ran several thousand times a revision, each time with a
//! heap allocation for its match flags (#1016). [`symmetric`] holds the
//! characters and the flags in arrays, and answers two equal names at once.
//! It computes the similarity exactly as `strsim` 0.11.1 does, operation for
//! operation, so no score or grade moves; a name longer than [`STACK`]
//! characters is handed to `strsim` itself. No specification governs the
//! comparison: our own design (`docs/architecture.md` §5.2).

/// The most characters a name may hold to be compared on the stack.
const STACK: usize = 48;

/// The prefix the Winkler adjustment rewards, in characters.
const PREFIX: usize = 4;

/// The Jaro similarity above which the Winkler adjustment applies.
const BOOST_ABOVE: f64 = 0.7;

/// Returns the Jaro-Winkler similarity of `x` and `y` taken both ways, the
/// greater of the two, as `strsim::jaro_winkler` gives each.
#[must_use]
pub fn symmetric(x: &str, y: &str) -> f64 {
    if x == y {
        // NOTE: no specification governs this: our own design; equal names match every
        // character in place, so both ways read exactly 1.0.
        return 1.0;
    }
    match (Chars::of(x), Chars::of(y)) {
        (Some(a), Some(b)) => winkler(&a, &b).max(winkler(&b, &a)),
        _ => strsim::jaro_winkler(x, y).max(strsim::jaro_winkler(y, x)),
    }
}

/// The characters of one name, on the stack.
struct Chars {
    /// The characters.
    buffer: [char; STACK],
    /// How many of `buffer` the name holds.
    len: usize,
}

impl Chars {
    /// Returns the characters of `text`, or `None` past [`STACK`].
    fn of(text: &str) -> Option<Self> {
        let mut chars = Self {
            buffer: ['\0'; STACK],
            len: 0,
        };
        for c in text.chars() {
            *chars.buffer.get_mut(chars.len)? = c;
            chars.len += 1;
        }
        Some(chars)
    }

    /// Returns the characters held.
    #[expect(
        clippy::expect_used,
        reason = "of writes at most STACK characters, so the held length is within the buffer"
    )]
    fn as_slice(&self) -> &[char] {
        self.buffer
            .get(..self.len)
            .expect("the held length should be within the buffer")
    }
}

/// The Jaro-Winkler similarity of `a` to `b`, as
/// `strsim::generic_jaro_winkler` computes it.
fn winkler(a: &Chars, b: &Chars) -> f64 {
    let sim = jaro(a.as_slice(), b.as_slice());
    if sim > BOOST_ABOVE {
        let prefix = a
            .as_slice()
            .iter()
            .take(PREFIX)
            .zip(b.as_slice())
            .take_while(|(p, q)| p == q)
            .count();
        sim + 0.1 * count(prefix) * (1.0 - sim)
    } else {
        sim
    }
}

/// The Jaro similarity of `a` to `b`, as `strsim::generic_jaro` computes it:
/// the greedy match of each character of `a` within the search window of
/// `b`, then the transpositions among the matched characters in order.
#[expect(
    clippy::integer_division,
    reason = "strsim halves the longer length rounding down, and the window must match it"
)]
fn jaro(a: &[char], b: &[char]) -> f64 {
    let (a_len, b_len) = (a.len(), b.len());
    if a_len == 0 && b_len == 0 {
        return 1.0;
    } else if a_len == 0 || b_len == 0 {
        return 0.0;
    }
    let range = (a_len.max(b_len) / 2).saturating_sub(1);
    let mut a_flags = [false; STACK];
    let mut b_flags = [false; STACK];
    let mut matches = 0_usize;
    for (i, a_char) in a.iter().enumerate() {
        let low = i.saturating_sub(range);
        let high = b_len.min(i.saturating_add(range).saturating_add(1));
        for j in low..high {
            let (Some(b_char), Some(taken)) = (b.get(j), b_flags.get_mut(j)) else {
                break;
            };
            if a_char == b_char && !*taken {
                *taken = true;
                if let Some(flag) = a_flags.get_mut(i) {
                    *flag = true;
                }
                matches += 1;
                break;
            }
        }
    }
    if matches == 0 {
        return 0.0;
    }
    let mut transpositions = 0_usize;
    let mut matched_b = b.iter().zip(b_flags).filter(|(_, flag)| *flag);
    for (a_char, _) in a.iter().zip(a_flags).filter(|(_, flag)| *flag) {
        if let Some((b_char, _)) = matched_b.next()
            && a_char != b_char
        {
            transpositions += 1;
        }
    }
    transpositions /= 2;
    let found = count(matches);
    (found / count(a_len) + found / count(b_len) + count(matches - transpositions) / found) / 3.0
}

/// Returns `n` as a float, as `strsim` casts its counts.
#[expect(
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a count is at most STACK, which a float holds exactly, and strsim casts it the same way"
)]
const fn count(n: usize) -> f64 {
    n as f64
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::symmetric;

    /// The similarity `strsim` gives, taken both ways.
    fn reference(x: &str, y: &str) -> f64 {
        strsim::jaro_winkler(x, y).max(strsim::jaro_winkler(y, x))
    }

    #[test]
    fn named_pairs_read_exactly_as_strsim_reads_them() {
        let pairs = [
            ("", ""),
            ("", "a"),
            ("a", ""),
            ("a", "a"),
            ("proefsma", "proefsnaxx"),
            ("martha", "marhta"),
            ("dwayne", "duane"),
            ("dixon", "dicksonx"),
            ("van der proefsma", "proefsma"),
            ("zoe", "zoë"),
            ("cheeseburger", "cheese fries"),
            ("ab", "ba"),
            (
                "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz",
                "abcdefghij",
            ),
        ];
        for (x, y) in pairs {
            assert_eq!(
                reference(x, y).to_bits(),
                symmetric(x, y).to_bits(),
                "{x} against {y}"
            );
        }
    }

    proptest! {
        #[test]
        fn any_two_names_read_exactly_as_strsim_reads_them(
            x in "[a-eë ]{0,60}",
            y in "[a-eë ]{0,60}",
        ) {
            prop_assert_eq!(reference(&x, &y).to_bits(), symmetric(&x, &y).to_bits());
        }
    }
}
