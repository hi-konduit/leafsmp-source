//! Legal play the movement checks must never act on. Each test feeds a check the numbers vanilla
//! movement produces; the exemption the hub passes (`exempt`, the impulse window, the bounce
//! memory, the teleport reset) is named in the test.
use super::{displacement, flight, impulse, kinematics, speed, timer};
use std::time::{Duration, Instant};

/// Vanilla player gravity: velocity after one more tick of air.
fn fall(v: f64) -> f64 {
    (v - 0.08) * 0.98
}

/// Rise per tick of a jump with this initial upward velocity, until the apex.
fn rise(mut v: f64) -> Vec<f64> {
    let mut out = Vec::new();
    while v > 0.0 {
        out.push(v);
        v = fall(v);
    }
    out
}

#[test]
fn a_plain_jump_is_never_a_climb_even_without_an_exemption() {
    let mut climb = kinematics::Climb::default();
    for dy in rise(0.42) {
        assert!(!climb.tick(dy, 0.0, false));
    }
}

#[test]
fn jump_boost_levitation_and_slow_falling_are_exempt_through_the_effect_list() {
    // Jump boost V lifts for far longer and higher than a plain jump.
    let long_rise = rise(0.42 + 0.5);
    assert!(long_rise.len() > rise(0.42).len());
    let mut climb = kinematics::Climb::default();
    for dy in long_rise {
        assert!(!climb.tick(dy, 0.0, true));
    }
    // Levitation rises 0.05 per tick for as long as it lasts; slow falling hovers almost still.
    let mut climb = kinematics::Climb::default();
    let mut hover = flight::Hover::default();
    for _ in 0..400 {
        assert!(!climb.tick(0.1, 0.0, true));
        assert!(!hover.tick(true, -0.003, true));
    }
}

#[test]
fn ladders_vines_and_scaffolding_are_exempt_through_last_climbable() {
    let mut climb = kinematics::Climb::default();
    let mut hover = flight::Hover::default();
    for _ in 0..400 {
        assert!(!climb.tick(0.12, 0.0, true));
        // Hanging on a ladder or vine is stillness in the air.
        assert!(!hover.tick(true, 0.0, true));
    }
}

#[test]
fn water_bubble_columns_cobwebs_berry_bushes_and_powder_snow_are_not_a_hover() {
    // The hub resets the hover each tick the body is in or on one of them.
    let mut hover = flight::Hover::default();
    for _ in 0..400 {
        assert!(!hover.tick(true, -0.003, true));
    }
    // Sinking in a web is slow but a hover only counts stillness within 0.03.
    let mut hover = flight::Hover::default();
    for _ in 0..400 {
        assert!(!hover.tick(true, -0.05, false));
    }
}

#[test]
fn slime_and_honey_after_a_fast_fall_are_not_a_climb() {
    let mut climb = kinematics::Climb::default();
    climb.note(-1.8);
    assert!(climb.bounced());
    // The hub passes `exempt || bounced`.
    for _ in 0..40 {
        climb.note(0.9);
        assert!(!climb.tick(0.9, 0.0, climb.bounced()));
    }
}

#[test]
fn knockback_explosions_wind_charges_riptide_and_mace_smashes_open_the_impulse_window() {
    let window = impulse::Impulse::default();
    let wind = impulse::Impulse::default();
    window.mark_at(1_000);
    wind.mark_at(1_000);
    // A launch carries the player for seconds; while it lasts the speed and displacement
    // checks are exempt (`boosted`).
    assert!(window.active_at(1_000 + 3_000, false));
    assert!(wind.active_at(1_000 + 5_000, true));
    assert!(!speed::too_fast([4.0, 0.0, 0.0], [0.0; 3], true));
    assert!(!displacement::too_large([4.0, 5.0, 0.0], [0.0; 3]));
}

#[test]
fn sprint_jumping_on_ice_with_speed_effects_stays_under_the_speed_limit() {
    // Blue ice with Speed II: about 1.1 blocks per tick at most.
    assert!(!speed::too_fast([1.1, 0.0, 0.0], [0.0; 3], false));
    assert!(!speed::too_fast([0.8, 0.0, 0.6], [0.0; 3], false));
    // Soul speed and honey only slow or mildly speed the player.
    assert!(!speed::too_fast([0.45, 0.0, 0.0], [0.0; 3], false));
}

#[test]
fn riptide_trident_spears_and_elytra_rockets_are_not_speed() {
    // Riptide III moves up to 5 blocks in a tick (`auto_spin_attack_ticks` is the exemption).
    assert!(!speed::too_fast([5.0, 0.0, 0.0], [0.0; 3], true));
    // A rocket boosted glide stays inside the elytra limit (4 blocks plus twice the velocity).
    assert!(!kinematics::elytra([3.4, -0.2, 0.0], [0.0; 3], false));
    assert!(!kinematics::elytra([5.0, 0.0, 0.0], [1.0, 0.0, 0.0], false));
    assert!(!kinematics::elytra([9.0, 0.0, 0.0], [0.0; 3], true));
    // A spear lunge is a push the server sent: the impulse window covers it.
    let lunge = impulse::Impulse::default();
    lunge.mark_at(10);
    assert!(lunge.active_at(11, false));
}

#[test]
fn teleports_respawns_and_far_moves_with_velocity_are_not_click_tp() {
    // Teleports reset the check's baseline (`State::accept`), so only a client move counts.
    assert!(!displacement::too_large([19.0, 0.0, 0.0], [0.0; 3]));
    assert!(!displacement::too_large([29.0, 0.0, 0.0], [5.0, 0.0, 0.0]));
}

#[test]
fn chunk_loading_stalls_and_ping_spikes_are_not_a_timer_violation() {
    let start = Instant::now();
    // The client freezes for 3 s while chunks load, then runs 35 ticks at once.
    let mut t = timer::Timer::new(start);
    for n in 0..60 {
        assert_eq!(t.tick(start + Duration::from_millis(n * 50), 40), None);
    }
    let after = start + Duration::from_secs(6);
    for _ in 0..35 {
        assert_eq!(t.tick(after, 40), None);
    }
    // A ping spike delivers a backlog at once; the tolerance grows with the measured ping.
    let mut t = timer::Timer::new(start);
    for _ in 0..70 {
        assert_eq!(t.tick(start, 1500), None);
    }
    // A teleport or respawn resets the budget.
    let mut t = timer::Timer::new(start);
    for _ in 0..200 {
        t.tick(start, 0);
    }
    t.reset(start);
    assert_eq!(t.tick(start, 0), None);
}

#[test]
fn riding_a_boat_over_water_keeps_hover_and_jesus_quiet() {
    // A passenger or a player on a boat is exempt (`vehicle`, `on_entity`).
    let mut walk = flight::Hover::default();
    for _ in 0..400 {
        assert!(!walk.tick(true, 0.0, true));
    }
}

#[test]
fn a_teleport_holds_the_movement_checks_for_five_ticks_and_a_game_mode_change_for_twenty() {
    // A creative player who fell through a floor built under them, then /tp and
    // /gamemode survival: the client's claim from before the change is no phase.
    assert!(super::in_grace(100, 100, 0));
    assert!(super::in_grace(105, 100, 98));
    assert!(super::in_grace(105, 0, 100));
    assert!(super::in_grace(120, 0, 100));
    // Later movement is checked again, a cheater gets no longer window.
    assert!(!super::in_grace(106, 100, 0));
    assert!(!super::in_grace(121, 99, 100));
    assert!(!super::in_grace(1_000, 0, 0));
}
