use super::*;

// spec: task-screens/waiting-group/live-activity [unit]
#[tokio::test]
async fn the_live_activity_sends_the_iphone_the_three_counts_of_the_header() {
    let mut fixture = Fixture::start().await;
    for n in 0..2 { fixture.asking_task(&format!("ask-{n}"), n).await; }
    for n in 2..5 { fixture.working_task(&format!("work-{n}"), n).await; }
    for n in 0..4 { fixture.create_task(&format!("queue-{n}"), false).await; }
    let counts = crate::activity_push::current(&*fixture.domain, &fixture.work).await;
    let sent = crate::activity_push::payload(counts, "Mac mini", 1, 2);
    assert_eq!((&sent["needs_you"], &sent["working"], &sent["queued"]), (&json!(2), &json!(3), &json!(4)), "{sent}");
    assert!(sent.get("paused").is_none() && sent.get("other_waiting").is_none(), "{sent}");
    fixture.finish().await;
}
