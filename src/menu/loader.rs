//! What the programs on a tape ask the filing system for, and which of those
//! requests a disc cannot answer (see `plan_menu.md`, section 7).

/// One request, sorted by what a disc would make of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// A file with a name: a disc can answer if the name is on it.
    Named,
    /// "The next file, whatever it is called": a tape's way, not a disc's.
    Blank,
}

/// Is this call asking for a file with no name? (`OSFILE ... ""`, `OSFIND ... ""`,
/// or a star command such as `*RUN ""` or `*LOAD` with nothing after it.)
pub fn classify(call: &str) -> Request {
    if let Some(command) = call.strip_prefix('*') {
        let mut words = command.split_whitespace();
        let verb = words.next().unwrap_or("").to_ascii_uppercase();

        let asks_for_a_file = ["RUN", "LOAD", "/", "CHAIN", "SAVE"].contains(&verb.as_str());
        let name = words.next().unwrap_or("");
        return if asks_for_a_file && (name.is_empty() || name == "\"\"") {
            Request::Blank
        } else {
            Request::Named
        };
    }
    if call.ends_with("\"\"") {
        Request::Blank
    } else {
        Request::Named
    }
}

/// The requests a program made after the user's own `CHAIN ""` (the first call).
pub fn requests(calls: &[String]) -> Vec<(Request, &str)> {
    calls
        .iter()
        .skip(1)
        .map(|c| (classify(c), c.as_str()))
        .collect()
}

/// Did a loader ask for a nameless file after the first?
pub fn asks_for_a_blank_name(calls: &[String]) -> bool {
    requests(calls).iter().any(|(r, _)| *r == Request::Blank)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nameless_requests_are_told_from_named_ones() {
        for blank in [
            "OSFILE load to &2000 \"\"",
            "OSFIND &40 \"\"",
            "*RUN \"\"",
            "*RUN",
            "*LOAD \"\" 1900",
            "*/",
            "*run",
        ] {
            assert_eq!(classify(blank), Request::Blank, "{blank}");
        }
        for named in [
            "OSFILE load to &2000 \"CODE\"",
            "*RUN CH2.32H",
            "*FX 200,3",
            "*TAPE",
            "*/|M",
            "*LOAD DATA 3000",
            "OSFIND &40 \"DATA\"",
        ] {
            assert_eq!(classify(named), Request::Named, "{named}");
        }
    }

    #[test]
    fn the_users_own_first_call_is_not_counted() {
        let calls: Vec<String> = ["OSFILE load to &1900 \"\"", "OSFILE load to &2000 \"CODE\""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(!asks_for_a_blank_name(&calls));
        let calls: Vec<String> = ["OSFILE load to &1900 \"\"", "*RUN \"\""]
            .iter()
            .map(|s| s.to_string())
            .collect();
        assert!(asks_for_a_blank_name(&calls));
        assert_eq!(requests(&calls).len(), 1);
        assert!(requests(&[]).is_empty());
    }
}
