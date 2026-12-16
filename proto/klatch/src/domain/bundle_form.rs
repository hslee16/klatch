//! Which form of key bundle a credential was issued with (#2853), as the issue's audit row records it, so that
//! `klatch doctor` can say when keyed and keyless ones are mixed. A word only: no key or token.

/// The form of the bundle a credential was issued with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BundleForm {
    /// Format 1: the bundle holds the store key.
    Keyed,
    /// Format 2: no store key.
    Keyless,
}

impl BundleForm {
    /// The word the audit detail of an issue carries.
    pub fn word(self) -> &'static str {
        match self {
            Self::Keyed => "bundle=keyed",
            Self::Keyless => "bundle=keyless",
        }
    }

    /// The form an issue's audit detail records; `None` when it records none (an issue by an earlier klatch), which is
    /// not a form and must not be read as one.
    pub fn from_detail(detail: &str) -> Option<Self> {
        detail.split_whitespace().find_map(|w| {
            [Self::Keyed, Self::Keyless]
                .into_iter()
                .find(|f| f.word() == w)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_recorded_word_reads_back_from_the_audit_detail() {
        for form in [BundleForm::Keyed, BundleForm::Keyless] {
            let detail = format!("by boss; clearance=internal ttl=60s {}", form.word());
            assert_eq!(BundleForm::from_detail(&detail), Some(form));
        }
    }

    #[test]
    fn a_detail_without_the_exact_word_records_no_form() {
        for detail in [
            "",
            "clearance=internal parent=none ttl=60s max-life=60s",
            "bundle=other",
            "bundle=keylessly",
            "parent=bundle=keyless",
        ] {
            assert_eq!(BundleForm::from_detail(detail), None, "{detail}");
        }
    }
}
