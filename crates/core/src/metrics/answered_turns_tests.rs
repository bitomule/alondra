//! What the user's answers cost before their tasks work again, from the report's inputs.
use super::*;

const NOW: Millis = 100 * DAY_MS;
const MINUTE: Millis = 60_000;

fn answer(minutes_to_start: Option<Millis>, cache: Option<(i64, i64)>) -> AnswerRow {
    let answered_at = NOW - DAY_MS;
    AnswerRow { project: None, answered_at, started_at: minutes_to_start.map(|minutes| answered_at + minutes * MINUTE),
        written: cache.map(|(written, _)| written), read: cache.map(|(_, read)| read) }
}

fn week(answers: Vec<AnswerRow>) -> MetricsReport {
    let query = Query::parse("period=7d&compare=none").expect("a week is a query");
    report(&MetricsInputs { now: NOW, answers, ..MetricsInputs::default() }, &query)
}

fn figure(report: &MetricsReport, metric: Metric) -> Option<f64> {
    report.value(metric).and_then(|value| value.value)
}

// spec: metrics-report/answered-turns/wait-after-an-answer [unit]
#[test]
fn the_wait_is_the_median_from_each_answer_to_the_next_turn() {
    let report = week(vec![answer(Some(1), None), answer(Some(4), None), answer(Some(30), None)]);
    assert_eq!(figure(&report, Metric::Answers), Some(3.0));
    assert_eq!(figure(&report, Metric::AnswerWait), Some((4 * MINUTE) as f64));
}

// spec: metrics-report/answered-turns/cold-resumes-after-an-answer [unit]
#[test]
fn a_resume_is_cold_when_its_first_request_wrote_more_than_it_read() {
    let report = week(vec![answer(Some(1), Some((2_000, 150_000))), answer(Some(1), Some((3_000, 140_000))), answer(Some(1), Some((90_000, 0)))]);
    assert_eq!(figure(&report, Metric::ColdAnswerResumes), Some(1.0));
}

// spec: metrics-report/answered-turns/answer-without-a-turn-yet [unit]
#[test]
fn an_answer_whose_task_has_not_worked_again_is_left_out_of_the_wait() {
    let report = week(vec![answer(Some(2), None), answer(None, None)]);
    assert_eq!(figure(&report, Metric::Answers), Some(2.0));
    assert_eq!(figure(&report, Metric::AnswerWait), Some((2 * MINUTE) as f64));
}

// spec: metrics-report/answered-turns/nothing-to-count [unit]
#[test]
fn a_week_with_no_answer_has_no_wait_and_no_cold_resume() {
    let report = week(vec![]);
    assert_eq!(figure(&report, Metric::AnswerWait), None);
    assert_eq!(figure(&report, Metric::ColdAnswerResumes), None);
}
