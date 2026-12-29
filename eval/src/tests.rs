use super::*;
use grade::{Judge, Suite, Verdict, builtins};
use serde_json::json;

#[test]
fn suites_validate_before_inference() {
    let mut suites = builtins().unwrap();
    for suite in &suites {
        suite.validate().unwrap();
    }
    let bad = &mut suites[0];
    bad.cases[0].messages.clear();
    assert!(bad.validate().is_err());
    let empty: Suite = serde_json::from_value(json!({"name":"empty","cases":[]})).unwrap();
    assert!(empty.validate().is_err());
}

#[test]
fn only_valid_whole_json_or_exact_text_passes() {
    let json = Judge::Json {
        expected: json!({"a":1,"b":true}),
    };
    assert!(json.answer(r#"{"b":true, "a":1}"#).passed());
    assert!(!json.answer(r#"{"a":1,"b":"true"}"#).passed());
    assert!(!json.answer("```json\n{}\n```").passed());
    let text = Judge::Text {
        expected: "YES".into(),
    };
    assert!(text.answer(" YES\n").passed());
    assert!(!text.answer("Yes").passed());
}

#[test]
fn code_grading_checks_all_outputs_and_hides_solutions() {
    let suites = builtins().unwrap();
    let judge = &suites[1].cases[0].judge;
    let cmd = judge.command().unwrap();
    assert!(!cmd.contains("expected"));
    assert!(cmd.len() <= 2048);
    assert!(judge.code(0, "[0,0,29]").passed());
    assert!(!judge.code(0, "[0,0]").passed());
    assert!(!judge.code(0, "[0,12,29]").passed());
    assert!(!judge.code(1, "[0,0,29]").passed());
    assert!(matches!(judge.code(127, ""), Verdict::Error(_)));
}

#[test]
fn interrupted_work_is_never_replayed_or_promoted() {
    let mut c = Catalog::new("codex").unwrap();
    let run = c.start(0, vec![0]).unwrap();
    assert!(c.start(0, vec![0]).is_err());
    assert!(c.recover());
    assert!(c.job.is_none());
    assert_eq!(c.runs[run].status, "interrupted");
    assert!(c.promote(run).is_err());
    assert!(c.start(0, vec![0, 0]).is_err());
    assert!(c.start(99, vec![0]).is_err());
}

#[test]
fn improvement_excludes_reference_answers_and_infrastructure_failures() {
    let mut c = Catalog::new("codex").unwrap();
    let r = c.start(0, vec![0]).unwrap();
    c.job = None;
    c.runs[r].status = "completed".into();
    c.runs[r].rows[1].verdict = Some(Verdict::Unknown);
    assert!(c.improve(r, 0).is_err());
    c.runs[r].rows[0].verdict = Some(Verdict::Failed(vec!["invalid JSON".into()]));
    let prompt = c.improve(r, 0).unwrap();
    assert!(prompt.contains("invalid JSON"));
    assert!(!prompt.contains("JUNIPER"));
    assert!(!prompt.contains("expected"));
    assert_eq!(c.baseline, 0);
    assert!(c.recover());
    assert_eq!(c.runs[r].status, "completed");
    assert!(c.runs[r].proposals.last().unwrap().candidate.is_none());
}

#[test]
fn only_complete_graded_pairs_can_update_the_current_baseline() {
    let mut c = Catalog::new("codex").unwrap();
    c.agents.push(c.agents[0].clone());
    let r = c.start(0, vec![0, 1]).unwrap();
    assert!(c.promote(r).is_err());
    c.job = None;
    c.runs[r].status = "completed".into();
    for row in &mut c.runs[r].rows {
        row.verdict = Some(Verdict::Passed);
    }
    c.runs[r].rows[1].verdict = Some(Verdict::TimedOut);
    assert!(c.promote(r).is_err());
    c.runs[r].rows[1].verdict = Some(Verdict::Passed);
    assert_eq!(c.baseline, 0);
    c.promote(r).unwrap();
    assert_eq!(c.baseline, 1);
    assert!(c.promote(r).is_err());
}

#[test]
fn oversized_grader_command_rejected_before_start() {
    let suite = serde_json::from_value::<Suite>(json!({
        "name":"limit","cases":[{"name":"max","messages":["solve"],"judge":{
        "kind":"javascript","starter":"export function solve(){}",
        "checks":[{"name":"big","input":"a".repeat(2048),"expected":0}]
        }}]
    }))
    .unwrap();
    assert!(suite.validate().is_err());
}
