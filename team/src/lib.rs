#[derive(Debug, PartialEq)]
pub enum Decision {
    Rework,
    Stale,
    AwaitingAcceptance,
}

pub fn review(current: &str, tested: &str, passed: bool) -> Decision {
    if current != tested {
        Decision::Stale
    } else if passed {
        Decision::AwaitingAcceptance
    } else {
        Decision::Rework
    }
}

pub fn passed(reply: &str) -> bool {
    reply.trim() == "PASS"
}
