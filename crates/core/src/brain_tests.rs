use super::*;

const DT: f32 = 1.0 / 120.0;

fn ledge(surface: u64, x0: f32, x1: f32, y: f32) -> Ledge {
    Ledge {
        surface: Some(surface),
        origin_x: x0,
        x0,
        x1,
        y,
    }
}

#[test]
fn hop_reaches_target() {
    let tuning = Tuning::default();
    let config = Behaviour::default();
    for (x, y) in [(60.0, 0.0), (-48.0, -20.0), (65.0, 25.0), (125.0, 0.0)] {
        let delta = Vec2::new(x, y);
        let velocity = hop_velocity(delta, DT, &tuning, &config).expect("reachable ledge");
        let platform = ledge(1, x - 6.0, x + 6.0, y);
        let mut pet = Pet::new(Vec2::ZERO);
        pet.vel = velocity;
        for _ in 0..120 {
            pet.step(DT, std::slice::from_ref(&platform), &[], Intent::default());
            if matches!(pet.ground, Ground::Ledge { .. }) {
                break;
            }
        }
        assert!(matches!(pet.ground, Ground::Ledge { .. }));
        assert!(
            pet.pos.abs_diff_eq(delta, 3.0),
            "{:?} missed {delta:?}",
            pet.pos
        );
    }

    for delta in [
        Vec2::new(150.0, 0.0),
        Vec2::new(5.0, -90.0),
        Vec2::new(125.0, -50.0),
    ] {
        assert!(hop_velocity(delta, DT, &tuning, &config).is_none());
    }
}

#[test]
fn sleeps_then_wakes_near_pointer() {
    let mut brain = Brain::new(
        1,
        Behaviour {
            idle_seconds: [5.0, 5.0],
            sleep_after_idle: 0.5,
            ..Behaviour::default()
        },
    );
    let mut pet = Pet::new(Vec2::new(50.0, 20.0));
    pet.ground = Ground::Ledge {
        surface: Some(1),
        rel_x: 50.0,
    };
    let ledges = [ledge(1, 0.0, 100.0, 20.0)];
    for (dt, pointer, mode) in [
        (0.24, None, Mode::Idle),
        (0.26, None, Mode::Sleep),
        (0.1, Some(Vec2::new(20.0, 20.0)), Mode::Sleep),
        (0.1, Some(Vec2::new(19.0, 20.0)), Mode::Curious),
    ] {
        assert_eq!(brain.decide(dt, &mut pet, &ledges, pointer, &[]).1, mode);
    }
    assert!(matches!(pet.facing, Facing::Left));
}

#[test]
fn a_nap_ends_without_pointer_input() {
    let mut brain = Brain::new(
        1,
        Behaviour {
            idle_seconds: [5.0, 5.0],
            sleep_after_idle: 0.5,
            nap_seconds: 0.5,
            ..Behaviour::default()
        },
    );
    let mut pet = Pet::new(Vec2::new(50.0, 20.0));
    pet.ground = Ground::Ledge {
        surface: Some(1),
        rel_x: 50.0,
    };
    let ledges = [ledge(1, 0.0, 100.0, 20.0)];
    for (dt, mode) in [(0.5, Mode::Sleep), (0.25, Mode::Sleep), (0.25, Mode::Idle)] {
        assert_eq!(brain.decide(dt, &mut pet, &ledges, None, &[]).1, mode);
    }
}

#[test]
fn inspects_an_edge_before_turning_back() {
    let mut brain = Brain::new(3, Behaviour::default());
    brain.mode = Mode::Walk;
    brain.dir = 1;
    let mut pet = Pet::new(Vec2::new(100.0, 50.0));
    pet.ground = Ground::Ledge {
        surface: Some(1),
        rel_x: 100.0,
    };
    let ledges = [ledge(1, 0.0, 100.0, 50.0)];
    let (intent, mode) = brain.decide(DT, &mut pet, &ledges, None, &[PetEvent::AtEdge { dir: 1 }]);
    assert_eq!((intent.walk, intent.jump, mode), (0, None, Mode::Lookout));
    assert_eq!(
        brain.decide(0.6, &mut pet, &ledges, None, &[]).1,
        Mode::Lookout
    );
    assert_eq!(
        brain.decide(1.3, &mut pet, &ledges, None, &[]).1,
        Mode::BackOff
    );
    assert_eq!(
        brain.decide(0.7, &mut pet, &ledges, None, &[]).1,
        Mode::Walk
    );
    assert_eq!(brain.decide(DT, &mut pet, &ledges, None, &[]).0.walk, -1);
}

#[test]
fn commits_to_a_higher_ledge_only_while_it_is_reachable() {
    let ledges = [ledge(1, 0.0, 100.0, 90.0), ledge(2, 60.0, 95.0, 52.0)];
    for removes_window in [false, true] {
        let mut brain = Brain::new(3, Behaviour::default());
        let mut pet = Pet::new(Vec2::new(50.0, 90.0));
        pet.ground = Ground::Ledge {
            surface: Some(1),
            rel_x: 50.0,
        };
        brain.ledge_jump = brain.climb(DT, pet.pos, &ledges[0], &ledges, &pet.tuning);
        assert!(brain.ledge_jump.is_some());
        brain.mode = Mode::Lookout;
        brain.remaining = 0.0;
        assert_eq!(
            brain.decide(DT, &mut pet, &ledges, None, &[]).1,
            Mode::Commit
        );
        brain.remaining = 0.0;
        let available = if removes_window {
            &ledges[..1]
        } else {
            &ledges[..]
        };
        let (intent, mode) = brain.decide(DT, &mut pet, available, None, &[]);
        if removes_window {
            assert_eq!((mode, intent.jump), (Mode::BackOff, None));
        } else {
            assert_eq!(mode, Mode::Play);
            let landed = project_landing(
                DT,
                pet.pos,
                intent.jump.expect("planned hop"),
                &ledges,
                &pet.tuning,
            );
            assert!(landed.is_some_and(|point| point.y == 52.0));
        }
    }
}

#[test]
fn plays_or_grooms_on_an_open_perch() {
    use crate::config::Weights;

    for (play, groom, expected) in [(1.0, 0.0, Mode::Play), (0.0, 1.0, Mode::Groom)] {
        let mut brain = Brain::new(
            3,
            Behaviour {
                idle_seconds: [0.0, 0.0],
                weights: Weights {
                    walk: 0.0,
                    run: 0.0,
                    sit: 0.0,
                    play,
                    groom,
                    ..Weights::default()
                },
                ..Behaviour::default()
            },
        );
        let mut pet = Pet::new(Vec2::new(50.0, 50.0));
        pet.ground = Ground::Ledge {
            surface: Some(1),
            rel_x: 50.0,
        };
        let ledges = [ledge(1, 0.0, 100.0, 50.0)];
        let (intent, mode) = brain.decide(DT, &mut pet, &ledges, None, &[]);
        assert_eq!(mode, expected);
        assert_eq!(
            intent
                .jump
                .is_some_and(|jump| jump.x == 0.0 && jump.y < 0.0),
            play > 0.0
        );
    }
}

#[test]
fn brain_intents_are_accepted_by_physics() {
    let ledges = [ledge(1, 0.0, 100.0, 50.0), ledge(2, -100.0, 250.0, 95.0)];
    for seed in 0..12 {
        let config = Behaviour {
            idle_seconds: [0.01, 0.02],
            sleep_after_idle: 200.0,
            curious_radius: 0.0,
            ..Behaviour::default()
        };
        let mut brain = Brain::new(seed, config);
        let mut pet = Pet::new(Vec2::new(50.0, 50.0));
        pet.ground = Ground::Ledge {
            surface: Some(1),
            rel_x: 50.0,
        };
        let mut events = Vec::new();
        for _ in 0..600 {
            let (intent, _) = brain.decide(DT, &mut pet, &ledges, None, &events);
            assert!((-1..=1).contains(&intent.walk));
            let jump = intent.jump;
            events = pet.step(DT, &ledges, &[], intent);
            if let Some(jump) = jump {
                assert!(jump.is_finite());
                assert_eq!(pet.ground, Ground::Air);
            }
        }
    }
}

#[test]
fn parked_pointer_does_not_keep_pet_curious() {
    let mut brain = Brain::new(
        1,
        Behaviour {
            curious_seconds: 0.1,
            idle_seconds: [5.0, 5.0],
            ..Behaviour::default()
        },
    );
    let mut pet = Pet::new(Vec2::new(50.0, 20.0));
    pet.ground = Ground::Ledge {
        surface: Some(1),
        rel_x: 50.0,
    };
    let ledges = [ledge(1, 0.0, 100.0, 20.0)];
    for (x, expected) in [
        (95.0, Mode::Curious),
        (95.0, Mode::Curious),
        (95.0, Mode::Idle),
        (95.0, Mode::Idle),
        (93.0, Mode::Curious),
    ] {
        assert_eq!(
            brain
                .decide(0.06, &mut pet, &ledges, Some(Vec2::new(x, 20.0)), &[])
                .1,
            expected
        );
    }
}

#[test]
fn projected_landing_checks_what_the_pet_hits_first() {
    let tuning = Tuning::default();
    let jump =
        hop_velocity(Vec2::new(60.0, 0.0), DT, &tuning, &Behaviour::default()).expect("valid hop");
    let ledges = [ledge(1, 57.0, 66.0, 0.0), ledge(2, 49.0, 56.0, -8.0)];
    for (world, expected_y) in [(&ledges[..1], 0.0), (&ledges[..], -8.0)] {
        let landing = project_landing(DT, Vec2::ZERO, jump, world, &tuning).expect("landed");
        assert_eq!(landing.y, expected_y);
    }
}

#[test]
fn startle_cooldown_outlasts_the_hop() {
    let mut brain = Brain::new(
        1,
        Behaviour {
            startle_cooldown: 1.0,
            ..Behaviour::default()
        },
    );
    let mut pet = Pet::new(Vec2::new(50.0, 20.0));
    pet.ground = Ground::Ledge {
        surface: Some(1),
        rel_x: 50.0,
    };
    let ledges = [ledge(1, 0.0, 100.0, 20.0)];
    let mut events = Vec::new();
    let mut tick = |x| {
        let (intent, _) = brain.decide(DT, &mut pet, &ledges, Some(Vec2::new(x, 20.0)), &events);
        let jumped = intent.jump.is_some();
        events = pet.step(DT, &ledges, &[], intent);
        jumped
    };
    assert!(!tick(40.0));
    assert!(tick(60.0));
    for _ in 0..72 {
        assert!(!tick(60.0));
    }
    assert!(!tick(40.0));
    for _ in 0..60 {
        assert!(!tick(40.0));
    }
    assert!(tick(60.0));
}

#[test]
fn pointer_wakes_human_without_triggering_a_startle() {
    let config = Behaviour {
        idle_seconds: [20.0, 20.0],
        sleep_after_idle: 0.1,
        ..Behaviour::default()
    };
    let mut brain = Brain::new(1, config);
    brain.react_to_pointer = false;
    let mut pet = Pet::new(Vec2::new(50.0, 20.0));
    pet.ground = Ground::Ledge {
        surface: Some(1),
        rel_x: 50.0,
    };
    let ledges = [ledge(1, 0.0, 100.0, 20.0)];
    for (x, expected) in [(35.0, Mode::Idle), (35.0, Mode::Sleep), (63.0, Mode::Idle)] {
        let (intent, mode) = brain.decide(0.06, &mut pet, &ledges, Some(Vec2::new(x, 20.0)), &[]);
        assert_eq!(mode, expected);
        assert!(intent.jump.is_none());
    }
}
ccc