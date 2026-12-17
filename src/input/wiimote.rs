//! Wii Remotes' cameras and motion sensors, read through the Linux kernel's
//! Wii driver (SPEC section 11, Pointing). Each remote shows up as several
//! input devices besides its buttons, which SDL reads: "Nintendo Wii
//! Remote IR", "... Accelerometer" and "... Motion Plus". A worker thread
//! per device reads it as a file and sends what it reports to the main
//! thread (rule 4). Opening the IR device turns the camera on.
//!
//! Elsewhere than Linux there are no remotes to point with.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tracing::{info, warn};

use super::aim::{Aim, Calibration};

/// What one device reported, at once.
#[derive(Debug, Clone, PartialEq)]
pub enum Reading {
    /// The dots the camera sees, in its pixels.
    Camera(Vec<(f32, f32)>),
    Accel([f32; 3]),
    Gyro([f32; 3]),
    /// The remote's buttons are this device, which SDL reads.
    Buttons(PathBuf),
    /// The device went away: the remote disconnected.
    Gone,
}

/// What one remote sees and aims at, for the setup screen.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteView {
    pub slot: usize,
    /// The dots the camera sees, in its 1024x768 pixels.
    pub dots: Vec<(f32, f32)>,
    /// Its aim, for `Calibration::from_targets`.
    pub aim: Option<(f32, f32)>,
}

/// A reading, from which remote and when.
struct Report {
    /// The remote's device in `/sys`: the same for all its parts.
    remote: PathBuf,
    reading: Reading,
    at: Instant,
}

struct Remote {
    id: PathBuf,
    /// Its cursor's colour: P1 to P4, in the order they connected.
    slot: usize,
    aim: Aim,
    /// Its buttons' device, as SDL names it, to tell which remote pressed.
    buttons: Option<PathBuf>,
}

pub struct Remotes {
    sender: Sender<Report>,
    reports: Receiver<Report>,
    /// Devices being read, so a second look doesn't open them twice.
    open: Arc<Mutex<HashSet<PathBuf>>>,
    remotes: Vec<Remote>,
    start: Instant,
    /// Not allowed to open a device: said once.
    refused: Arc<Mutex<bool>>,
}

impl Default for Remotes {
    fn default() -> Remotes {
        Remotes::new()
    }
}

impl Remotes {
    pub fn new() -> Remotes {
        let (sender, reports) = channel();
        Remotes {
            sender,
            reports,
            open: Arc::default(),
            remotes: Vec::new(),
            start: Instant::now(),
            refused: Arc::default(),
        }
    }

    /// Looks for remotes' cameras and motion sensors not read yet, on a
    /// worker thread. Call when a controller connects.
    pub fn look(&self) {
        if !cfg!(target_os = "linux") {
            return;
        }
        let sender = self.sender.clone();
        let open = Arc::clone(&self.open);
        let refused = Arc::clone(&self.refused);
        let spawned = std::thread::Builder::new()
            .name("wii-look".into())
            .spawn(move || {
                // The kernel adds a remote's parts a moment after its
                // buttons, and the camera's later still.
                for wait_ms in [0, 500, 1500] {
                    std::thread::sleep(std::time::Duration::from_millis(wait_ms));
                    for part in linux::parts() {
                        linux::read(part, &sender, &open, &refused);
                    }
                }
            });
        if let Err(error) = spawned {
            warn!("could not look for Wii Remotes: {error}");
        }
    }

    /// Takes in what the remotes reported. True if any did.
    pub fn update(&mut self) -> bool {
        let mut any = false;
        while let Ok(report) = self.reports.try_recv() {
            any = true;
            let now = (report.at - self.start).as_secs_f64();
            if report.reading == Reading::Gone {
                if self.remotes.iter().any(|r| r.id == report.remote) {
                    info!("Wii Remote pointer gone");
                }
                self.remotes.retain(|r| r.id != report.remote);
                continue;
            }
            let at = match self.remotes.iter().position(|r| r.id == report.remote) {
                Some(at) => at,
                None => {
                    let slot = (0..)
                        .find(|s| !self.remotes.iter().any(|r| r.slot == *s))
                        .unwrap_or(0);
                    info!("Wii Remote pointer {}", slot + 1);
                    self.remotes.push(Remote {
                        id: report.remote.clone(),
                        slot,
                        aim: Aim::new(),
                        buttons: None,
                    });
                    self.remotes.len() - 1
                }
            };
            let remote = &mut self.remotes[at];
            let aim = &mut remote.aim;
            match report.reading {
                Reading::Camera(dots) => aim.camera(&dots, now),
                Reading::Accel(a) => aim.accel(a),
                Reading::Gyro(g) => aim.gyro(g, now),
                Reading::Buttons(device) => remote.buttons = Some(device),
                Reading::Gone => {}
            }
        }
        any
    }

    fn now(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    /// Where each remote points now, as fractions of the window, with its
    /// slot: only those pointing at it.
    pub fn pointers(&self, calibration: &Calibration) -> Vec<(usize, (f32, f32))> {
        let now = self.now();
        self.remotes
            .iter()
            .filter_map(|r| Some((r.slot, r.aim.pointer(now, calibration)?)))
            .collect()
    }

    /// Where the remote whose buttons are `device` points now, if at the
    /// window.
    pub fn pointer_of(&self, device: &str, calibration: &Calibration) -> Option<(f32, f32)> {
        let remote = self
            .remotes
            .iter()
            .find(|r| r.buttons.as_deref() == Some(std::path::Path::new(device)))?;
        remote.aim.pointer(self.now(), calibration)
    }

    /// What each remote sees and aims at now.
    pub fn views(&self) -> Vec<RemoteView> {
        let now = self.now();
        self.remotes
            .iter()
            .map(|r| RemoteView {
                slot: r.slot,
                dots: r.aim.dots(now).to_vec(),
                aim: r.aim.aim(now),
            })
            .collect()
    }

    /// A remote is connected: its readings keep coming.
    pub fn any(&self) -> bool {
        !self.remotes.is_empty()
    }
}

/// The kernel's input events, as the files under `/dev/input` give them.
/// Pure, for tests.
mod events {
    /// `struct input_event` on 64-bit Linux: a time (two 64-bit numbers),
    /// then type, code and value.
    pub const SIZE: usize = 24;
    pub const SYN: u16 = 0;
    pub const ABS: u16 = 3;
    /// The camera's four dots: x and y each, from `ABS_HAT0X`.
    pub const FIRST_DOT: u16 = 0x10;
    /// The motion sensors' three axes, from `ABS_RX`.
    pub const FIRST_AXIS: u16 = 0x03;
    /// A coordinate the camera reports for a dot it doesn't see.
    pub const NO_DOT: i32 = 1023;

    pub fn parse(bytes: &[u8; SIZE]) -> (u16, u16, i32) {
        let kind = u16::from_ne_bytes([bytes[16], bytes[17]]);
        let code = u16::from_ne_bytes([bytes[18], bytes[19]]);
        let value = i32::from_ne_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
        (kind, code, value)
    }

    /// The dots seen, from the camera's last coordinates.
    pub fn dots(coords: &[i32; 8]) -> Vec<(f32, f32)> {
        coords
            .chunks(2)
            .filter(|c| c[0] != NO_DOT && c[1] != NO_DOT)
            .map(|c| (c[0] as f32, c[1] as f32))
            .collect()
    }
}

mod linux {
    use std::collections::HashSet;
    use std::fs::File;
    use std::io::Read;
    use std::path::PathBuf;
    use std::sync::mpsc::Sender;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use tracing::{debug, warn};

    use super::events::{self, ABS, FIRST_AXIS, FIRST_DOT, SIZE, SYN};
    use super::{Reading, Report};

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum Part {
        Camera,
        Accel,
        Gyro,
        /// Read by SDL, not by us: only its name is sent.
        Buttons,
    }

    /// One part of a remote, found in `/sys/class/input`.
    pub struct Found {
        part: Part,
        device: PathBuf,
        remote: PathBuf,
    }

    /// Every remote part the kernel shows now.
    pub fn parts() -> Vec<Found> {
        let Ok(entries) = std::fs::read_dir("/sys/class/input") else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(event) = name.to_str().filter(|n| n.starts_with("event")) else {
                continue;
            };
            let sys = entry.path().join("device");
            let Ok(device_name) = std::fs::read_to_string(sys.join("name")) else {
                continue;
            };
            let part = match device_name.trim() {
                "Nintendo Wii Remote IR" => Part::Camera,
                "Nintendo Wii Remote Accelerometer" => Part::Accel,
                "Nintendo Wii Remote Motion Plus" => Part::Gyro,
                "Nintendo Wii Remote" => Part::Buttons,
                _ => continue,
            };
            // All parts of one remote hang off the same HID device.
            let Ok(remote) = std::fs::canonicalize(sys.join("device")) else {
                continue;
            };
            found.push(Found {
                part,
                device: PathBuf::from("/dev/input").join(event),
                remote,
            });
        }
        found
    }

    /// Reads `found` on a thread of its own, unless it is read already.
    pub fn read(
        found: Found,
        sender: &Sender<Report>,
        open: &Arc<Mutex<HashSet<PathBuf>>>,
        refused: &Arc<Mutex<bool>>,
    ) {
        if found.part == Part::Buttons {
            let _ = sender.send(Report {
                remote: found.remote.clone(),
                reading: Reading::Buttons(found.device.clone()),
                at: Instant::now(),
            });
            return;
        }
        // A poisoned lock means a reader panicked; its set is still right.
        let mut reading = open.lock().unwrap_or_else(|e| e.into_inner());
        if reading.contains(&found.device) {
            return;
        }
        let file = match File::open(&found.device) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                let mut said = refused.lock().unwrap_or_else(|e| e.into_inner());
                if !*said {
                    *said = true;
                    warn!(
                        "Wii Remote pointer unavailable: not allowed to read {} (see the README)",
                        found.device.display()
                    );
                }
                return;
            }
            Err(error) => {
                debug!("{}: {error}", found.device.display());
                return;
            }
        };
        reading.insert(found.device.clone());
        drop(reading);
        let sender = sender.clone();
        let open = Arc::clone(open);
        let spawned = std::thread::Builder::new()
            .name("wii-read".into())
            .spawn(move || {
                run(file, &found, &sender);
                let mut reading = open.lock().unwrap_or_else(|e| e.into_inner());
                reading.remove(&found.device);
            });
        if let Err(error) = spawned {
            warn!("could not read a Wii Remote: {error}");
        }
    }

    /// Reads until the device goes away. Each report ends with a `SYN`.
    fn run(mut file: File, found: &Found, sender: &Sender<Report>) {
        debug!("reading {:?} at {}", found.part, found.device.display());
        let mut dots = [events::NO_DOT; 8];
        let mut axes = [0_i32; 3];
        let mut bytes = [0_u8; SIZE];
        loop {
            if file.read_exact(&mut bytes).is_err() {
                let _ = sender.send(Report {
                    remote: found.remote.clone(),
                    reading: Reading::Gone,
                    at: Instant::now(),
                });
                return;
            }
            let (kind, code, value) = events::parse(&bytes);
            match kind {
                ABS => match found.part {
                    Part::Camera => {
                        if let Some(slot) = code.checked_sub(FIRST_DOT)
                            && let Some(coord) = dots.get_mut(usize::from(slot))
                        {
                            *coord = value;
                        }
                    }
                    Part::Buttons => {}
                    Part::Accel | Part::Gyro => {
                        if let Some(axis) = code.checked_sub(FIRST_AXIS)
                            && let Some(v) = axes.get_mut(usize::from(axis))
                        {
                            *v = value;
                        }
                    }
                },
                SYN if code == 0 => {
                    let reading = match found.part {
                        Part::Camera => Reading::Camera(events::dots(&dots)),
                        Part::Accel => Reading::Accel(axes.map(|v| v as f32)),
                        Part::Gyro => Reading::Gyro(axes.map(|v| v as f32)),
                        Part::Buttons => return,
                    };
                    let report = Report {
                        remote: found.remote.clone(),
                        reading,
                        at: Instant::now(),
                    };
                    // The game has closed.
                    if sender.send(report).is_err() {
                        return;
                    }
                }
                _ => {}
            }
        }
    }
}

// Only 64-bit Linux lays input events out as `events` reads them.
#[cfg(all(target_os = "linux", not(target_pointer_width = "64")))]
compile_error!("Wii Remote events are read as 64-bit Linux lays them out");

#[cfg(test)]
mod tests {
    use super::events::*;

    fn event(kind: u16, code: u16, value: i32) -> [u8; SIZE] {
        let mut bytes = [0_u8; SIZE];
        bytes[16..18].copy_from_slice(&kind.to_ne_bytes());
        bytes[18..20].copy_from_slice(&code.to_ne_bytes());
        bytes[20..24].copy_from_slice(&value.to_ne_bytes());
        bytes
    }

    #[test]
    fn reads_an_event() {
        assert_eq!(parse(&event(ABS, 0x12, -756)), (ABS, 0x12, -756));
    }

    #[test]
    fn dots_out_of_view_are_left_out() {
        let coords = [652, 381, 548, 382, NO_DOT, NO_DOT, NO_DOT, NO_DOT];
        assert_eq!(dots(&coords), vec![(652.0, 381.0), (548.0, 382.0)]);
        assert!(dots(&[NO_DOT; 8]).is_empty());
    }
}
