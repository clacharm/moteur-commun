//! Tests de réception par l'API publique.
use sim_engine::{Command::SetEnabled, Engine, Error, Event::*, SimDuration, SimTime, SystemId};
use std::time::Duration;

fn nanos(value: u64) -> SimDuration {
    let Some(duration) = SimDuration::from_nanos(value) else {
        panic!("durée de test nulle")
    };
    duration
}

#[test]
fn commands_precede_ticks_and_retain_submission_order() {
    let mut engine = Engine::new(nanos(10));
    let id = SystemId(8);
    engine.register(id, nanos(5)).unwrap();
    engine.submit(SimTime(5), SetEnabled(id, false)).unwrap();
    engine.submit(SimTime(5), SetEnabled(id, true)).unwrap();
    engine.submit(SimTime(10), SetEnabled(id, false)).unwrap();
    engine.submit(SimTime(19), SetEnabled(id, true)).unwrap();
    let mut log = Vec::new();
    for target in [5, 5, 20] {
        engine
            .run_until(SimTime(target), |at, event| log.push((at.0, event)))
            .unwrap();
    }
    assert_eq!(
        log,
        [
            (5, EnabledChanged(id, false)),
            (5, EnabledChanged(id, true)),
            (5, Tick(id)),
            (10, EnabledChanged(id, false)),
            (19, EnabledChanged(id, true)),
            (20, Tick(id))
        ]
    );
}

#[test]
fn independent_schedules_replay_across_read_boundaries() {
    let replay = |order: [u64; 2], targets: &[u64]| {
        let mut engine = Engine::new(nanos(10));
        for id in order {
            engine.register(SystemId(id), nanos(id)).unwrap();
        }
        let mut log = Vec::new();
        for &target in targets {
            engine
                .run_until(SimTime(target), |at, event| log.push((at.0, event)))
                .unwrap();
        }
        log
    };
    let direct = replay([3, 2], &[6]);
    assert_eq!(direct, replay([2, 3], &[1, 2, 4, 5, 6]));
    assert_eq!(
        direct,
        [
            (2, Tick(SystemId(2))),
            (3, Tick(SystemId(3))),
            (4, Tick(SystemId(2))),
            (6, Tick(SystemId(2))),
            (6, Tick(SystemId(3)))
        ]
    );
}

#[test]
fn invalid_requests_leave_schedule_intact() {
    let mut engine = Engine::new(nanos(5));
    let id = SystemId(1);
    engine.register(id, nanos(5)).unwrap();
    assert_eq!(engine.register(id, nanos(2)), Err(Error::DuplicateSystem));
    assert_eq!(
        engine.submit(SimTime(2), SetEnabled(SystemId(9), false)),
        Err(Error::UnknownSystem)
    );
    assert_eq!(
        engine.submit(SimTime(0), SetEnabled(id, false)),
        Err(Error::ClosedTime)
    );
    let mut events = Vec::new();
    engine
        .run_until(SimTime(5), |_, event| events.push(event))
        .unwrap();
    assert_eq!(events, [Tick(id)]);
    assert_eq!(engine.run_until(SimTime(4), |_, _| {}), Err(Error::PastTarget));
    assert_eq!(engine.now(), SimTime(5));
    assert_eq!(engine.enabled(id), Some(true));
}

#[test]
fn pause_preserves_fractional_budget_across_manual_step() {
    let mut engine = Engine::new(nanos(10));
    assert_eq!(engine.step(|_, _| {}), Err(Error::Running));
    engine.set_speed(1.try_into().unwrap(), 3.try_into().unwrap());
    engine.drive(Duration::from_nanos(2), |_, _| {}).unwrap();
    engine.pause();
    engine.drive(Duration::MAX, |_, _| {}).unwrap();
    engine.run_until(SimTime(100), |_, _| {}).unwrap();
    assert_eq!(engine.now(), SimTime(0));
    engine.step(|_, _| {}).unwrap();
    assert!(engine.is_paused());
    engine.resume();
    engine.drive(Duration::from_nanos(1), |_, _| {}).unwrap();
    assert_eq!(engine.now(), SimTime(11));
    engine.set_speed(3.try_into().unwrap(), 1.try_into().unwrap());
    engine.drive(Duration::from_nanos(2), |_, _| {}).unwrap();
    assert_eq!(engine.now(), SimTime(17));
}

#[test]
fn final_representable_tick_is_delivered_once() {
    let mut engine = Engine::new(nanos(1));
    let end = SimTime(u64::MAX);
    engine.run_until(SimTime(u64::MAX - 1), |_, _| {}).unwrap();
    assert_eq!(engine.register(SystemId(2), nanos(2)), Err(Error::TimeOverflow));
    engine.register(SystemId(1), nanos(1)).unwrap();
    assert_eq!(engine.drive(Duration::MAX, |_, _| {}), Err(Error::TimeOverflow));
    let mut log = Vec::new();
    engine.run_until(end, |at, event| log.push((at, event))).unwrap();
    assert_eq!(log, [(end, Tick(SystemId(1)))]);
    engine.pause();
    assert_eq!(engine.step(|_, _| {}), Err(Error::TimeOverflow));
    assert_eq!(engine.now(), end);
}
