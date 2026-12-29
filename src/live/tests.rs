use super::*;

#[test]
fn counts_available_readings_including_zero_but_ignores_stale_data() {
    let mut live = Live::default();
    live.names
        .extend(["CPU_FAN_RPM", "fan2 RPM", "gpu_C", "temp C", "CPU_pct"].map(String::from));
    assert_eq!(live.count(Unit::Rpm), 0);
    live.values = vec![Some(0.), None, Some(56.), Some(f64::NAN), Some(25.)];
    live.last = Some(Instant::now());
    assert_eq!(live.count(Unit::Rpm), 1);
    assert_eq!(live.count(Unit::Celsius), 1);
    live.last = Some(Instant::now() - Duration::from_secs(10));
    assert_eq!(live.count(Unit::Rpm), 0);
    assert_eq!(live.count(Unit::Celsius), 0);
}

struct Probe(Sender<usize>, usize);
impl Sensors for Probe {
    fn columns(&self) -> Vec<String> {
        vec!["CPU_package_C".into(), "CPU_FAN_RPM".into()]
    }
    fn read(&mut self, values: &mut Vec<Option<f64>>) {
        self.1 += 1;
        values.extend([Some(63.), Some(1800. + self.1 as f64)]);
        self.0.send(self.1).unwrap();
    }
}

#[test]
fn paused_worker_sleeps_and_only_publishes_the_latest_frame() {
    let (pause, commands) = mpsc::channel();
    pause.send(true).unwrap();
    let (notify, reads) = mpsc::channel();
    let newest = Arc::new(Mutex::new(Latest::default()));
    let out = newest.clone();
    let worker = std::thread::spawn(move || stream(&mut Probe(notify, 0), commands, &out));
    let mut live = Live {
        source: Some(Source {
            pause,
            newest,
            worker,
        }),
        ..Live::default()
    };
    assert_eq!(
        reads.recv_timeout(Duration::from_millis(40)),
        Err(RecvTimeoutError::Timeout)
    );
    for n in 1..=2 {
        live.pause(false);
        assert!(!live.parked());
        assert_eq!(reads.recv_timeout(Duration::from_secs(2)), Ok(n));
        live.pause(true);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    assert!(
        !live.parked(),
        "a pending sensor frame must be checked first"
    );
    loop {
        live.poll(None);
        if live.parked() && live.values.get(1) == Some(&Some(1802.)) {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(live.ready());
    assert_eq!(live.count(Unit::Rpm), 1);
    assert_eq!(live.values, [Some(63.), Some(1802.)]);
    live.shutdown();
    assert!(!live.ready());
    assert_eq!(
        reads.recv_timeout(Duration::from_secs(2)),
        Err(RecvTimeoutError::Disconnected)
    );
}

#[test]
fn changed_layout_stops_without_publishing_misaligned_values() {
    struct Changed;
    impl Sensors for Changed {
        fn columns(&self) -> Vec<String> {
            vec!["CPU_FAN_RPM".into()]
        }
        fn read(&mut self, _: &mut Vec<Option<f64>>) {}
    }
    let (_pause, commands) = mpsc::channel();
    let latest = Mutex::new(Latest::default());
    assert!(stream(&mut Changed, commands, &latest).is_err());
    assert!(latest.lock().unwrap().frame.is_none());
}
