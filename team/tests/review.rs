use team::{Decision, review};

#[test]
fn only_passing_current_revision_can_await_acceptance() {
    assert_eq!(review("R1", "R1", false), Decision::Rework);
    assert_eq!(review("R2", "R1", true), Decision::Stale);
    assert_eq!(review("R2", "R2", true), Decision::AwaitingAcceptance);
}

#[test]
fn only_exact_pass_is_accepted() {
    assert!(team::passed(" PASS\n"));
    assert!(!team::passed("NOT PASS"));
    assert!(!team::passed("PASS but failed"));
}
