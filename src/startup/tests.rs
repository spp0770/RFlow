use super::*;
fn fan(name: &str, rpm: u32, writable: bool) -> link::Fan {
    link::Fan {
        nv_min: None,
        gpu: false,
        key: None,
        name: name.into(),
        rpm,
        reason: if writable { "-" } else { "read only" }.into(),
    }
}
#[test]
fn match_by_exact_header_and_role_only() {
    let cpu = || fan(FAN, 920, true);
    let opt = || fan(OPT, 2850, false);
    assert_eq!(pair(&[opt(), fan("SYS_FAN", 777, true), cpu()]), Ok(2));
    for bad in [
        vec![cpu()],
        vec![opt()],
        vec![cpu(), cpu(), opt()],
        vec![cpu(), opt(), opt()],
        vec![cpu(), fan(OPT, 2800, true)],
        vec![cpu(), fan(OPT, 900, false)],
        vec![fan(FAN, 925, false), opt()],
        vec![fan(FAN, 2700, true), opt()],
    ] {
        assert!(pair(&bad).is_err());
    }
}
#[test]
fn login_definition_uses_fixed_interactive_action() {
    let xml = definition("S-1-2-3", Path::new(r"C:\Programs & Apps\RFlow"));
    assert_eq!(xml.matches("<UserId>S-1-2-3</UserId>").count(), 2);
    for s in [
        "<LogonType>InteractiveToken</LogonType>",
        "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
        "<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>",
        r"<Command>C:\Programs &amp; Apps\RFlow\RFlow.exe</Command>",
        "<Arguments>--resume-cpu</Arguments>",
    ] {
        assert!(xml.contains(s));
    }
    assert_eq!(xml.matches("<Exec>").count(), 2);
    let sync=xml.find(r"<Command>C:\Programs &amp; Apps\RFlow\RFlowSync.exe</Command><Arguments>--sync-startup</Arguments>").unwrap();
    assert!(sync < xml.find("--resume-cpu").unwrap());
}
#[test]
#[ignore = "Build the Rust mock with cargo build --example mock first"]
fn startup_waits_for_idle_and_checks_the_response() {
    let fake = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/debug/examples/mock.exe");
    let mut link = link::Link::spawn(0, fake).unwrap();
    link.targets[0].fan.name = FAN.into();
    let mut curve = Curve::preset(0);
    curve.points[0][1] = 42;
    curve.points[1][1] = 42;
    let binding = Binding {
        slot: 0,
        curve,
        cpu: String::new(),
        board: String::new(),
    };
    let dir = std::env::temp_dir().join(format!("rflow-guard-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let mut guard = Guard {
        dir: dir.clone(),
        binding: Plan::Cpu(binding),
        started: Instant::now(),
        low: 0,
        armed: None,
        response: false,
        settled: false,
        recovery_reads: None,
    };
    let mut ctl = rflow::Controller::default();
    for n in 1..=34 {
        let mut sample = loop {
            if let Some(s) = link.poll().unwrap() {
                break s;
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        if n == 32 {
            sample.raw = 80.
        }
        guard.update(&mut link, &sample, curve, &mut ctl).unwrap();
        assert_eq!(link.armed, n >= 33);
        link.request(ctl.tick(&curve, sample.raw, 0.5).unwrap().duty)
            .unwrap();
    }
    guard.armed = Some(Instant::now() - Duration::from_secs(10));
    let s = link::Sample {
        raw: 60.,
        rpm: 890,
        applied: 85,
        ..Default::default()
    };
    assert!(guard.update(&mut link, &s, curve, &mut ctl).is_err());
    // A configured task and a matching fan name alone never authorize
    // an automatic takeover. Require a live, verified controller.
    let mut app = App::new();
    app.machine.admin = true;
    app.machine.cpu.clear();
    app.machine.board.clear();
    app.startup.mode = Mode::Cpu;
    app.profiles.selected = 0;
    app.profiles.curves[0] = curve;
    app.applied = 50;
    app.link = Some(link);
    assert!(!guard.can_resume(&app));
    guard.response = true;
    assert!(guard.can_resume(&app));
    assert!(!guard.check_restart(&app)); // not launched by the protected task
    app.startup.mode = Mode::Off;
    assert!(!guard.can_resume(&app));
    app.startup.mode = Mode::Cpu;
    app.profiles.selected = 1;
    assert!(!guard.can_resume(&app));
    let link = app.link.take().unwrap();
    link.stop().unwrap();
    fs::remove_file(dir.join("session.txt")).unwrap();
    fs::remove_dir(dir).unwrap();
}
