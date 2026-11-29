//! A street address: `22 Birch Hollow Road` and `Calle Ejemplo 14`, a house number and one to three capitalised words
//! around a street word (`step 2 down the lane` is not one).

const STREET_SUFFIX: &[&str] = &[
    "road",
    "street",
    "avenue",
    "lane",
    "boulevard",
    "rd",
    "ave",
    "blvd",
    "straße",
    "strasse",
    "gasse",
];
const STREET_PREFIX: &[&str] = &["calle", "rua", "rue", "avenida", "paseo"];

const NOT_A_HOUSE_NUMBER: &[&str] = &[
    "step", "steps", "line", "lines", "page", "pages", "item", "section", "chapter", "part",
    "phase", "round", "version", "v", "no", "number", "row", "rows", "top", "last", "first",
];

fn word(t: &str) -> &str {
    t.trim_matches(|c: char| !c.is_alphanumeric())
}

fn is_number(t: &str) -> bool {
    let n = word(t);
    let d = n.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    !d.is_empty() && d.len() <= 5 && n.len() <= d.len() + 1 && d.chars().all(|c| c.is_ascii_digit())
}

fn is_name_word(t: &str) -> bool {
    let w = word(t);
    w.chars().count() >= 2 && w.chars().all(|c| c.is_alphabetic())
}

fn capitalised(t: &str) -> bool {
    word(t).chars().next().is_some_and(char::is_uppercase)
}

fn tokens(s: &str) -> Vec<&str> {
    let cut = |c: char| c == ' ' || "'\"()[]{}".contains(c);
    s.split(cut).filter(|t| !t.is_empty()).collect()
}

/// The lower-cased tokens and the same tokens as written, side by side.
struct Words<'a> {
    toks: Vec<&'a str>,
    orig: Vec<&'a str>,
}

impl Words<'_> {
    /// A capitalised name word at `x`.
    fn named(&self, x: usize) -> bool {
        is_name_word(self.toks[x]) && capitalised(self.orig[x])
    }

    /// The token indexes after `k` a street word may sit at (up to four).
    fn after(&self, k: usize) -> std::ops::Range<usize> {
        k + 1..self.toks.len().min(k + 5)
    }

    /// `22 Birch Hollow Road`: a house number at `k`, then capitalised words, the second or a later one a street word.
    fn numbered(&self, k: usize) -> bool {
        let house = is_number(self.toks[k])
            && !(k > 0 && NOT_A_HOUSE_NUMBER.contains(&word(self.toks[k - 1])));
        house
            && self
                .after(k)
                .take_while(|x| self.named(*x))
                .skip(1)
                .any(|x| STREET_SUFFIX.contains(&word(self.toks[x])))
    }

    /// `Calle Ejemplo 14`: a capitalised street word at `k`, capitalised words, then a house number after at least one.
    fn prefixed(&self, k: usize) -> bool {
        if !(STREET_PREFIX.contains(&word(self.toks[k])) && capitalised(self.orig[k])) {
            return false;
        }
        let number = |x: usize| x > k + 1 && is_number(self.toks[x]);
        self.after(k)
            .find(|x| number(*x) || !self.named(*x))
            .is_some_and(number)
    }
}

pub(super) fn street_address(fold: &str, norm: &str) -> bool {
    let words = Words {
        toks: tokens(norm),
        orig: tokens(fold),
    };
    (0..words.toks.len()).any(|k| words.numbered(k) || words.prefixed(k))
}
