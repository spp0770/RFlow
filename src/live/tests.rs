use super::*;
use crate::logs::Log;

#[test]
fn guide_counts_available_readings_including_zero_but_ignores_stale_data() {
    use crate::logs::Unit;
    let mut live = Live::default();
    live.names
        .extend(["CPU_FAN_RPM", "fan2 RPM", "gpu_C", "temp C", "CPU_pct"].map(String::from));
    assert_eq!(live.count(Unit::Rpm), 0);
    live.history
        .push_back(vec![Some(0.), None, Some(56.), Some(f64::NAN), Some(25.)]);
    live.last = Some(Instant::now());
    assert_eq!(live.count(Unit::Rpm), 1);
    assert_eq!(live.count(Unit::Celsius), 1);
    live.last = Some(Instant::now() - Duration::from_secs(10));
    assert_eq!(live.count(Unit::Rpm), 0);
    assert_eq!(live.count(Unit::Celsius), 0);
}

struct Probe;
impl Sensors for Probe {
    fn columns(&self) -> Vec<String> {
        vec!["CPU_package_C".into(), "CPU_FAN_RPM".into()]
    }
    fn read(&mut self, values: &mut Vec<Option<f64>>) {
        values.extend([Some(63.), Some(1850.)]);
    }
}

#[test]
fn background_recorder_flushes_markers_and_actual_control_only() {
    let dir = std::env::temp_dir().join(format!("rflow-stream-{}-{}", std::process::id(), now()));
    let (send, commands) = mpsc::channel();
    let (notify, events) = mpsc::channel();
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            stream(
                &mut Probe,
                commands,
                notify,
                &Mutex::new(None),
                &AtomicU32::new(0),
                Ok(dir.clone()),
            )
        });
        let event = || events.recv_timeout(Duration::from_secs(3)).unwrap();
        assert!(matches!(event(), Event::Ready(_)));
        send.send(Command::Pause(true)).unwrap();
        send.send(Command::Start(300)).unwrap();
        let Event::Started(path) = event() else {
            panic!("missing recording")
        };
        send.send(Command::Mark).unwrap();
        send.send(Command::Stop).unwrap();
        assert!(matches!(event(),Event::Saved(p) if p==path));
        drop(send);
        worker.join().unwrap().unwrap();
        let log = Log::open(&path).unwrap();
        assert_eq!(log.marks.len(), 1);
        assert_eq!(log.signals.len(), 2);
        assert_eq!(log.signals[1].bursts, 1);
        std::fs::remove_file(path).unwrap();
    });
    let mut disk = Disk::open(&Probe.columns(), 300, &dir).unwrap();
    let mut data = vec![Some(64.), Some(1900.)];
    disk.row(Instant::now(), now(), 100, &mut data, (6250 << 8) | 43)
        .unwrap();
    assert_eq!(data.len(), 2);
    drop(disk.file);
    let log = Log::open(&disk.path).unwrap();
    assert_eq!(log.signals[2].max, 62.5);
    assert_eq!(log.signals[3].max, 43.);
    std::fs::remove_file(disk.path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}
