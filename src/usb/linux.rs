use super::{Cooler, cooler};
use std::{fs, path::Path};
#[cfg(target_os = "linux")]
pub(super) fn detect() -> Result<Vec<Cooler>, ()> {
    scan(Path::new("/sys/bus/usb/devices"))
}
fn scan(root: &Path) -> Result<Vec<Cooler>, ()> {
    let mut found = Vec::new();
    for entry in fs::read_dir(root).map_err(|_| ())? {
        let entry = entry.map_err(|_| ())?;
        let name = entry.file_name();
        let name = name.to_str().ok_or(())?;
        // Interfaces have a colon, root hubs aren't cooling devices.
        if name.contains(':') || name.starts_with("usb") {
            continue;
        }
        let id = |attr: &str| {
            let s = fs::read_to_string(entry.path().join(attr)).map_err(|_| ())?;
            if s.trim().len() != 4 {
                return Err(());
            }
            u16::from_str_radix(s.trim(), 16).map_err(|_| ())
        };
        if let Some(c) = cooler(id("idVendor")?, id("idProduct")?) {
            found.push(c);
        }
    }
    Ok(found)
}
#[test]
fn incomplete_sysfs_is_not_an_empty_usb_bus() {
    let root = std::env::temp_dir().join(format!("rflow-usb-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let dir = root.join("1-2.1");
    fs::create_dir(&dir).unwrap();
    #[cfg(not(windows))]
    fs::create_dir(root.join("1-2.1:1.0")).unwrap();
    assert!(scan(&root).is_err());
    fs::write(dir.join("idVendor"), "1e71\n").unwrap();
    fs::write(dir.join("idProduct"), "170e\n").unwrap();
    assert_eq!(scan(&root).unwrap(), [cooler(0x1e71, 0x170e).unwrap()]);
    fs::write(dir.join("idProduct"), "FFFF").unwrap();
    assert!(scan(&root).unwrap().is_empty());
    fs::remove_dir_all(&root).unwrap();
}
