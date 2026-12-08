//! Energy: `shared/test/energy.test.ts`, `bank.test.ts` and the energy actions of `actions.test.ts`.

mod common;

use common::{DAY, MIN, estimate, game, game_with, resource, snapshot, state, utc};
use memoria_core::energy::{
    BankKind, energy_bank, latest_snapshots, measured_snapshot, project_energy, reading_taken_at, set_energy,
    sleep_check, spend_energy,
};
use memoria_core::periods::ResetRules;
use memoria_core::types::{Resource, ResourceKind, Snapshot};

fn bar(cap: f64, regen_minutes: f64) -> Resource {
    Resource {
        cap,
        regen_minutes,
        ..resource()
    }
}

fn reading(value: f64, taken_at: f64, reserve: Option<f64>) -> Snapshot {
    Snapshot {
        reserve,
        ..snapshot(value, taken_at)
    }
}

#[test]
fn returns_an_unknown_state_without_a_snapshot() {
    let p = project_energy(&bar(200.0, 8.0), None, 1000.0, None);
    assert!(!p.has_snapshot);
    assert_eq!(p.value, 0.0);
    assert_eq!(p.ms_to_full, None);
    // An unread resource is not full, however low its cap.
    assert!(!project_energy(&bar(0.0, 0.0), None, 1000.0, None).is_full);
}

mod weekly_refill {
    use super::*;

    /// NTE City Stamina: wiped and refilled at the Monday 04:00 server reset.
    fn nte() -> ResetRules {
        ResetRules::from(&game())
    }

    fn weekly() -> Resource {
        Resource {
            name: "City Stamina".into(),
            cap: 100.0,
            regen_minutes: 0.0,
            kind: Some(ResourceKind::Weekly),
            ..resource()
        }
    }

    fn monday() -> f64 {
        utc("2026-07-06T03:00:00") // 04:00 UTC+1
    }

    #[test]
    fn reads_a_pre_reset_snapshot_back_at_cap() {
        let spent = reading(12.0, monday() - MIN, None);
        let p = project_energy(&weekly(), Some(&spent), monday() + MIN, Some(&nte()));
        assert_eq!(
            (p.value, p.is_full, p.weekly_reset_at),
            (100.0, true, Some(utc("2026-07-13T03:00:00")))
        );
    }

    #[test]
    fn keeps_a_reading_taken_inside_the_week() {
        let spent = reading(12.0, monday() + MIN, None);
        assert_eq!(
            project_energy(&weekly(), Some(&spent), monday() + 2.0 * MIN, Some(&nte())).value,
            12.0
        );
    }

    #[test]
    fn carries_what_is_left_at_the_refill_into_the_reserve() {
        let stored = Resource {
            reserve_cap: 1000.0,
            ..weekly()
        };
        let left = reading(12.0, monday() - MIN, Some(30.0));
        let p = project_energy(&stored, Some(&left), monday() + MIN, Some(&nte()));
        assert_eq!((p.value, p.reserve), (100.0, Some(42.0)));
        // A week with no play keeps the whole refill too, up to the reserve's cap.
        let week_later = monday() + 7.0 * DAY + MIN;
        assert_eq!(
            project_energy(&stored, Some(&left), week_later, Some(&nte())).reserve,
            Some(142.0)
        );
        let small = Resource {
            reserve_cap: 120.0,
            ..stored.clone()
        };
        assert_eq!(
            project_energy(&small, Some(&left), week_later, Some(&nte())).reserve,
            Some(120.0)
        );
        // Inside the week nothing has carried yet.
        let inside = reading(12.0, monday() + MIN, Some(30.0));
        assert_eq!(
            project_energy(&stored, Some(&inside), monday() + 2.0 * MIN, Some(&nte())).reserve,
            Some(30.0)
        );
        assert_eq!(
            project_energy(&weekly(), Some(&left), monday() + MIN, Some(&nte())).reserve,
            None
        );
    }
}

#[test]
fn projects_regen_forward_from_the_snapshot() {
    // 80 minutes later at 8 min/point → +10 points.
    let p = project_energy(&bar(200.0, 8.0), Some(&reading(100.0, 0.0, None)), 80.0 * MIN, None);
    assert_eq!((p.value, p.is_full), (110.0, false));
}

#[test]
fn floors_partial_points_but_exposes_the_precise_value() {
    let p = project_energy(&bar(200.0, 8.0), Some(&reading(0.0, 0.0, None)), 12.0 * MIN, None);
    assert_eq!((p.value, p.precise), (1.0, 1.5));
}

#[test]
fn clamps_at_cap_and_counts_overflow() {
    // 10 points (80 min) to cap; 160 min → 10 wasted.
    let p = project_energy(&bar(200.0, 8.0), Some(&reading(190.0, 0.0, None)), 160.0 * MIN, None);
    assert_eq!(
        (p.value, p.is_full, p.ms_to_full, p.overflow),
        (200.0, true, Some(0.0), 10.0)
    );
}

#[test]
fn computes_the_exact_time_to_full() {
    let p = project_energy(
        &bar(200.0, 8.0),
        Some(&reading(150.0, 1000.0 * MIN, None)),
        1004.0 * MIN,
        None,
    );
    assert_eq!(p.full_at, Some(1400.0 * MIN));
    assert_eq!(p.ms_to_full, Some(396.0 * MIN));
}

#[test]
fn freezes_a_reading_over_cap_and_keeps_static_bars_still() {
    let over = project_energy(&bar(200.0, 8.0), Some(&reading(210.0, 0.0, None)), 100.0 * MIN, None);
    assert_eq!((over.value, over.is_full), (210.0, true));
    let still = project_energy(&bar(5.0, 0.0), Some(&reading(3.0, 0.0, None)), 9999.0 * MIN, None);
    assert_eq!((still.value, still.ms_to_full), (3.0, None));
}

mod reserve {
    use super::*;

    /// HSR-style: 6 min/point, the reserve fills at half speed once capped.
    fn power() -> Resource {
        Resource {
            reserve_cap: 2400.0,
            ..bar(300.0, 6.0)
        }
    }

    #[test]
    fn keeps_the_reserve_deadline_fixed_across_ticks() {
        let snap = reading(300.0, 0.0, Some(50.0));
        let full_at = (2400.0 - 50.0) * 12.0 * MIN;
        let at = |now: f64| {
            let p = project_energy(&power(), Some(&snap), now, None);
            (p.reserve, p.reserve_full_at)
        };
        assert_eq!(at(5.0 * MIN), (Some(50.0), Some(full_at)));
        assert_eq!(at(13.0 * MIN), (Some(51.0), Some(full_at)));
        assert_eq!(at(full_at), (Some(2400.0), None));
    }

    #[test]
    fn includes_the_wait_for_the_bar_before_the_reserve_fills() {
        let snap = reading(290.0, 0.0, Some(50.0));
        let slow = Resource {
            reserve_regen_minutes: Some(20.0),
            ..power()
        };
        let full_at = 60.0 * MIN + (2400.0 - 50.0) * 20.0 * MIN;
        assert_eq!(
            project_energy(&slow, Some(&snap), 30.0 * MIN, None).reserve_full_at,
            Some(full_at)
        );
        assert_eq!(
            project_energy(&slow, Some(&snap), 90.0 * MIN, None).reserve_full_at,
            Some(full_at)
        );
        assert_eq!(project_energy(&slow, None, 90.0 * MIN, None).reserve_full_at, None);
        let none = Resource {
            reserve_cap: 0.0,
            ..slow.clone()
        };
        assert_eq!(
            project_energy(&none, Some(&snap), 90.0 * MIN, None).reserve_full_at,
            None
        );
        let still = Resource {
            regen_minutes: 0.0,
            ..slow
        };
        assert_eq!(
            project_energy(&still, Some(&snap), 90.0 * MIN, None).reserve_full_at,
            None
        );
    }

    #[test]
    fn grows_at_half_speed_only_while_capped() {
        let capped = reading(300.0, 0.0, Some(100.0));
        let p = project_energy(&power(), Some(&capped), 60.0 * MIN, None);
        assert_eq!((p.is_full, p.reserve), (true, Some(105.0)));
        let custom = Resource {
            reserve_regen_minutes: Some(6.0),
            ..power()
        };
        assert_eq!(
            project_energy(&custom, Some(&reading(300.0, 0.0, Some(0.0))), 60.0 * MIN, None).reserve,
            Some(10.0)
        );
        // 290/300 caps after 60 min; 84 min → 24 min at cap → +2.
        let filling = reading(290.0, 0.0, Some(50.0));
        assert_eq!(
            project_energy(&power(), Some(&filling), 30.0 * MIN, None).reserve,
            Some(50.0)
        );
        assert_eq!(
            project_energy(&power(), Some(&filling), 84.0 * MIN, None).reserve,
            Some(52.0)
        );
    }

    #[test]
    fn clamps_at_its_cap_and_is_none_without_one() {
        let nearly = reading(300.0, 0.0, Some(2399.0));
        assert_eq!(
            project_energy(&power(), Some(&nearly), 10_000.0 * MIN, None).reserve,
            Some(2400.0)
        );
        assert_eq!(
            project_energy(&bar(200.0, 8.0), Some(&reading(200.0, 0.0, None)), 0.0, None).reserve,
            None
        );
    }
}

#[test]
fn picks_the_latest_real_snapshot_per_resource() {
    let snaps = [
        Snapshot {
            id: "a".into(),
            resource_id: "r1".into(),
            ..snapshot(0.0, 100.0)
        },
        Snapshot {
            id: "b".into(),
            resource_id: "r1".into(),
            ..snapshot(0.0, 300.0)
        },
        Snapshot {
            id: "c".into(),
            resource_id: "r2".into(),
            ..snapshot(0.0, 200.0)
        },
        Snapshot {
            id: "guess".into(),
            resource_id: "r2".into(),
            provenance: estimate(),
            ..snapshot(0.0, 900.0)
        },
        Snapshot {
            id: "z".into(),
            resource_id: "r1".into(),
            deleted: true,
            ..snapshot(0.0, 999.0)
        },
    ];
    let latest = latest_snapshots(&snaps);
    assert_eq!(latest["r1"].id, "b");
    assert_eq!(latest["r2"].id, "c", "a real reading beats a newer estimate");
}

#[test]
fn hides_a_starting_guess_on_a_regenerating_bar_only() {
    let guess = Snapshot {
        provenance: estimate(),
        ..snapshot(0.0, 0.0)
    };
    assert!(measured_snapshot(&resource(), Some(&guess)).is_none());
    let real = snapshot(0.0, 0.0);
    assert!(measured_snapshot(&resource(), Some(&real)).is_some());
    let weekly = Resource {
        kind: Some(ResourceKind::Weekly),
        ..resource()
    };
    assert!(measured_snapshot(&weekly, Some(&guess)).is_some());
}

#[test]
fn sleep_check_ignores_bars_that_stopped_regenerating() {
    for kind in [ResourceKind::Counter, ResourceKind::Weekly] {
        let mut s = state();
        s.games = vec![game()];
        s.resources = vec![Resource {
            kind: Some(kind),
            cap: 100.0,
            regen_minutes: 6.0,
            ..resource()
        }];
        s.snapshots = vec![snapshot(100.0, 0.0)];
        let check = sleep_check(&s, &s.games[0], 8.0, MIN);
        assert_eq!((check.caps, check.full_at), (false, None));
        s.resources[0].kind = Some(ResourceKind::Regen);
        let check = sleep_check(&s, &s.games[0], 8.0, MIN);
        assert_eq!((check.caps, check.full_at), (true, Some(MIN)));
    }
}

mod banks {
    use super::*;

    fn now() -> f64 {
        utc("2026-11-18T14:00:00Z")
    }

    fn resin() -> Resource {
        Resource {
            id: "resin".into(),
            game_id: "genshin".into(),
            name: "Original Resin".into(),
            ..bar(200.0, 8.0)
        }
    }

    fn condensed() -> Resource {
        Resource {
            id: "condensed".into(),
            game_id: "genshin".into(),
            name: "Condensed Resin".into(),
            kind: Some(ResourceKind::Counter),
            sort: 1.0,
            ..bar(5.0, 0.0)
        }
    }

    fn realm() -> Resource {
        Resource {
            id: "realm".into(),
            game_id: "genshin".into(),
            name: "Realm Currency".into(),
            sort: 2.0,
            ..bar(2400.0, 1.0)
        }
    }

    fn power() -> Resource {
        Resource {
            id: "power".into(),
            game_id: "hsr".into(),
            name: "Trailblaze Power".into(),
            reserve_cap: 2400.0,
            reserve_label: Some("Reserved Trailblaze Power".into()),
            ..bar(300.0, 6.0)
        }
    }

    fn snap(id: &str, resource_id: &str, value: f64, taken_at: f64, reserve: Option<f64>) -> Snapshot {
        Snapshot {
            id: id.into(),
            resource_id: resource_id.into(),
            reserve,
            ..snapshot(value, taken_at)
        }
    }

    #[test]
    fn pairs_a_counter_named_for_the_same_stuff() {
        use memoria_core::energy::bank_counter_of;
        let (resin, condensed, realm) = (resin(), condensed(), realm());
        let all = [&resin, &condensed, &realm];
        assert_eq!(bank_counter_of(&resin, &all).map(|r| r.id.as_str()), Some("condensed"));
        assert!(bank_counter_of(&realm, &all).is_none());
        let elsewhere = Resource {
            game_id: "other".into(),
            ..condensed.clone()
        };
        assert!(bank_counter_of(&resin, &[&resin, &elsewhere]).is_none());
        let gone = Resource {
            deleted: true,
            ..condensed
        };
        assert!(bank_counter_of(&resin, &[&resin, &gone]).is_none());
        let power = power();
        let fuel = Resource {
            id: "c".into(),
            game_id: "hsr".into(),
            name: "Fuel Power".into(),
            kind: Some(ResourceKind::Counter),
            ..bar(5.0, 8.0)
        };
        assert!(
            bank_counter_of(&power, &[&power, &fuel]).is_none(),
            "the bar's own reserve comes first"
        );
    }

    #[test]
    fn reads_a_counter_bank_from_its_latest_snapshot_or_reports_it_unread() {
        let genshin = ResetRules::from(&game_with("genshin", "Genshin Impact", "UTC", 3, 0.0));
        let (resin, condensed) = (resin(), condensed());
        let readings = [
            snap("s1", "resin", 137.0, now(), None),
            snap("s2", "condensed", 3.0, now() - 60.0 * MIN, None),
        ];
        let snaps = latest_snapshots(&readings);
        let p = project_energy(&resin, snaps.get("resin").copied(), now(), Some(&genshin));
        let bank = energy_bank(&resin, &p, &[&resin, &condensed], &snaps, now(), Some(&genshin)).unwrap();
        assert_eq!(bank.kind, BankKind::Counter);
        assert_eq!(
            (bank.resource_id.as_str(), bank.label.as_str()),
            ("condensed", "Condensed Resin")
        );
        assert_eq!((bank.value, bank.cap, bank.full), (Some(3.0), 5.0, false));
        let unread = latest_snapshots(&readings[..1]);
        let bank = energy_bank(&resin, &p, &[&resin, &condensed], &unread, now(), Some(&genshin)).unwrap();
        assert_eq!(bank.value, None);
    }

    #[test]
    fn projects_a_reserve_that_fills_while_the_bar_sits_at_cap() {
        let hsr = ResetRules::from(&game_with("hsr", "Honkai: Star Rail", "UTC", 4, 0.0));
        let power = power();
        let readings = [snap("s1", "power", 300.0, now() - 120.0 * MIN, Some(100.0))];
        let snaps = latest_snapshots(&readings);
        let p = project_energy(&power, snaps.get("power").copied(), now(), Some(&hsr));
        let bank = energy_bank(&power, &p, &[&power], &snaps, now(), Some(&hsr)).unwrap();
        assert_eq!(bank.kind, BankKind::Reserve);
        assert_eq!(
            (bank.label.as_str(), bank.cap, bank.full),
            ("Reserved Trailblaze Power", 2400.0, false)
        );
        // Half speed by default: 120 minutes at 12 minutes a point.
        assert_eq!(bank.value, Some(110.0));
        assert!(bank.full_at.is_some());
    }
}

mod actions {
    use super::*;

    const NOW: f64 = 1_000_000.0;

    #[test]
    fn sets_an_absolute_clamped_value_and_undoes_to_the_projected_one() {
        let snap = reading(50.0, NOW, None);
        let write = set_energy(&bar(200.0, 8.0), Some(&snap), None, NOW, 999.0, None, None);
        assert_eq!((write.value, write.taken_at, write.undo_value), (200.0, None, 50.0));
        assert_eq!(
            reading_taken_at(&[snap], "r1", NOW, write.taken_at),
            NOW + 1.0,
            "a new reading sorts after the last"
        );
    }

    #[test]
    fn dates_an_ocr_reading_from_when_it_was_seen() {
        let write = set_energy(&bar(200.0, 8.0), None, None, NOW, 120.0, None, Some(900_000.0));
        assert_eq!(write.taken_at, Some(900_000.0));
        assert_eq!(reading_taken_at(&[], "r1", NOW, write.taken_at), 900_000.0);
        // A reading cannot claim to come from the future.
        assert_eq!(
            set_energy(&bar(200.0, 8.0), None, None, NOW, 1.0, None, Some(NOW + 5.0)).taken_at,
            Some(NOW)
        );
    }

    #[test]
    fn spends_from_the_projected_level_and_undoes_to_it() {
        let write = spend_energy(&bar(200.0, 8.0), Some(&reading(160.0, NOW, None)), None, NOW, 40.0);
        assert_eq!((write.value, write.undo_value, write.taken_at), (120.0, 160.0, None));
        assert_eq!(
            spend_energy(&bar(200.0, 8.0), Some(&reading(10.0, NOW, None)), None, NOW, 40.0).value,
            0.0
        );
    }

    #[test]
    fn keeps_the_point_in_progress_and_the_projected_reserve_on_a_spend() {
        // Half a point (4 of 8 minutes) into the next tick.
        let write = spend_energy(
            &bar(200.0, 8.0),
            Some(&reading(100.0, 0.0, None)),
            None,
            4.0 * MIN,
            20.0,
        );
        assert_eq!((write.value, write.taken_at), (80.0, Some(0.0)));
        let power = Resource {
            reserve_cap: 2400.0,
            ..bar(300.0, 6.0)
        };
        let capped = reading(300.0, 0.0, Some(100.0));
        let write = spend_energy(&power, Some(&capped), None, 60.0 * MIN, 40.0);
        assert_eq!(
            (write.value, write.reserve, write.undo_reserve),
            (260.0, Some(105.0), Some(105.0))
        );
    }

    #[test]
    fn carries_the_reserve_over_unless_a_new_one_is_read() {
        let power = Resource {
            reserve_cap: 2400.0,
            ..bar(300.0, 6.0)
        };
        let capped = reading(300.0, 0.0, Some(100.0));
        let kept = set_energy(&power, Some(&capped), None, 60.0 * MIN, 10.0, None, None);
        assert_eq!(kept.reserve, Some(105.0));
        let read = set_energy(&power, Some(&capped), None, 60.0 * MIN, 10.0, Some(9999.4), None);
        assert_eq!(read.reserve, Some(2400.0));
        let plain = set_energy(&bar(200.0, 8.0), None, None, NOW, 10.0, Some(50.0), None);
        assert_eq!(plain.reserve, None, "a bar without a reserve never stores one");
    }

    #[test]
    fn orders_a_new_reading_after_real_ones_but_not_estimates() {
        let readings = [
            Snapshot {
                id: "a".into(),
                ..snapshot(0.0, 500.0)
            },
            Snapshot {
                id: "guess".into(),
                provenance: estimate(),
                ..snapshot(0.0, 9000.0)
            },
            Snapshot {
                id: "other".into(),
                resource_id: "r2".into(),
                ..snapshot(0.0, 8000.0)
            },
        ];
        assert_eq!(reading_taken_at(&readings, "r1", 400.0, None), 501.0);
        assert_eq!(reading_taken_at(&readings, "r1", 700.0, None), 700.0);
    }
}
