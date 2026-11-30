use alondra_engine_ports::machine::MachineProbe;
use alondra_scenarios::runner::CalmMac;
use std::future::Future;
use std::task::{Context, Poll, Waker};

#[test]
fn a_started_sample_is_not_a_published_sample() {
    let mac = CalmMac::default();
    mac.sample();
    mac.1.publish();
    mac.sample();

    let mut ready = Box::pin(mac.wait_for_second_publication());
    let mut context = Context::from_waker(Waker::noop());
    assert!(matches!(ready.as_mut().poll(&mut context), Poll::Pending));
    mac.1.publish();
    assert!(matches!(ready.as_mut().poll(&mut context), Poll::Ready(())));
}

#[test]
fn a_checkpoint_waits_for_every_sample_that_started() {
    let mac = CalmMac::default();
    let mut context = Context::from_waker(Waker::noop());
    let mut idle = Box::pin(mac.wait_for_published_samples());
    assert!(matches!(idle.as_mut().poll(&mut context), Poll::Ready(())), "no sample started, none to wait for");
    mac.sample();
    let mut waiting = Box::pin(mac.wait_for_published_samples());
    assert!(matches!(waiting.as_mut().poll(&mut context), Poll::Pending));
    mac.1.publish();
    assert!(matches!(waiting.as_mut().poll(&mut context), Poll::Ready(())));
}

#[test]
fn an_advance_wakes_a_loop_at_each_of_its_deadlines_as_real_time_does() {
    use alondra_core::clock::{self, VirtualRuntime};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    let runtime = VirtualRuntime::new(1_794_733_200_000).unwrap();
    let woke = runtime.block_on(async {
        let woke = Arc::new(Mutex::new(Vec::new()));
        let start = clock::instant();
        let record = woke.clone();
        tokio::spawn(async move {
            loop {
                clock::sleep(Duration::from_secs(600)).await;
                record.lock().unwrap().push((clock::instant() - start).as_secs());
            }
        });
        tokio::task::yield_now().await;
        let settled = alondra_scenarios::runner::advance_by_deadlines(Duration::from_secs(3600), async || Ok::<(), ()>(())).await;
        assert_eq!(settled, Ok(true), "the loop's deadlines fell inside the advance");
        woke.lock().unwrap().clone()
    });
    assert_eq!(woke, vec![600, 1200, 1800, 2400, 3000, 3600], "a loop that waits 10 minutes wakes six times in an hour, each at its own minute");
}
