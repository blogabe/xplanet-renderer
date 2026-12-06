// Generated from Xplanet 1.6.2 by reference/generate-jupiter-series.py.
// E5 theory, Lieske (1998).
#![allow(unused_parens, unused_variables, clippy::double_parens)]
use crate::{
    jupiter_moons::{Arguments, JupiterMoon},
    math::{multiply_add, Rounding},
};
pub(super) fn terms(moon: JupiterMoon, component: usize, a: Arguments, mode: Rounding) -> f64 {
    let m = |a, b, c| multiply_add(mode, a, b, c);
    let Arguments {
        l: [l1, l2, l3, l4],
        node: [om1, om2, om3, om4],
        psi,
        gp,
        g,
        phi,
        peri: [pi1, pi2, pi3, pi4],
        phase: [phi1, phi2, phi3, phi4],
        pij,
        pig2,
    } = a;
    let mut sum = 0.;
    match (moon, component) {
        (JupiterMoon::Io, 0) => {
            sum = m(170.0, (l1 - l2).cos(), sum);
            sum = m(106.0, (l1 - l3).cos(), sum);
            sum = m(-2.0, (l1 - pi1).cos(), sum);
            sum = m(-2.0, (l1 - pi2).cos(), sum);
            sum = m(-387.0, (l1 - pi3).cos(), sum);
            sum = m(-214.0, (l1 - pi4).cos(), sum);
            sum = m(-66.0, ((l1 + pi3) - pig2).cos(), sum);
            sum = m(-41339.0, (2.0 * (l1 - l2)).cos(), sum);
            sum = m(3.0, (2.0 * (l1 - l3)).cos(), sum);
            sum = m(-131.0, (4.0 * (l1 - l2)).cos(), sum);
        }
        (JupiterMoon::Io, 1) => {
            sum = m(-26.0, (m(2.0, psi, -(pig2))).sin(), sum);
            sum = m(-553.0, (2.0 * (psi - pij)).sin(), sum);
            sum = m(-240.0, ((om3 + psi) - pig2).sin(), sum);
            sum = m(92.0, (psi - om2).sin(), sum);
            sum = m(-72.0, (psi - om3).sin(), sum);
            sum = m(-49.0, (psi - om4).sin(), sum);
            sum = m(-325.0, (g).sin(), sum);
            sum = m(65.0, (2.0 * g).sin(), sum);
            sum = m(-33.0, (m(5.0, gp, -(2.0 * g)) + phi2).sin(), sum);
            sum = m(-27.0, (om3 - om4).sin(), sum);
            sum = m(145.0, (om2 - om3).sin(), sum);
            sum = m(30.0, (om2 - om4).sin(), sum);
            sum = m(-38.0, (pi4 - pij).sin(), sum);
            sum = m(-6071.0, (pi3 - pi4).sin(), sum);
            sum = m(282.0, (pi2 - pi3).sin(), sum);
            sum = m(156.0, (pi2 - pi4).sin(), sum);
            sum = m(-38.0, (pi1 - pi3).sin(), sum);
            sum = m(-25.0, (pi1 - pi4).sin(), sum);
            sum = m(-27.0, ((pi1 + pi4) - pig2).sin(), sum);
            sum = m(-1176.0, ((pi1 + pi3) - pig2).sin(), sum);
            sum = m(1288.0, (phi).sin(), sum);
            sum = m(39.0, (m((4.0), pi4, m(3.0, l3, -(7.0 * l4)))).sin(), sum);
            sum = m(
                -32.0,
                (m((3.0), pi4, (m(3.0, l3, -(7.0 * l4)) + pi3))).sin(),
                sum,
            );
            sum = m(-1162.0, (m(-(2.0), l2, l1) + pi4).sin(), sum);
            sum = m(-1887.0, (m(-(2.0), l2, l1) + pi3).sin(), sum);
            sum = m(-1244.0, (m(-(2.0), l2, l1) + pi2).sin(), sum);
            sum = m(38.0, (m(-(2.0), l2, l1) + pi1).sin(), sum);
            sum = m(-617.0, (l1 - l2).sin(), sum);
            sum = m(-270.0, (l1 - l3).sin(), sum);
            sum = m(-26.0, (l1 - l4).sin(), sum);
            sum = m(4.0, (l1 - pi1).sin(), sum);
            sum = m(5.0, (l1 - pi2).sin(), sum);
            sum = m(776.0, (l1 - pi3).sin(), sum);
            sum = m(462.0, (l1 - pi4).sin(), sum);
            sum = m(149.0, ((l1 + pi3) - pig2).sin(), sum);
            sum = m(21.0, ((m(2.0, l1, -(4.0 * l2)) + om2) + om3).sin(), sum);
            sum = m(-200.0, (m((2.0), om2, m(2.0, l1, -(4.0 * l2)))).sin(), sum);
            sum = m(82483.0, (2.0 * (l1 - l2)).sin(), sum);
            sum = m(-35.0, (2.0 * (l1 - l3)).sin(), sum);
            sum = m(-3.0, (m(3.0, l1, -(4.0 * l2)) + pi3).sin(), sum);
            sum = m(276.0, (4.0 * (l1 - l2)).sin(), sum);
        }
        (JupiterMoon::Io, 2) => {
            sum = m(46.0, (m(-(2.0), g, m(-(2.0), pij, (l1 + psi)))).sin(), sum);
            sum = m(6393.0, (l1 - om1).sin(), sum);
            sum = m(1825.0, (l1 - om2).sin(), sum);
            sum = m(329.0, (l1 - om3).sin(), sum);
            sum = m(93.0, (l1 - om4).sin(), sum);
            sum = m(-311.0, (l1 - psi).sin(), sum);
            sum = m(75.0, (m(3.0, l1, -(4.0 * l2)) + om2).sin(), sum);
        }
        (JupiterMoon::Europa, 0) => {
            sum = m(-18.0, (om2 - om3).cos(), sum);
            sum = m(-27.0, (m(2.0, l3, -(pig2))).cos(), sum);
            sum = m(553.0, (l2 - l3).cos(), sum);
            sum = m(45.0, (l2 - l4).cos(), sum);
            sum = m(-102.0, (l2 - pi1).cos(), sum);
            sum = m(-1442.0, (l2 - pi2).cos(), sum);
            sum = m(-3116.0, (l2 - pi3).cos(), sum);
            sum = m(-1744.0, (l2 - pi4).cos(), sum);
            sum = m(-15.0, ((l2 - pij) - g).cos(), sum);
            sum = m(-64.0, (2.0 * (l2 - l4)).cos(), sum);
            sum = m(164.0, (2.0 * (l2 - om2)).cos(), sum);
            sum = m(18.0, (m(2.0, l2, -(om2)) - om3).cos(), sum);
            sum = m(-54.0, (5.0 * (l2 - l3)).cos(), sum);
            sum = m(-30.0, (m(-(2.0), l2, l1) + pi4).cos(), sum);
            sum = m(-67.0, (m(-(2.0), l2, l1) + pi3).cos(), sum);
            sum = m(93848.0, (l1 - l2).cos(), sum);
            sum = m(48.0, (m(-(2.0), l3, l1) + pi4).cos(), sum);
            sum = m(107.0, (m(-(2.0), l3, l1) + pi3).cos(), sum);
            sum = m(-19.0, (m(-(2.0), l3, l1) + pi2).cos(), sum);
            sum = m(523.0, (l1 - l3).cos(), sum);
            sum = m(30.0, (l1 - pi3).cos(), sum);
            sum = m(-290.0, (2.0 * (l1 - l2)).cos(), sum);
            sum = m(-91.0, (2.0 * (l1 - l3)).cos(), sum);
            sum = m(22.0, (4.0 * (l1 - l2)).cos(), sum);
        }
        (JupiterMoon::Europa, 1) => {
            sum = m(98.0, (m(2.0, psi, -(pig2))).sin(), sum);
            sum = m(-1353.0, (2.0 * (psi - pij)).sin(), sum);
            sum = m(551.0, ((psi + om3) - pig2).sin(), sum);
            sum = m(26.0, ((psi + om2) - pig2).sin(), sum);
            sum = m(31.0, (psi - om2).sin(), sum);
            sum = m(255.0, (psi - om3).sin(), sum);
            sum = m(218.0, (psi - om4).sin(), sum);
            sum = m(-1845.0, (g).sin(), sum);
            sum = m(-253.0, (2.0 * g).sin(), sum);
            sum = m(18.0, (m(2.0, (gp - g), phi4)).sin(), sum);
            sum = m(19.0, (m(2.0, gp, -(g)) + phi1).sin(), sum);
            sum = m(-15.0, (m(5.0, gp, -(3.0 * g)) + phi1).sin(), sum);
            sum = m(-150.0, (m(5.0, g, -(2.0 * g)) + phi2).sin(), sum);
            sum = m(102.0, (om3 - om4).sin(), sum);
            sum = m(56.0, (om2 - om3).sin(), sum);
            sum = m(72.0, (pi4 - pij).sin(), sum);
            sum = m(2259.0, (pi3 - pi4).sin(), sum);
            sum = m(-24.0, (((pi3 - pi4) + om3) - om4).sin(), sum);
            sum = m(-23.0, (pi2 - pi3).sin(), sum);
            sum = m(-36.0, (pi2 - pi4).sin(), sum);
            sum = m(-31.0, (pi1 - pi2).sin(), sum);
            sum = m(4.0, (pi1 - pi3).sin(), sum);
            sum = m(111.0, (pi1 - pi4).sin(), sum);
            sum = m(-354.0, ((pi1 + pi3) - pig2).sin(), sum);
            sum = m(-3103.0, (phi).sin(), sum);
            sum = m(55.0, (m(2.0, l3, -(pig2))).sin(), sum);
            sum = m(-111.0, (m((4.0), pi4, m(3.0, l3, -(7.0 * l4)))).sin(), sum);
            sum = m(
                91.0,
                (m((3.0), pi4, (m(3.0, l3, -(7.0 * l4)) + pi3))).sin(),
                sum,
            );
            sum = m(
                -25.0,
                (m((2.0), pi4, m((2.0), pi3, m(3.0, l3, -(7.0 * l4))))).sin(),
                sum,
            );
            sum = m(-1994.0, (l2 - l3).sin(), sum);
            sum = m(-137.0, (l2 - l4).sin(), sum);
            sum = m(1.0, (l2 - pi1).sin(), sum);
            sum = m(2886.0, (l2 - pi2).sin(), sum);
            sum = m(6250.0, (l2 - pi3).sin(), sum);
            sum = m(3463.0, (l2 - pi4).sin(), sum);
            sum = m(30.0, ((l2 - pij) - g).sin(), sum);
            sum = m(-18.0, (m(2.0, l2, -(3.0 * l3)) + pi4).sin(), sum);
            sum = m(-39.0, (m(2.0, l2, -(3.0 * l3)) + pi3).sin(), sum);
            sum = m(98.0, (2.0 * (l2 - l4)).sin(), sum);
            sum = m(-164.0, (2.0 * (l2 - om2)).sin(), sum);
            sum = m(-18.0, (m(2.0, l2, -(om2)) - om3).sin(), sum);
            sum = m(72.0, (5.0 * (l2 - l3)).sin(), sum);
            sum = m(30.0, ((m(-(2.0), l2, l1) - pi3) + pig2).sin(), sum);
            sum = m(4180.0, (m(-(2.0), l2, l1) + pi4).sin(), sum);
            sum = m(7428.0, (m(-(2.0), l2, l1) + pi3).sin(), sum);
            sum = m(-2329.0, (m(-(2.0), l2, l1) + pi2).sin(), sum);
            sum = m(-19.0, (m(-(2.0), l2, l1) + pi1).sin(), sum);
            sum = m(-185835.0, (l1 - l2).sin(), sum);
            sum = m(-110.0, (m(-(2.0), l3, l1) + pi4).sin(), sum);
            sum = m(-200.0, (m(-(2.0), l3, l1) + pi3).sin(), sum);
            sum = m(39.0, (m(-(2.0), l3, l1) + pi2).sin(), sum);
            sum = m(-16.0, (m(-(2.0), l3, l1) + pi1).sin(), sum);
            sum = m(-803.0, (l1 - l3).sin(), sum);
            sum = m(-19.0, (l1 - pi2).sin(), sum);
            sum = m(-75.0, (l1 - pi3).sin(), sum);
            sum = m(-31.0, (l1 - pi4).sin(), sum);
            sum = m(-9.0, ((m(2.0, l1, -(4.0 * l2)) + om3) + psi).sin(), sum);
            sum = m(4.0, (m((2.0), om3, m(2.0, l1, -(4.0 * l2)))).sin(), sum);
            sum = m(-14.0, ((m(2.0, l1, -(4.0 * l2)) + om2) + om3).sin(), sum);
            sum = m(150.0, (m((2.0), om2, m(2.0, l1, -(4.0 * l2)))).sin(), sum);
            sum = m(-11.0, (m(2.0, l1, -(4.0 * l2)) + pig2).sin(), sum);
            sum = m(-9.0, ((m(2.0, l1, -(4.0 * l2)) + pi3) + pi4).sin(), sum);
            sum = m(-8.0, (m((2.0), pi3, m(2.0, l1, -(4.0 * l2)))).sin(), sum);
            sum = m(915.0, (2.0 * (l1 - l2)).sin(), sum);
            sum = m(96.0, (2.0 * (l1 - l3)).sin(), sum);
            sum = m(-18.0, (4.0 * (l1 - l2)).sin(), sum);
        }
        (JupiterMoon::Europa, 2) => {
            sum = m(17.0, (m(-(2.0), (pij - g), (l2 + psi)) - g).sin(), sum);
            sum = m(143.0, (m(-(2.0), (pij - g), (l2 + psi))).sin(), sum);
            sum = m(-144.0, (l2 - om1).sin(), sum);
            sum = m(81004.0, (l2 - om2).sin(), sum);
            sum = m(4512.0, (l2 - om3).sin(), sum);
            sum = m(1160.0, (l2 - om4).sin(), sum);
            sum = m(-19.0, ((l2 - psi) - g).sin(), sum);
            sum = m(-3284.0, (l2 - psi).sin(), sum);
            sum = m(35.0, ((l2 - psi) + g).sin(), sum);
            sum = m(-28.0, (m(-(2.0), l3, l1) + om3).sin(), sum);
            sum = m(272.0, (m(-(2.0), l3, l1) + om2).sin(), sum);
        }
        (JupiterMoon::Ganymede, 0) => {
            sum = m(24.0, (psi - om3).cos(), sum);
            sum = m(-9.0, (om3 - om4).cos(), sum);
            sum = m(10.0, (pi3 - pi4).cos(), sum);
            sum = m(294.0, (l3 - l4).cos(), sum);
            sum = m(18.0, (l3 - pi2).cos(), sum);
            sum = m(-14388.0, (l3 - pi3).cos(), sum);
            sum = m(-7919.0, (l3 - pi4).cos(), sum);
            sum = m(-23.0, ((l3 - pij) - g).cos(), sum);
            sum = m(-20.0, ((l3 + pi4) - pig2).cos(), sum);
            sum = m(-51.0, ((l3 + pi3) - pig2).cos(), sum);
            sum = m(39.0, (m(2.0, l3, -(3.0 * l4)) + pi4).cos(), sum);
            sum = m(-1761.0, (2.0 * (l3 - l4)).cos(), sum);
            sum = m(-11.0, (2.0 * (l3 - pi3)).cos(), sum);
            sum = m(-10.0, (2.0 * ((l3 - pi3) - pi4)).cos(), sum);
            sum = m(-27.0, (m(2.0, l3, -(pig2))).cos(), sum);
            sum = m(24.0, (2.0 * (l3 - om3)).cos(), sum);
            sum = m(9.0, (m(2.0, l3, -(om3)) - om4).cos(), sum);
            sum = m(-24.0, (m(2.0, l3, -(om3)) - psi).cos(), sum);
            sum = m(-16.0, (m(3.0, l3, -(4.0 * l4)) + pi4).cos(), sum);
            sum = m(-156.0, (3.0 * (l3 - l4)).cos(), sum);
            sum = m(-42.0, (4.0 * (l3 - l4)).cos(), sum);
            sum = m(-11.0, (5.0 * (l3 - l4)).cos(), sum);
            sum = m(6342.0, (l2 - l3).cos(), sum);
            sum = m(9.0, (l2 - pi3).cos(), sum);
            sum = m(39.0, (m(2.0, l2, -(3.0 * l3)) + pi4).cos(), sum);
            sum = m(70.0, (m(2.0, l2, -(3.0 * l3)) + pi3).cos(), sum);
            sum = m(10.0, (m(-(2.0), l2, l1) + pi4).cos(), sum);
            sum = m(20.0, (m(-(2.0), l2, l1) + pi3).cos(), sum);
            sum = m(-153.0, (l1 - l2).cos(), sum);
            sum = m(156.0, (l1 - l3).cos(), sum);
            sum = m(11.0, (2.0 * (l1 - l2)).cos(), sum);
        }
        (JupiterMoon::Ganymede, 1) => {
            sum = m(10.0, (((psi - pi3) + pi4) - om3).sin(), sum);
            sum = m(28.0, (m(2.0, psi, -(pig2))).sin(), sum);
            sum = m(-1770.0, (2.0 * (psi - pij)).sin(), sum);
            sum = m(-48.0, ((psi + om3) - pig2).sin(), sum);
            sum = m(14.0, (psi - om2).sin(), sum);
            sum = m(411.0, (psi - om3).sin(), sum);
            sum = m(345.0, (psi - om4).sin(), sum);
            sum = m(-2338.0, (g).sin(), sum);
            sum = m(-66.0, (2.0 * g).sin(), sum);
            sum = m(10.0, ((gp - g) + phi3).sin(), sum);
            sum = m(22.0, (m(2.0, (gp - g), phi4)).sin(), sum);
            sum = m(26.0, (m(2.0, gp, -(g)) + phi1).sin(), sum);
            sum = m(11.0, ((m(3.0, gp, -(2.0 * g)) + phi2) + phi3).sin(), sum);
            sum = m(9.0, ((m(3.0, gp, -(g)) + phi1) - phi2).sin(), sum);
            sum = m(-19.0, (m(5.0, gp, -(3.0 * g)) + phi1).sin(), sum);
            sum = m(-208.0, (m(5.0, gp, -(2.0 * g)) + phi2).sin(), sum);
            sum = m(159.0, (om3 - om4).sin(), sum);
            sum = m(21.0, (om2 - om3).sin(), sum);
            sum = m(121.0, (pi4 - pij).sin(), sum);
            sum = m(6604.0, (pi3 - pi4).sin(), sum);
            sum = m(-65.0, (((pi3 - pi4) + om3) - om4).sin(), sum);
            sum = m(-88.0, (pi2 - pi3).sin(), sum);
            sum = m(-72.0, (pi2 - pi4).sin(), sum);
            sum = m(-26.0, (pi1 - pi3).sin(), sum);
            sum = m(-9.0, (pi1 - pi4).sin(), sum);
            sum = m(16.0, ((pi1 + pi4) - pig2).sin(), sum);
            sum = m(125.0, ((pi1 + pi3) - pig2).sin(), sum);
            sum = m(307.0, (phi).sin(), sum);
            sum = m(-10.0, (l4 - pi4).sin(), sum);
            sum = m(-100.0, (m(-(2.0), l4, l3) + pi4).sin(), sum);
            sum = m(83.0, (m(-(2.0), l4, l3) + pi3).sin(), sum);
            sum = m(-944.0, (l3 - l4).sin(), sum);
            sum = m(-37.0, (l3 - pi2).sin(), sum);
            sum = m(28780.0, (l3 - pi3).sin(), sum);
            sum = m(15849.0, (l3 - pi4).sin(), sum);
            sum = m(7.0, (((l3 - pi4) + om3) - om4).sin(), sum);
            sum = m(46.0, ((l3 - pij) - g).sin(), sum);
            sum = m(51.0, ((l3 + pi4) - pig2).sin(), sum);
            sum = m(11.0, (((l3 + pi3) - pig2) - g).sin(), sum);
            sum = m(97.0, ((l3 + pi3) - pig2).sin(), sum);
            sum = m(1.0, ((l3 + pi1) - pig2).sin(), sum);
            sum = m(-101.0, (m(2.0, l3, -(3.0 * l4)) + pi4).sin(), sum);
            sum = m(13.0, (m(2.0, l3, -(3.0 * l4)) + pi3).sin(), sum);
            sum = m(3222.0, (2.0 * (l3 - l4)).sin(), sum);
            sum = m(29.0, (2.0 * (l3 - pi3)).sin(), sum);
            sum = m(25.0, (m(2.0, l3, -(pi3)) - pi4).sin(), sum);
            sum = m(37.0, (m(2.0, l3, -(pig2))).sin(), sum);
            sum = m(-24.0, (2.0 * (l3 - om3)).sin(), sum);
            sum = m(-9.0, (m(2.0, l3, -(om3)) - om4).sin(), sum);
            sum = m(24.0, (m(2.0, l3, -(om3)) - psi).sin(), sum);
            sum = m(-174.0, (m((4.0), pi4, m(3.0, l3, -(7.0 * l4)))).sin(), sum);
            sum = m(
                140.0,
                (m((3.0), pi4, (m(3.0, l3, -(7.0 * l4)) + pi3))).sin(),
                sum,
            );
            sum = m(
                -55.0,
                (m((2.0), pi4, m((2.0), pi3, m(3.0, l3, -(7.0 * l4))))).sin(),
                sum,
            );
            sum = m(27.0, (m(3.0, l3, -(4.0 * l4)) + pi4).sin(), sum);
            sum = m(227.0, (3.0 * (l3 - l4)).sin(), sum);
            sum = m(53.0, (4.0 * (l3 - l4)).sin(), sum);
            sum = m(13.0, (5.0 * (l3 - l4)).sin(), sum);
            sum = m(42.0, (m((2.0), l4, m(-(3.0), l3, l2))).sin(), sum);
            sum = m(-12055.0, (l2 - l3).sin(), sum);
            sum = m(-24.0, (l2 - pi3).sin(), sum);
            sum = m(-10.0, (l2 - pi4).sin(), sum);
            sum = m(-79.0, (m(2.0, l2, -(3.0 * l3)) + pi4).sin(), sum);
            sum = m(-131.0, (m(2.0, l2, -(3.0 * l3)) + pi3).sin(), sum);
            sum = m(-665.0, (m(-(2.0), l2, l1) + pi4).sin(), sum);
            sum = m(-1228.0, (m(-(2.0), l2, l1) + pi3).sin(), sum);
            sum = m(1082.0, (m(-(2.0), l2, l1) + pi2).sin(), sum);
            sum = m(90.0, (m(-(2.0), l2, l1) + pi1).sin(), sum);
            sum = m(190.0, (l1 - l2).sin(), sum);
            sum = m(218.0, (l1 - l3).sin(), sum);
            sum = m(2.0, ((m(2.0, l1, -(4.0 * l2)) + om3) + psi).sin(), sum);
            sum = m(-4.0, (m((2.0), om3, m(2.0, l1, -(4.0 * l2)))).sin(), sum);
            sum = m(3.0, (m((2.0), om2, m(2.0, l1, -(4.0 * l2)))).sin(), sum);
            sum = m(2.0, ((m(2.0, l1, -(4.0 * l2)) + pi3) + pi4).sin(), sum);
            sum = m(2.0, (m((2.0), pi3, m(2.0, l1, -(4.0 * l2)))).sin(), sum);
            sum = m(-13.0, (2.0 * (l1 - l2)).sin(), sum);
        }
        (JupiterMoon::Ganymede, 2) => {
            sum = m(37.0, (m(-(2.0), (pij - g), (l2 + psi)) - g).sin(), sum);
            sum = m(321.0, (m(-(2.0), (pij - g), (l2 + psi))).sin(), sum);
            sum = m(-15.0, (m(-(2.0), pij, (l2 + psi)) - g).sin(), sum);
            sum = m(-45.0, (m(-(2.0), pij, l3) + psi).sin(), sum);
            sum = m(-2797.0, (l3 - om2).sin(), sum);
            sum = m(32402.0, (l3 - om3).sin(), sum);
            sum = m(6847.0, (l3 - om4).sin(), sum);
            sum = m(-45.0, ((l3 - psi) - g).sin(), sum);
            sum = m(-16911.0, (l3 - psi).sin(), sum);
            sum = m(51.0, ((l3 - psi) + g).sin(), sum);
            sum = m(10.0, (m(2.0, l2, -(3.0 * l3)) + psi).sin(), sum);
            sum = m(-21.0, (m(2.0, l2, -(3.0 * l3)) + om3).sin(), sum);
            sum = m(30.0, (m(2.0, l2, -(3.0 * l3)) + om2).sin(), sum);
        }
        (JupiterMoon::Callisto, 0) => {
            sum = m(-19.0, (psi - om3).cos(), sum);
            sum = m(167.0, (psi - om4).cos(), sum);
            sum = m(11.0, (g).cos(), sum);
            sum = m(12.0, (om3 - om4).cos(), sum);
            sum = m(-13.0, (pi3 - pi4).cos(), sum);
            sum = m(1621.0, (l4 - pi3).cos(), sum);
            sum = m(-24.0, (m((2.0), (psi - pij), (l4 - pi4))).cos(), sum);
            sum = m(-17.0, ((l4 - pi4) - g).cos(), sum);
            sum = m(-73546.0, (l4 - pi4).cos(), sum);
            sum = m(15.0, ((l4 - pi4) + g).cos(), sum);
            sum = m(30.0, (m((2.0), (pij - psi), (l4 - pi4))).cos(), sum);
            sum = m(-5.0, (m((2.0), g, (l4 - pij))).cos(), sum);
            sum = m(-89.0, ((l4 - pij) - g).cos(), sum);
            sum = m(182.0, (l4 - pij).cos(), sum);
            sum = m(-6.0, (m(-(4.0), g, m(-(2.0), pij, (l4 + pi4)))).cos(), sum);
            sum = m(-62.0, (m(-(3.0), g, m(-(2.0), pij, (l4 + pi4)))).cos(), sum);
            sum = m(
                -543.0,
                (m(-(2.0), g, m(-(2.0), pij, (l4 + pi4)))).cos(),
                sum,
            );
            sum = m(27.0, (m(-(2.0), pij, (l4 + pi4)) - g).cos(), sum);
            sum = m(6.0, (m(-(2.0), pij, (l4 + pi4))).cos(), sum);
            sum = m(6.0, (((l4 + pi4) - om4) - psi).cos(), sum);
            sum = m(-9.0, (m(-(2.0), pi4, (l4 + pi3))).cos(), sum);
            sum = m(14.0, ((l4 + pi3) - pig2).cos(), sum);
            sum = m(13.0, (m(2.0, l4, -(pi3)) - pi4).cos(), sum);
            sum = m(-271.0, (2.0 * (l4 - pi4)).cos(), sum);
            sum = m(-25.0, (m(2.0, l4, -(pig2)) - g).cos(), sum);
            sum = m(-155.0, (m(2.0, l4, -(pig2))).cos(), sum);
            sum = m(-12.0, (m(2.0, l4, -(om3)) - om4).cos(), sum);
            sum = m(19.0, (m(2.0, l4, -(om3)) - psi).cos(), sum);
            sum = m(48.0, (2.0 * (l4 - om4)).cos(), sum);
            sum = m(-167.0, (m(2.0, l4, -(om4)) - psi).cos(), sum);
            sum = m(142.0, (2.0 * (l4 - psi)).cos(), sum);
            sum = m(-22.0, (m(-(2.0), l4, l3) + pi4).cos(), sum);
            sum = m(20.0, (m(-(2.0), l4, l3) + pi3).cos(), sum);
            sum = m(974.0, (l3 - l4).cos(), sum);
            sum = m(24.0, (m(2.0, l3, -(3.0 * l4)) + pi4).cos(), sum);
            sum = m(177.0, (2.0 * (l3 - l4)).cos(), sum);
            sum = m(4.0, (m(3.0, l3, -(4.0 * l4)) + pi4).cos(), sum);
            sum = m(42.0, (3.0 * (l3 - l4)).cos(), sum);
            sum = m(14.0, (4.0 * (l3 - l4)).cos(), sum);
            sum = m(5.0, (5.0 * (l3 - l4)).cos(), sum);
            sum = m(-8.0, (m((2.0), l4, m(-(3.0), l3, l2))).cos(), sum);
            sum = m(92.0, (l2 - l4).cos(), sum);
            sum = m(105.0, (l1 - l4).cos(), sum);
        }
        (JupiterMoon::Callisto, 1) => {
            sum = m(8.0, (m(2.0, psi, -(pi3)) - pi4).sin(), sum);
            sum = m(-9.0, (((psi - pi3) - pi4) + om4).sin(), sum);
            sum = m(27.0, (((psi - pi3) + pi4) - om4).sin(), sum);
            sum = m(-409.0, (2.0 * (psi - pi4)).sin(), sum);
            sum = m(310.0, (m(-(2.0), pi4, psi) + om4).sin(), sum);
            sum = m(-19.0, (m(-(2.0), pi4, psi) + om3).sin(), sum);
            sum = m(8.0, (m(2.0, psi, -(pi4)) - pij).sin(), sum);
            sum = m(-5.0, (((psi - pi4) - pij) + om4).sin(), sum);
            sum = m(63.0, (((psi - pi4) + pij) - om4).sin(), sum);
            sum = m(8.0, (m(2.0, psi, -(pig2)) - g).sin(), sum);
            sum = m(73.0, (m(2.0, psi, -(pig2))).sin(), sum);
            sum = m(-5768.0, (2.0 * (psi - pij)).sin(), sum);
            sum = m(16.0, ((psi + om4) - pig2).sin(), sum);
            sum = m(-97.0, (psi - om3).sin(), sum);
            sum = m(152.0, (2.0 * (psi - om4)).sin(), sum);
            sum = m(2070.0, (psi - om4).sin(), sum);
            sum = m(-5604.0, (g).sin(), sum);
            sum = m(-204.0, (2.0 * g).sin(), sum);
            sum = m(-10.0, (3.0 * g).sin(), sum);
            sum = m(24.0, ((gp - g) + phi3).sin(), sum);
            sum = m(11.0, (m(-(2.0), phi2, (gp + phi1))).sin(), sum);
            sum = m(52.0, (m(2.0, (gp - g), phi4)).sin(), sum);
            sum = m(61.0, (m(2.0, gp, -(g)) + phi1).sin(), sum);
            sum = m(25.0, ((m(3.0, gp, -(2.0 * g)) + phi2) + phi3).sin(), sum);
            sum = m(21.0, ((m(3.0, gp, -(g)) + phi1) - phi2).sin(), sum);
            sum = m(-45.0, (m(5.0, gp, -(3.0 * g)) + phi1).sin(), sum);
            sum = m(-495.0, (m(5.0, gp, -(3.0 * g)) + phi2).sin(), sum);
            sum = m(-44.0, (om3 - om4).sin(), sum);
            sum = m(5.0, ((pi4 - pij) - g).sin(), sum);
            sum = m(234.0, (pi4 - pij).sin(), sum);
            sum = m(11.0, (m(2.0, pi4, -(pig2))).sin(), sum);
            sum = m(-10.0, (m(2.0, pi4, -(om3)) - om4).sin(), sum);
            sum = m(68.0, (2.0 * (pi4 - om4)).sin(), sum);
            sum = m(-13.0, (((pi3 - pi4) - om4) + psi).sin(), sum);
            sum = m(-5988.0, (pi3 - pi4).sin(), sum);
            sum = m(-47.0, (((pi3 - pi4) + om3) - om4).sin(), sum);
            sum = m(-3249.0, (l4 - pi3).sin(), sum);
            sum = m(48.0, (m((2.0), (psi - pij), (l4 - pi4))).sin(), sum);
            sum = m(10.0, (((l4 - pi4) - om4) + psi).sin(), sum);
            sum = m(33.0, ((l4 - pi4) - g).sin(), sum);
            sum = m(147108.0, (l4 - pi4).sin(), sum);
            sum = m(-31.0, ((l4 - pi4) + g).sin(), sum);
            sum = m(-6.0, (((l4 - pi4) + om4) - psi).sin(), sum);
            sum = m(-61.0, (m((2.0), (pij - psi), (l4 - pi4))).sin(), sum);
            sum = m(10.0, (m(-(2.0), g, (l4 - pij))).sin(), sum);
            sum = m(178.0, ((l4 - pij) - g).sin(), sum);
            sum = m(-363.0, (l4 - pij).sin(), sum);
            sum = m(
                5.0,
                (m((2.0), g, m(-(5.0), gp, m(-(2.0), pij, (l4 + pi4)))) - phi1).sin(),
                sum,
            );
            sum = m(12.0, (m(-(4.0), g, m(-(2.0), pij, (l4 + pi4)))).sin(), sum);
            sum = m(124.0, (m(-(3.0), g, m(-(2.0), pij, (l4 + pi4)))).sin(), sum);
            sum = m(
                1088.0,
                (m(-(2.0), g, m(-(2.0), pij, (l4 + pi4)))).sin(),
                sum,
            );
            sum = m(-55.0, (m(-(2.0), pij, (l4 + pi4)) - g).sin(), sum);
            sum = m(-12.0, (m(-(2.0), pij, (l4 + pi4))).sin(), sum);
            sum = m(-13.0, (((l4 + pi4) - om4) - psi).sin(), sum);
            sum = m(6.0, (m(-(2.0), psi, (l4 + pi4))).sin(), sum);
            sum = m(17.0, (m(-(2.0), pi4, (l4 + pi3))).sin(), sum);
            sum = m(-28.0, ((l4 + pi3) - pig2).sin(), sum);
            sum = m(-33.0, (m(2.0, l4, -(pi3)) - pi4).sin(), sum);
            sum = m(676.0, (2.0 * (l4 - pi4)).sin(), sum);
            sum = m(36.0, (m(2.0, ((l4 - pij) - g), -(g))).sin(), sum);
            sum = m(218.0, (2.0 * ((l4 - pij) - g)).sin(), sum);
            sum = m(-5.0, (m(2.0, (l4 - pij), -(g))).sin(), sum);
            sum = m(12.0, (m(2.0, l4, -(om3)) - om4).sin(), sum);
            sum = m(-19.0, (m(2.0, l4, -(om3)) - psi).sin(), sum);
            sum = m(-48.0, (2.0 * (l4 - om4)).sin(), sum);
            sum = m(167.0, (m(2.0, l4, -(om4)) - psi).sin(), sum);
            sum = m(-142.0, (2.0 * (l4 - psi)).sin(), sum);
            sum = m(148.0, (m(-(2.0), l4, l3) + pi4).sin(), sum);
            sum = m(-94.0, (m(-(2.0), l4, l3) + pi3).sin(), sum);
            sum = m(-390.0, (l3 - l4).sin(), sum);
            sum = m(9.0, (m((2.0), pi4, m(2.0, l3, -(4.0 * l4)))).sin(), sum);
            sum = m(-37.0, (m(2.0, l3, -(3.0 * l4)) + pi4).sin(), sum);
            sum = m(6.0, (m(2.0, l3, -(3.0 * l4)) + pi3).sin(), sum);
            sum = m(-195.0, (2.0 * (l3 - l4)).sin(), sum);
            sum = m(
                6.0,
                ((m((2.0), pi4, m(3.0, l3, -(7.0 * l4))) + om4) + psi).sin(),
                sum,
            );
            sum = m(187.0, (m((4.0), pi4, m(3.0, l3, -(7.0 * l4)))).sin(), sum);
            sum = m(
                -149.0,
                (m((3.0), pi4, (m(3.0, l3, -(7.0 * l4)) + pi3))).sin(),
                sum,
            );
            sum = m(
                51.0,
                (m((2.0), (pi3 + pi4), m(3.0, l3, -(7.0 * l4)))).sin(),
                sum,
            );
            sum = m(
                -10.0,
                (m((3.0), pi3, m(3.0, l3, -(7.0 * l4))) + pi4).sin(),
                sum,
            );
            sum = m(6.0, (3.0 * (m(-(2.0), l4, l3) + pi4)).sin(), sum);
            sum = m(-8.0, (m(3.0, l3, -(4.0 * l4)) + pi4).sin(), sum);
            sum = m(-41.0, (3.0 * (l3 - l4)).sin(), sum);
            sum = m(-13.0, (4.0 * (l3 - l4)).sin(), sum);
            sum = m(-44.0, (m((2.0), l4, m(-(3.0), l3, l2))).sin(), sum);
            sum = m(89.0, (l2 - l4).sin(), sum);
            sum = m(106.0, (l1 - l4).sin(), sum);
        }
        (JupiterMoon::Callisto, 2) => {
            sum = m(8.0, (m(-(2.0), psi, (m(-(2.0), pij, l4) - om4))).sin(), sum);
            sum = m(8.0, (m(-(4.0), g, (m(-(2.0), pij, l4) + psi))).sin(), sum);
            sum = m(88.0, (m(-(3.0), g, (m(-(2.0), pij, l4) + psi))).sin(), sum);
            sum = m(773.0, (m(-(2.0), g, (m(-(2.0), pij, l4) + psi))).sin(), sum);
            sum = m(-38.0, ((m(-(2.0), pij, l4) + psi) - g).sin(), sum);
            sum = m(5.0, (m(-(2.0), pij, l4) + psi).sin(), sum);
            sum = m(9.0, (l4 - om1).sin(), sum);
            sum = m(-17.0, (l4 - om2).sin(), sum);
            sum = m(-5112.0, (l4 - om3).sin(), sum);
            sum = m(-7.0, ((l4 - om4) - g).sin(), sum);
            sum = m(44134.0, (l4 - om4).sin(), sum);
            sum = m(7.0, ((l4 - om4) + g).sin(), sum);
            sum = m(-102.0, ((l4 - psi) - g).sin(), sum);
            sum = m(-76579.0, (l4 - psi).sin(), sum);
            sum = m(104.0, ((l4 - psi) + g).sin(), sum);
            sum = m(
                -10.0,
                (m(-(2.0), g, m((5.0), gp, (l4 - psi))) + phi2).sin(),
                sum,
            );
            sum = m(-11.0, (m(-(2.0), l4, l3) + psi).sin(), sum);
            sum = m(7.0, (m(-(2.0), l4, l3) + om4).sin(), sum);
        }
        _ => unreachable!(),
    }
    sum * 1e-7
}
