use super::*;
#[test]
fn passage_is_continuous_across_zenith() {
    let v = [0., -30., 0.];
    let (time, d) = nearest([0., 15., 1.5], v, 1.);
    assert!((time - 0.5).abs() < 1e-5 && (d - 1.5).abs() < 1e-5);
    let at = |dt: f32| arrival([0., -30. * (dt + d / world::AIR), d], v, [0.; 3]).unwrap();
    let (n, tau, slope) = at(0.);
    assert!(at(-0.2).2 < 0. && at(0.2).2 > 0.);
    assert!(n[1].abs() < 1e-5 && n[2] > 0.99999);
    assert!((world::AIR * tau - d).abs() < 1e-5 && slope.abs() < 1e-5);
}
#[test]
fn leading_front_respects_mach_cone() {
    let c = world::AIR;
    let v = [2. * c, 0., 0.];
    let front = 3.0f32.sqrt();
    assert!(arrival([front - 0.01, 1., 0.], v, [0.; 3]).is_none());
    let (n, d, _) = arrival([front + 0.01, 1., 0.], v, [0.; 3]).unwrap();
    assert!((len(n) - 1.).abs() < 1e-5 && d > 0.);
}
#[test]
fn material_changes_flexure_but_does_not_move_shedding_peak() {
    let steel = Substance::Steel;
    let plastic = Substance::Plastic;
    let hz = |s: Substance| blade::modes(1., 0.00635, s.properties());
    assert!((hz(steel)[0] - 32.95).abs() < 0.1);
    assert!(hz(plastic)[1] < hz(steel)[1] && steel.properties().loss < plastic.properties().loss);
    let m = Motion { size: [0.8, 0.0254, 0.0254], ..Default::default() };
    let mut spec = shape::spectrum(m, 30.48, 0., 0.);
    let mut hard = spec;
    steel.couple(&mut hard);
    plastic.couple(&mut spec);
    assert!((hard.hz[0] - 240.).abs() < 0.01 && hard.hz == spec.hz && hard.area > spec.area);
}
#[test]
fn pulse_requires_a_bending_taper_and_latches_once() {
    let mut wave = flex::Wave::default();
    let mut m = Motion {
        size: [1.95, 0.03, 0.03],
        bend: 0.1,
        substance: Substance::Rubber,
        ..Default::default()
    };
    let ear = Listener::default();
    assert!(!wave.advance(m, 44., 0, &ear));
    m.taper = 12.;
    assert!(!wave.advance(m, 14., 100, &ear));
    assert!(wave.advance(m, 44., 200, &ear));
    assert!(wave.at > 200 && wave.tip > world::AIR);
    assert!(!wave.advance(m, 44., 300, &ear));
}
