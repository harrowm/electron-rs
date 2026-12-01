//! Names in the TOSEC collection: `Title (year)(publisher)[flags].uef`.
//!
//! `Network, The (1985)(Acornsoft - Superior Software)` is "The Network" from
//! 1985; the publisher field can list several companies separated by ` - `;
//! the bracketed flags say what is different about this copy: `[a]` an
//! alternate version, `[h]` a hack, `[b]` a bad dump, `[cr]` cracked, and so on.

/// What a TOSEC file name says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TosecName {
    pub title: String,
    /// `1983`, or `198x` when the year is only known to the decade.
    pub year: String,
    /// The companies, in the order given (`["Acornsoft", "Superior Software"]`).
    pub publishers: Vec<String>,
    pub flags: Vec<String>,
}

impl TosecName {
    /// Parse the last part of an archive path (the `.uef` is optional).
    pub fn parse(path: &str) -> Option<TosecName> {
        let file = path.rsplit('/').next()?;
        let stem = file
            .strip_suffix(".uef")
            .or_else(|| file.strip_suffix(".UEF"))
            .unwrap_or(file);
        let first_group = stem.find(" (")?;
        let title = tidy_title(stem[..first_group].trim());
        let (mut parens, mut flags) = (Vec::new(), Vec::new());
        let mut rest = &stem[first_group..];
        while let Some(open) = rest.find(['(', '[']) {
            let close_char = if rest[open..].starts_with('(') {
                ')'
            } else {
                ']'
            };
            let Some(close) = rest[open..].find(close_char) else {
                break;
            };
            let text = rest[open + 1..open + close].to_string();
            if close_char == ')' {
                parens.push(text);
            } else {
                flags.push(text);
            }
            rest = &rest[open + close + 1..];
        }
        let year = parens.first()?.clone();
        let publishers = parens
            .get(1)
            .map(|p| p.split(" - ").map(|s| s.trim().to_string()).collect())
            .unwrap_or_default();
        if title.is_empty() {
            return None;
        }
        Some(TosecName {
            title,
            year,
            publishers,
            flags,
        })
    }

    /// The company a title is filed under: the first one named, so a joint
    /// release is on the menu once. `-` in TOSEC means "not known".
    pub fn owner(&self) -> String {
        match self.publishers.first().map(|p| p.trim()) {
            Some(p) if !p.is_empty() && p != "-" => p.to_string(),
            _ => "Unknown".to_string(),
        }
    }

    /// Is this copy marked a bad dump (`[b]`, `[b1]`...)? Such an image is damaged or
    /// incomplete, so it is left out of the process altogether.
    pub fn is_bad_dump(&self) -> bool {
        self.flags
            .iter()
            .any(|f| f.starts_with('b') && f[1..].chars().all(|c| c.is_ascii_digit()))
    }

    /// Is `company` the one this title is filed under (ignoring case)?
    pub fn published_by(&self, company: &str) -> bool {
        self.owner().eq_ignore_ascii_case(company)
    }

    /// How good this copy is: lower is better. A plain copy beats an
    /// alternate, which beats a hack, which beats a bad dump.
    pub fn rank(&self) -> u32 {
        self.flags
            .iter()
            .map(|f| match f.chars().next() {
                Some('a') => 1,
                Some('h') | Some('c') => 10,
                Some('b') | Some('o') | Some('p') => 50,
                _ => 5,
            })
            .sum()
    }
}

/// The company a list of publishers is filed under (see [`TosecName::owner`]).
pub fn owner_of(publishers: &[String]) -> String {
    TosecName {
        title: String::new(),
        year: String::new(),
        publishers: publishers.to_vec(),
        flags: vec![],
    }
    .owner()
}

/// `Network, The` becomes `The Network`.
fn tidy_title(title: &str) -> String {
    for article in ["The", "A", "An"] {
        if let Some(rest) = title.strip_suffix(&format!(", {article}")) {
            return format!("{article} {rest}");
        }
    }
    title.to_string()
}

/// A short name for ids and sorting: lower case letters and digits only.
pub fn slug(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bad_dump_is_recognised() {
        let flags = |text: &str| TosecName::parse(text).unwrap().is_bad_dump();
        assert!(flags("Airlift (19xx)(Superior Software)[b].ssd"));
        assert!(flags("X (1984)(Y)[b2][a].uef"));
        assert!(!flags("X (1984)(Y)[a].uef"));
        assert!(
            !flags("X (1984)(Y)[bf].uef"),
            "[bf] is a bad-dump fix, not a bad dump"
        );
        assert!(!flags("X (1984)(Y).uef"));
    }

    #[test]
    fn a_title_is_filed_under_its_first_publisher() {
        let n = TosecName::parse("Network, The (1985)(Acornsoft - Superior Software).uef").unwrap();
        assert_eq!(n.owner(), "Acornsoft");
        assert!(n.published_by("acornsoft") && !n.published_by("Superior Software"));
        let n = TosecName::parse("Mystery (1985)(-).uef").unwrap();
        assert_eq!(n.owner(), "Unknown");
        assert!(n.published_by("unknown"));
    }

    #[test]
    fn a_plain_name() {
        let n = TosecName::parse("Arcadians (198x)(Acornsoft)/Arcadians (198x)(Acornsoft).uef")
            .unwrap();
        assert_eq!(n.title, "Arcadians");
        assert_eq!(n.year, "198x");
        assert_eq!(n.publishers, ["Acornsoft"]);
        assert!(n.flags.is_empty());
        assert_eq!(n.rank(), 0);
    }

    #[test]
    fn several_publishers_flags_and_a_trailing_article() {
        let n = TosecName::parse("Network, The (1985)(Acornsoft - Superior Software)[a][h].uef")
            .unwrap();
        assert_eq!(n.title, "The Network");
        assert_eq!(n.year, "1985");
        assert_eq!(n.publishers, ["Acornsoft", "Superior Software"]);
        assert_eq!(n.flags, ["a", "h"]);
        assert!(n.published_by("acornsoft") && !n.published_by("Superior Software"));
        assert!(!n.published_by("Icon"));
    }

    #[test]
    fn three_companies_and_punctuation_in_the_title() {
        let n = TosecName::parse("Zalaga (1987)(Aardvark - Acornsoft - Superior Software)/x.uef");
        assert!(n.is_none(), "the file name part, not the folder, is parsed");
        let n = TosecName::parse(
            "Grandmaster Quiz Series - History Quiz (1983)(Acornsoft - Ivan Berg Software).uef",
        )
        .unwrap();
        assert_eq!(n.title, "Grandmaster Quiz Series - History Quiz");
        assert_eq!(n.publishers.len(), 2);
    }

    #[test]
    fn flags_rank_the_copies() {
        let rank = |s: &str| TosecName::parse(s).unwrap().rank();
        let plain = rank("X (1983)(A).uef");
        let alternate = rank("X (1983)(A)[a].uef");
        let hack = rank("X (1983)(A)[h].uef");
        let bad = rank("X (1983)(A)[b].uef");
        assert!(plain < alternate && alternate < hack && hack < bad);
    }

    #[test]
    fn names_that_are_not_tosec_are_refused() {
        assert!(TosecName::parse("readme.txt").is_none());
        assert!(TosecName::parse("(1983)(x).uef").is_none());
    }

    #[test]
    fn slugs_keep_letters_and_digits() {
        assert_eq!(slug("Paul Daniel's Magic Show"), "pauldanielsmagicshow");
        assert_eq!(slug("3D Dotty"), "3ddotty");
    }
}
