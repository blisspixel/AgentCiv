//! Look-alike handles: a Unicode confusable skeleton in the sense of Unicode Technical
//! Standard #39, over a fixed subset of its data.
//!
//! Town Square handles are lowercase ASCII (`[a-z0-9][a-z0-9_-]{1,23}`), so the
//! confusions that matter most are inside ASCII (`0` and `o`, `1`, `I` and `l`, `rn` and
//! `m`). A handle outside that grammar is flagged on its own, before any skeleton is
//! compared, because the board's contract does not allow it. The table below adds the
//! single characters from Greek, Cyrillic, IPA and fullwidth forms whose prototype is
//! plain ASCII, as defence in depth against a board that does not enforce its grammar.
//!
//! The skeleton is computed on lowercase text and lowercased again, so `0` (prototype
//! `O`) and `o` compare equal, as a reader would see them. There is no normalization
//! step (UTS #39 applies NFD), because this crate carries no normalization tables; the
//! handle grammar makes that step a no-op for every handle the contract allows.
//!
//! The table is derived from `confusables.txt`, Version 18.0.0, dated 2026-08-06: every
//! entry whose source is one code point in Basic Latin, IPA Extensions, Greek, Cyrillic
//! (U+0370 to U+052F) or the fullwidth ASCII forms (U+FF00 to U+FF5E), and whose
//! prototype, lowercased, is made only of ASCII letters, digits, `_` and `-`.
//!
//! Data derived from the Unicode Character Database is used under this notice:
//!
//! UNICODE LICENSE V3
//!
//! COPYRIGHT AND PERMISSION NOTICE
//!
//! Copyright © 1991-2026 Unicode, Inc.
//!
//! NOTICE TO USER: Carefully read the following legal agreement. BY
//! DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
//! SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
//! TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
//! DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.
//!
//! Permission is hereby granted, free of charge, to any person obtaining a
//! copy of data files and any associated documentation (the "Data Files") or
//! software and any associated documentation (the "Software") to deal in the
//! Data Files or Software without restriction, including without limitation
//! the rights to use, copy, modify, merge, publish, distribute, and/or sell
//! copies of the Data Files or Software, and to permit persons to whom the
//! Data Files or Software are furnished to do so, provided that either (a)
//! this copyright and permission notice appear with all copies of the Data
//! Files or Software, or (b) this copyright and permission notice appear in
//! associated Documentation.
//!
//! THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
//! KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
//! MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
//! THIRD PARTY RIGHTS.
//!
//! IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
//! BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
//! OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
//! WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
//! ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
//! FILES OR SOFTWARE.
//!
//! Except as contained in this notice, the name of a copyright holder shall
//! not be used in advertising or otherwise to promote the sale, use or other
//! dealings in these Data Files or Software without prior written
//! authorization of the copyright holder.

/// (source, lowercased prototype), sorted by source for a binary search.
const CONFUSABLES: &[(char, &str)] = &[
    ('\u{0030}', "o"),
    ('\u{0031}', "l"),
    ('\u{0049}', "l"),
    ('\u{006d}', "rn"),
    ('\u{007c}', "l"),
    ('\u{0251}', "a"),
    ('\u{0261}', "g"),
    ('\u{0263}', "y"),
    ('\u{0269}', "i"),
    ('\u{026a}', "i"),
    ('\u{026f}', "w"),
    ('\u{0284}', "f"),
    ('\u{028b}', "u"),
    ('\u{028f}', "y"),
    ('\u{02a3}', "dz"),
    ('\u{02a6}', "ts"),
    ('\u{02aa}', "ls"),
    ('\u{02ab}', "lz"),
    ('\u{037f}', "j"),
    ('\u{0391}', "a"),
    ('\u{0392}', "b"),
    ('\u{0395}', "e"),
    ('\u{0396}', "z"),
    ('\u{0397}', "h"),
    ('\u{0399}', "l"),
    ('\u{039a}', "k"),
    ('\u{039c}', "m"),
    ('\u{039d}', "n"),
    ('\u{039f}', "o"),
    ('\u{03a1}', "p"),
    ('\u{03a4}', "t"),
    ('\u{03a5}', "y"),
    ('\u{03a7}', "x"),
    ('\u{03b1}', "a"),
    ('\u{03b3}', "y"),
    ('\u{03b9}', "i"),
    ('\u{03bd}', "v"),
    ('\u{03bf}', "o"),
    ('\u{03c1}', "p"),
    ('\u{03c3}', "o"),
    ('\u{03c5}', "u"),
    ('\u{03d2}', "y"),
    ('\u{03dc}', "f"),
    ('\u{03e8}', "2"),
    ('\u{03ec}', "6"),
    ('\u{03ed}', "o"),
    ('\u{03f1}', "p"),
    ('\u{03f2}', "c"),
    ('\u{03f3}', "j"),
    ('\u{03f8}', "p"),
    ('\u{03f9}', "c"),
    ('\u{03fa}', "m"),
    ('\u{0405}', "s"),
    ('\u{0406}', "l"),
    ('\u{0408}', "j"),
    ('\u{0410}', "a"),
    ('\u{0412}', "b"),
    ('\u{0415}', "e"),
    ('\u{0417}', "3"),
    ('\u{041a}', "k"),
    ('\u{041c}', "m"),
    ('\u{041d}', "h"),
    ('\u{041e}', "o"),
    ('\u{0420}', "p"),
    ('\u{0421}', "c"),
    ('\u{0422}', "t"),
    ('\u{0423}', "y"),
    ('\u{0425}', "x"),
    ('\u{042b}', "bl"),
    ('\u{042c}', "b"),
    ('\u{042e}', "lo"),
    ('\u{0430}', "a"),
    ('\u{0431}', "6"),
    ('\u{0433}', "r"),
    ('\u{0435}', "e"),
    ('\u{043e}', "o"),
    ('\u{0440}', "p"),
    ('\u{0441}', "c"),
    ('\u{0443}', "y"),
    ('\u{0445}', "x"),
    ('\u{0448}', "w"),
    ('\u{0455}', "s"),
    ('\u{0456}', "i"),
    ('\u{0458}', "j"),
    ('\u{0461}', "w"),
    ('\u{0474}', "v"),
    ('\u{0475}', "v"),
    ('\u{0478}', "oy"),
    ('\u{0479}', "oy"),
    ('\u{04ae}', "y"),
    ('\u{04af}', "y"),
    ('\u{04ba}', "h"),
    ('\u{04bb}', "h"),
    ('\u{04bd}', "e"),
    ('\u{04c0}', "l"),
    ('\u{04cf}', "l"),
    ('\u{04d4}', "ae"),
    ('\u{04d5}', "ae"),
    ('\u{04e0}', "3"),
    ('\u{0501}', "d"),
    ('\u{050c}', "g"),
    ('\u{051a}', "q"),
    ('\u{051b}', "q"),
    ('\u{051c}', "w"),
    ('\u{051d}', "w"),
    ('\u{ff10}', "o"),
    ('\u{ff11}', "l"),
    ('\u{ff12}', "2"),
    ('\u{ff13}', "3"),
    ('\u{ff14}', "4"),
    ('\u{ff15}', "5"),
    ('\u{ff16}', "6"),
    ('\u{ff17}', "7"),
    ('\u{ff18}', "8"),
    ('\u{ff19}', "9"),
    ('\u{ff21}', "a"),
    ('\u{ff22}', "b"),
    ('\u{ff23}', "c"),
    ('\u{ff24}', "d"),
    ('\u{ff25}', "e"),
    ('\u{ff26}', "f"),
    ('\u{ff27}', "g"),
    ('\u{ff28}', "h"),
    ('\u{ff29}', "l"),
    ('\u{ff2a}', "j"),
    ('\u{ff2b}', "k"),
    ('\u{ff2c}', "l"),
    ('\u{ff2d}', "m"),
    ('\u{ff2e}', "n"),
    ('\u{ff2f}', "o"),
    ('\u{ff30}', "p"),
    ('\u{ff31}', "q"),
    ('\u{ff32}', "r"),
    ('\u{ff33}', "s"),
    ('\u{ff34}', "t"),
    ('\u{ff35}', "u"),
    ('\u{ff36}', "v"),
    ('\u{ff37}', "w"),
    ('\u{ff38}', "x"),
    ('\u{ff39}', "y"),
    ('\u{ff3a}', "z"),
    ('\u{ff3f}', "_"),
    ('\u{ff41}', "a"),
    ('\u{ff42}', "b"),
    ('\u{ff43}', "c"),
    ('\u{ff44}', "d"),
    ('\u{ff45}', "e"),
    ('\u{ff46}', "f"),
    ('\u{ff47}', "g"),
    ('\u{ff48}', "h"),
    ('\u{ff49}', "i"),
    ('\u{ff4a}', "j"),
    ('\u{ff4b}', "k"),
    ('\u{ff4c}', "l"),
    ('\u{ff4d}', "rn"),
    ('\u{ff4e}', "n"),
    ('\u{ff4f}', "o"),
    ('\u{ff50}', "p"),
    ('\u{ff51}', "q"),
    ('\u{ff52}', "r"),
    ('\u{ff53}', "s"),
    ('\u{ff54}', "t"),
    ('\u{ff55}', "u"),
    ('\u{ff56}', "v"),
    ('\u{ff57}', "w"),
    ('\u{ff58}', "x"),
    ('\u{ff59}', "y"),
    ('\u{ff5a}', "z"),
    ('\u{ff5c}', "l"),
];

fn prototype(character: char) -> Option<&'static str> {
    CONFUSABLES
        .binary_search_by(|(source, _)| source.cmp(&character))
        .ok()
        .map(|index| CONFUSABLES[index].1)
}

/// The comparison key for a handle: each character replaced by its prototype (looked up
/// as written, then lowercased), and the result lowercased.
pub fn skeleton(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for character in value.chars() {
        let found = prototype(character).or_else(|| {
            let mut lower = character.to_lowercase();
            match (lower.next(), lower.next()) {
                (Some(single), None) => prototype(single),
                _ => None,
            }
        });
        match found {
            Some(mapped) => out.push_str(mapped),
            None => out.extend(character.to_lowercase()),
        }
    }
    out
}

/// True when two different handles would look alike to a reader.
pub fn looks_alike(left: &str, right: &str) -> bool {
    left != right && skeleton(left) == skeleton(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_ascii_look_alikes_collide() {
        assert!(CONFUSABLES.windows(2).all(|pair| pair[0].0 < pair[1].0));
        assert_eq!(skeleton("n0va"), skeleton("nova"));
        assert!(looks_alike("n0va", "nova"));
        assert!(looks_alike("rnallory", "mallory"));
        assert!(looks_alike("pau1", "paul"));
        assert!(looks_alike("PAUL", "paul"));
        assert!(!looks_alike("nova", "nova"));
        assert!(!looks_alike("nova", "kit"));
    }

    #[test]
    fn cross_script_and_fullwidth_look_alikes_collide() {
        // Cyrillic a, e, o and p; Greek omicron; fullwidth letters.
        assert!(looks_alike("\u{0430}lice", "alice"));
        assert!(looks_alike("p\u{0435}t\u{0435}r", "peter"));
        assert!(looks_alike("n\u{03bf}va", "nova"));
        assert!(looks_alike("\u{ff4e}\u{ff4f}\u{ff56}\u{ff41}", "nova"));
        // A character outside the table is compared as itself.
        assert!(!looks_alike("n\u{00f6}va", "nova"));
    }
}
