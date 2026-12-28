//! Deterministic input for controller tests and the standalone benchmark only.
pub fn temperature(t: f32) -> f32 {
    let wave = t.rem_euclid(60.);
    let pulse = |center: f32, width: f32| (1. - (wave - center).abs() / width).max(0.);
    55.0 + 1.5 * (t * 0.68).sin()
        + 0.7 * (t * 2.7).sin()
        + 19. * pulse(8., 1.4)
        + 15. * pulse(18., 1.)
        + 20. * pulse(22., 1.7)
        + 16. * (pulse(40., 12.) * 1.7).min(1.)
        + 17. * pulse(55., 1.5)
}
