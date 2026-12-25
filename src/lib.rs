// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (C) 2026 Julian A. Loy.

//! The name fold of Linux casefold folders.
//!
//! A casefold folder (ext4 with the `casefold` feature, F2FS likewise) keeps
//! each name as it was written but finds and compares names by their folded
//! form: canonical decomposition (NFD), full case folding, default ignorable
//! code points removed, then the combining marks put in canonical order, as of
//! Unicode 12.1 (the kernel's `utf8-12.1.0`, encoding 1). Decompositions,
//! foldings and combining classes cover only code points that Unicode 12.1
//! assigns.
//!
//! The name hash a folder stores is taken over the folded name, so a writer
//! needs the fold to put an entry where the kernel looks for it, and to find
//! out that a new name equals an old one.
//!
//! ```
//! use atlas_casefold::{equivalent, fold};
//! assert_eq!(fold("Straße".as_bytes()), fold("STRASSE".as_bytes()));
//! assert!(equivalent("É".as_bytes(), "e\u{301}".as_bytes()));
//! // Bytes that are not UTF-8 are compared as they are.
//! assert_eq!(fold(b"\xff\xfeA"), b"\xff\xfeA");
//! ```
#![doc = include_str!("../docs/guide.md")]

mod table;

use table::{CLASSES, FOLD, IGNORABLE};

fn ignorable(cp: u32) -> bool {
    IGNORABLE
        .binary_search_by(|&(lo, hi)| {
            if hi < cp {
                std::cmp::Ordering::Less
            } else if lo > cp {
                std::cmp::Ordering::Greater
            } else {
                std::cmp::Ordering::Equal
            }
        })
        .is_ok()
}

fn class(c: char) -> u8 {
    let cp = u32::from(c);
    let after = CLASSES.partition_point(|&(lo, _, _)| lo <= cp);
    after
        .checked_sub(1)
        .and_then(|i| CLASSES.get(i))
        .filter(|&&(_, hi, _)| cp <= hi)
        .map_or(0, |&(_, _, class)| class)
}

/// Appends the jamo of a precomposed Hangul syllable; false for other code points.
fn hangul(cp: u32, out: &mut Vec<char>) -> bool {
    let Some(s) = cp.checked_sub(0xAC00).filter(|&s| s < 11_172) else {
        return false;
    };
    let tail = s % 28;
    // `s` is below 11 172: nothing here can overflow.
    #[allow(clippy::arithmetic_side_effects)]
    let parts = [
        Some(0x1100 + s / 588),
        Some(0x1161 + (s % 588) / 28),
        (tail != 0).then(|| 0x11A7 + tail),
    ];
    out.extend(parts.into_iter().flatten().filter_map(char::from_u32));
    true
}

/// The folded form of the UTF-8 text `text`.
#[must_use]
pub fn fold_str(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    for c in text.chars() {
        let cp = u32::from(c);
        if ignorable(cp) || hangul(cp, &mut out) {
            continue;
        }
        match FOLD.binary_search_by_key(&cp, |&(k, _)| k) {
            Ok(i) => out.extend(FOLD.get(i).map_or("", |&(_, s)| s).chars()),
            Err(_) => out.push(c),
        }
    }
    // Canonical ordering: combining marks between two starters, by class.
    for run in out.split_mut(|&c| class(c) == 0) {
        run.sort_by_key(|&c| class(c));
    }
    out.into_iter().collect()
}

/// The folded form of `name`, or `None` when `name` is not valid UTF-8 (the
/// kernel refuses to fold such a name).
#[must_use]
pub fn try_fold(name: &[u8]) -> Option<Vec<u8>> {
    std::str::from_utf8(name)
        .ok()
        .map(|text| fold_str(text).into_bytes())
}

/// The folded form of `name`. A name that is not UTF-8 is returned as it is.
#[must_use]
pub fn fold(name: &[u8]) -> Vec<u8> {
    try_fold(name).unwrap_or_else(|| name.to_vec())
}

/// True when the two names are the same name in a casefold folder.
#[must_use]
pub fn equivalent(a: &[u8], b: &[u8]) -> bool {
    a == b || fold(a) == fold(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn equivalent_spellings_fold_alike() {
        assert_eq!(fold("Straße".as_bytes()), fold("STRASSE".as_bytes()));
        assert_eq!(fold("Straße".as_bytes()), b"strasse");
        // A soft hyphen is a default ignorable: it folds away.
        assert_eq!(fold("E\u{ad}TUDE".as_bytes()), b"etude");
        assert_eq!(
            fold("É\u{AD}tude".as_bytes()),
            fold("e\u{301}TUDE".as_bytes())
        );
        // Marks are put in canonical order: a cedilla (202) before an acute (230).
        assert_eq!(
            fold("c\u{301}\u{327}".as_bytes()),
            fold("c\u{327}\u{301}".as_bytes())
        );
    }

    #[test]
    fn ascii_and_hangul() {
        assert_eq!(fold(b"Hello.TXT"), b"hello.txt");
        assert_eq!(
            fold("\u{AC01}".as_bytes()),
            "\u{1100}\u{1161}\u{11A8}".as_bytes()
        );
        assert_eq!(
            fold("\u{D55C}".as_bytes()),
            fold("\u{1112}\u{1161}\u{11AB}".as_bytes())
        );
    }

    #[test]
    fn what_is_not_utf8_stays_as_it_is() {
        assert_eq!(fold(b"\xff\xfeA"), b"\xff\xfeA");
        assert_eq!(try_fold(b"\xff\xfeA"), None);
        assert!(equivalent(b"\xffA", b"\xffA"));
        assert!(!equivalent(b"\xffA", b"\xffa"));
    }

    #[test]
    fn nothing_here_panics_on_odd_input() {
        for cp in (0..0x11_0000u32).step_by(7) {
            if let Some(c) = char::from_u32(cp) {
                let s = c.to_string();
                assert_eq!(fold_str(&fold_str(&s)), fold_str(&s), "{cp:x}");
            }
        }
    }
}
