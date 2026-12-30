use super::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

#[test]
fn tachometer_does_not_mix_bytes_when_rolling_over() {
    struct Counter(Cell<usize>, [u8; 9]);
    impl Registers for Counter {
        fn read(&self, reg: u16) -> Result<u8> {
            let i = self.0.get();
            assert_eq!(reg, [0x83, 0x82, 0x83][i % 3]);
            self.0.set(i + 1);
            Ok(self.1[i])
        }
        fn write(&self, _: u16, _: u8) -> Result<()> {
            panic!("read only")
        }
    }
    let read = |b| stable_count(&Counter(Cell::new(0), b), 0x82, 0x83);
    assert_eq!(read([0, 255, 1, 1, 1, 1, 0, 0, 0]), Ok(257));
    assert_eq!(read([1, 0, 0, 0, 254, 0, 0, 0, 0]), Ok(254));
    assert!(read([1, 255, 0, 1, 255, 0, 1, 255, 0]).is_err());
}

#[derive(Default)]
struct Fixture {
    data: RefCell<BTreeMap<u16, u8>>,
    writes: RefCell<Vec<(u16, u8)>>,
    fail: Cell<Option<u16>>,
    ignore: Cell<Option<u16>>,
}
impl Fixture {
    fn new(values: &[(u16, u8)]) -> Self {
        let f = Self::default();
        f.data.borrow_mut().extend(values.iter().copied());
        f
    }
}
impl Registers for Fixture {
    fn read(&self, reg: u16) -> Result<u8> {
        self.data
            .borrow()
            .get(&reg)
            .copied()
            .ok_or_else(|| format!("unexpected read {reg:x}"))
    }
    fn write(&self, reg: u16, v: u8) -> Result<()> {
        self.writes.borrow_mut().push((reg, v));
        if self.ignore.get() != Some(reg) {
            self.data.borrow_mut().insert(reg, v);
        }
        if self.fail.get() == Some(reg) {
            self.fail.set(None);
            return Err("interrupted write".into());
        }
        Ok(())
    }
}
const CPU: Channel = Channel {
    chip: Chip::Ite(0x8696),
    index: 0,
};
const ASUS: Channel = Channel {
    chip: Chip::Nct(0xd802),
    index: 1,
};
const X870: &str = "X870 AORUS ELITE WIFI7 ICE";
fn ite() -> Fixture {
    Fixture::new(&[
        (0x13, 0x77),
        (0x15, 0x82),
        (0x63, 144),
        (0x0d, 0xee),
        (0x18, 2),
    ])
}
fn nct() -> Fixture {
    Fixture::new(&[(0x202, 0x43), (0x209, 126), (0x4b2, 46), (0x4b3, 28)])
}
fn cpu_out(io: &Fixture) -> Result<Output> {
    CPU.output(
        io,
        CPU.header(Vendor::Gigabyte, X870, 0),
        CPU.rpm(io)?,
        false,
    )
}

#[test]
fn mappings_exclude_opt_pump_unmapped_and_wrong_ids() {
    assert_eq!(CPU.header(Vendor::Gigabyte, X870, 0), Some("CPU_FAN"));
    assert_eq!(
        ASUS.header(Vendor::Asus, "PRIME B650-PLUS", 0),
        Some("CPU_FAN")
    );
    for i in 4..6 {
        assert_eq!(
            Channel { index: i, ..CPU }.header(Vendor::Gigabyte, X870, 0),
            None
        );
        assert_eq!(
            Channel { index: i, ..ASUS }.header(Vendor::Asus, "PRIME B650-PLUS", 0),
            None
        );
    }
    let ch = Channel {
        index: 3,
        chip: Chip::Ite(0x8689),
    };
    assert_eq!(ch.header(Vendor::Gigabyte, "Z790 UD", 0), None);
    assert_eq!(
        ch.header(Vendor::Gigabyte, "Z790 GAMING X", 0),
        Some("SYS_FAN3")
    );
    for header in [
        CPU.header(Vendor::Gigabyte, X870, 1),
        CPU.header(Vendor::Other, X870, 0),
        CPU.header(Vendor::Gigabyte, "X870 AORUS", 0),
        ch.header(Vendor::Gigabyte, X870, 0),
    ] {
        assert!(CPU.output(&ite(), header, 900, false).is_err());
    }
}

#[test]
fn low_pwm_needs_takeover_and_leaves_opt_untouched() {
    let io = ite();
    let mut out = cpu_out(&io).unwrap();
    assert!(out.set_low(&io, 30).is_err());
    out.set(&io, 100).unwrap();
    assert!(out.set(&io, 39).is_err());
    assert!(out.set_low(&io, 24).is_err());
    out.set_low(&io, 25).unwrap();
    out.set_low(&io, 30).unwrap();
    out.restore(&io).unwrap();
    assert_eq!(
        &*io.writes.borrow(),
        &[
            (0x15, 2),
            (0x63, 255),
            (0x63, 64),
            (0x63, 77),
            (0x63, 255),
            (0x15, 0x82)
        ]
    );
}

#[test]
fn ite_automatic_restore_never_writes_shared_enable_or_opt() {
    let io = ite();
    assert_eq!(CPU.rpm(&io), Ok(900));
    let mut out = cpu_out(&io).unwrap();
    out.restore(&io).unwrap();
    assert!(out.set(&io, 51).is_err());
    assert!(io.writes.borrow().is_empty());
    out.set(&io, 100).unwrap();
    out.set(&io, 51).unwrap();
    out.set(&io, 51).unwrap();
    out.restore(&io).unwrap();
    out.restore(&io).unwrap();
    assert_eq!(
        &*io.writes.borrow(),
        &[
            (0x15, 2),
            (0x63, 255),
            (0x63, 130),
            (0x63, 255),
            (0x15, 0x82)
        ]
    );
}

#[test]
fn nuvoton_preserves_fan_mode_bits_and_command() {
    let io = nct();
    assert_eq!(ASUS.rpm(&io), Ok(900));
    let mut out = ASUS.output(&io, Some("CPU_FAN"), 900, false).unwrap();
    out.set(&io, 100).unwrap();
    assert_eq!(io.read(0x202), Ok(3));
    out.set(&io, 40).unwrap();
    assert_eq!(io.read(0x209), Ok(102));
    out.restore(&io).unwrap();
    assert_eq!(io.read(0x202), Ok(0x43));
    assert_eq!(io.read(0x209), Ok(126));
    assert_eq!(io.writes.borrow()[0], (0x209, 255));
}

#[test]
fn no_takeover_of_manual_changed_or_disabled_fan() {
    let io = ite();
    let mut out = cpu_out(&io).unwrap();
    io.data.borrow_mut().insert(0x15, 0x02);
    assert!(cpu_out(&io).is_err());
    assert!(out.set(&io, 100).is_err());
    out.restore(&io).unwrap();
    io.data.borrow_mut().insert(0x15, 0x82);
    io.data.borrow_mut().insert(0x13, 0x70);
    assert!(cpu_out(&io).is_err());
    assert!(io.writes.borrow().is_empty());
    let io = ite();
    assert!(CPU.output(&io, Some("CPU_FAN"), 900, true).is_err());
    io.data.borrow_mut().extend([(0x0d, 255), (0x18, 255)]);
    assert_eq!(CPU.rpm(&io), Ok(0));
    assert!(cpu_out(&io).is_err());
}

#[test]
fn failures_during_takeover_and_readback_are_recoverable() {
    for reg in [0x15, 0x63] {
        let io = ite();
        let mut out = cpu_out(&io).unwrap();
        io.fail.set(Some(reg));
        assert!(out.set(&io, 100).is_err());
        assert!(out.touched());
        out.restore(&io).unwrap();
        assert_eq!(io.read(0x15), Ok(0x82));
    }
    let io = ite();
    let mut out = cpu_out(&io).unwrap();
    out.set(&io, 100).unwrap();
    io.ignore.set(Some(0x63));
    assert!(out.set(&io, 60).is_err());
    io.ignore.set(Some(0x15));
    assert!(out.restore(&io).is_err());
    assert!(out.touched());
    assert_eq!(io.read(0x63), Ok(255));
    io.ignore.set(None);
    out.restore(&io).unwrap();
    assert!(!out.touched());
}

#[test]
fn disabled_after_scan_and_changed_duty_block_writes() {
    let io = ite();
    let mut out = cpu_out(&io).unwrap();
    io.data.borrow_mut().insert(0x13, 0x76);
    assert!(out.set(&io, 100).is_err());
    assert!(io.writes.borrow().is_empty());
    io.data.borrow_mut().insert(0x13, 0x77);
    out.set(&io, 100).unwrap();
    io.data.borrow_mut().insert(0x63, 123);
    assert!(out.set(&io, 100).is_err());
    out.restore(&io).unwrap();
    assert_eq!(io.read(0x15), Ok(0x82));
}

#[test]
fn ite_8689_and_nuvoton_reject_manual_modes_and_recover_auto() {
    let io = ite();
    let fan = Channel {
        chip: Chip::Ite(0x8689),
        index: 0,
    };
    let mut out = fan
        .output(
            &io,
            fan.header(Vendor::Gigabyte, "B650 AORUS ELITE AX", 0),
            900,
            false,
        )
        .unwrap();
    out.set(&io, 100).unwrap();
    assert_eq!(io.read(0x15), Ok(0x7f));
    out.restore(&io).unwrap();
    assert_eq!(io.read(0x15), Ok(0x82));
    let io = nct();
    for mode in [0x00, 0x03, 0x30, 0xff] {
        io.data.borrow_mut().insert(0x202, mode);
        assert!(ASUS.output(&io, Some("CPU_FAN"), 900, false).is_err());
    }
    assert!(io.writes.borrow().is_empty());
}

#[test]
fn high_speed_tach_blocks_even_cpu_fan() {
    let io = ite();
    assert!(CPU.output(&io, Some("CPU_FAN"), 2800, false).is_err());
    assert!(io.writes.borrow().is_empty());
}

#[test]
fn secondary_and_opt_names_do_not_grant_control() {
    let io = ite();
    for (index, label) in ["FAN5_PUMP", "FAN6_PUMP", "SYS_FAN4"]
        .into_iter()
        .enumerate()
    {
        let ch = Channel {
            chip: Chip::Ite(0x8695),
            index,
        };
        assert_eq!(ch.protected_name(true), Some(label));
        assert_eq!(ch.protected_name(false), None);
        assert!(ch.header(Vendor::Gigabyte, X870, 1).is_none());
        assert!(ch.output(&io, Some(label), 900, false).is_err());
    }
    let opt = Channel { index: 4, ..CPU };
    assert_eq!(opt.protected_name(true), Some("CPU_OPT"));
    assert!(opt.header(Vendor::Gigabyte, X870, 0).is_none());
    assert!(opt.output(&io, Some("CPU_OPT"), 2800, false).is_err());
    assert!(io.writes.borrow().is_empty());
}
