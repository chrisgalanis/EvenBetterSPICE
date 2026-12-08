//! mcu: ctrl programs on MCU pins (DEVICES_EXT B9).
mod common;
use bs_engine::analysis;
use common::*;

#[test]
fn attiny85_runs_a_program() {
    // PB3 (pin 2) analog in, PB0 (pin 5) digital out: high when the input exceeds 1 V
    let p = r#"{"vdd":5,"pinmap":{"PB3":"ain0","PB0":"out0"},"code":"fn step(s, t, ain) { dout(0, ain[0] > 1.0); }","fs":1e4}"#;
    let c = net_var(
        &[
            ("V5", "vdc", &["v5", "0"], r#"{"v":5}"#),
            ("VI", "vpwl", &["ain", "0"], r#"{"points":[[0,0],[1e-3,0],[1.001e-3,2]]}"#),
            ("U1", "mcu", &["", "ain", "", "0", "o", "", "", "v5"], p),
            ("RL", "res", &["o", "0"], r#"{"r":1e5}"#),
        ],
        &[("U1", "attiny85_dip8")],
    );
    let w = analysis::tran(&c, 2e-3, 1e-5).unwrap();
    assert!(wave_at(&w, "V(o)", 0.9e-3) < 0.1);
    assert!(wave_at(&w, "V(o)", 1.9e-3) > 4.9, "{}", wave_at(&w, "V(o)", 1.9e-3));
    // supply current idd flows VCC -> GND
    let op = analysis::op(&c).unwrap();
    let k = op.part_ids.iter().position(|p| p == "U1").unwrap();
    assert!(op.pin_i[k][7] > 9e-3, "{}", op.pin_i[k][7]);
}

/// A pinmap channel number far beyond the supported 159 is an error, not a multi-gigabyte allocation.
#[test]
fn absurd_channel_numbers_are_rejected() {
    for ch in ["ain4000000000", "out99999999999", "out1000000"] {
        let p = format!(r#"{{"vdd":5,"pinmap":{{"PB3":"{ch}"}},"code":"fn step(s, t, ain) {{ }}"}}"#);
        let c = net_var(&[("V5", "vdc", &["v5", "0"], r#"{"v":5}"#), ("U1", "mcu", &["", "a", "", "0", "o", "", "", "v5"], &p)], &[("U1", "attiny85_dip8")]);
        let e = analysis::op(&c).unwrap_err();
        assert!(e.iter().any(|d| d.message.contains("U1 (mcu)")), "{ch}: {e:#?}");
    }
}

#[test]
fn mcu_without_code_is_a_gpio_chip_and_bad_pinmap_is_reported() {
    // no program: a powered chip (idd from VCC) whose pins are inputs, not a placeholder
    let c = net_var(&[("V5", "vdc", &["v5", "0"], r#"{"v":5}"#), ("U1", "mcu", &["", "", "", "0", "", "", "", "v5"], "{}")], &[("U1", "attiny85_dip8")]);
    let op = analysis::op(&c).unwrap();
    assert!(!op.diags.iter().any(|d| d.code == "W_NO_MODEL"), "{:?}", op.diags);
    let k = op.part_ids.iter().position(|p| p == "U1").unwrap();
    assert!(close_rel(op.pin_i[k][7], 10e-3, 1e-2), "{}", op.pin_i[k][7]);
    let r = net_unchecked(&[("V5", "vdc", &["v5", "0"], r#"{"v":5}"#), ("U1", "mcu", &["v5", "0", "a", "b", "c", "d"], r#"{"pinmap":{"PZ9":"out0"},"code":"fn step(s,t,a){}"}"#)]);
    let c = r.unwrap();
    let e = analysis::op(&c).unwrap_err();
    assert!(e.iter().any(|d| d.message.starts_with("U1 (mcu) pinmap names pin PZ9")), "{e:#?}");
}

/// A part with `firmware`: the running program sets the pin modes (`fw_<pin>`) while the circuit runs, without a rebuild.
#[test]
fn firmware_sets_pin_modes_in_place() {
    let p = r#"{"pinout":"VDD:t GND:b A:l B:r","firmware":"blink.bin","gpio":"A=in_pu"}"#;
    let c = net(&[
        ("V1", "vdc", &["v", "0"], r#"{"v":3.3}"#),
        ("U1", "mcu", &["v", "0", "a", "b"], p),
        ("RB", "res", &["b", "0"], r#"{"r":1000}"#),
        ("RA", "res", &["a", "0"], r#"{"r":40000}"#),
        ("C1", "cap", &["x", "0"], r#"{"c":1e-6,"ic":2}"#),
        ("R1", "res", &["x", "0"], r#"{"r":1e6}"#),
    ]);
    let mut l = bs_engine::Live::new(&c).unwrap();
    let v = |l: &bs_engine::Live, n: &str| {
        let f = l.frame();
        f.node_v[f.net_names.iter().position(|x| x == n).unwrap()]
    };
    let high = 3.3 * 1000.0 / 1025.0;
    l.advance(1e-3, 1e9);
    assert!((v(&l, "a") - 1.65).abs() < 0.01, "pull-up from gpio before the firmware runs: {}", v(&l, "a"));
    assert!(v(&l, "b") < 0.01);
    let t = l.frame().t;
    for (key, value, a, b) in [("fw_B", 4.0, 1.65, high), ("fw_A", 0.0, 0.0, high), ("fw_B", 3.0, 0.0, 0.0), ("fw_A", 1.0, 1.65, 0.0), ("fw_A", 2.0, 0.0, 0.0), ("fw_A", -1.0, 1.65, 0.0)] {
        l.set_param("U1", key, value).unwrap();
        l.advance(1e-4, 1e9);
        assert!((v(&l, "a") - a).abs() < 0.01 && (v(&l, "b") - b).abs() < 0.01, "{key} = {value}: a {} b {}", v(&l, "a"), v(&l, "b"));
    }
    assert!(l.frame().t > t + 5e-4, "time goes on");
    // PWM: the mean of 25 % at 10 kHz over whole periods
    l.set_param("U1", "fw_B_hz", 1e4).unwrap();
    l.set_param("U1", "fw_B_duty", 0.25).unwrap();
    l.set_param("U1", "fw_B", 7.0).unwrap();
    let (mut on, t0) = (0.0, l.frame().t);
    while l.frame().t < t0 + 2e-3 {
        let t = l.frame().t;
        l.advance(1e-6, 1e9);
        on += if v(&l, "b") > 1.5 { l.frame().t - t } else { 0.0 };
    }
    let duty = on / (l.frame().t - t0);
    assert!((duty - 0.25).abs() < 0.03, "{duty}");
    // the currents of the switched pull-up balance
    l.set_param("U1", "fw_A", 1.0).unwrap();
    l.advance(1e-4, 1e9);
    let f = l.frame();
    let k = c.parts.iter().position(|p| p.id == "U1").unwrap();
    let sum: f64 = f.pin_i[k].iter().sum();
    assert!(sum.abs() < 1e-9, "{sum}");
}
