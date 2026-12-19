//! Phase counters for the single-job polyMesh benchmark. No clocks, counters or
//! reporting in normal builds. Nested timers are inclusive, not additive.

#[cfg(not(feature = "profile-polymesh"))]
pub(crate) struct Timer;

#[cfg(not(feature = "profile-polymesh"))]
impl Timer {
    pub(crate) fn start() -> Self {
        Self
    }

    pub(crate) fn lap(&mut self, _: &'static str) {}
}

#[cfg(feature = "profile-polymesh")]
pub use enabled::take;
#[cfg(feature = "profile-polymesh")]
pub(crate) use enabled::Timer;

#[cfg(feature = "profile-polymesh")]
mod enabled {
    use serde::Serialize;
    use std::collections::BTreeMap;
    use std::sync::Mutex;
    #[cfg(target_os = "linux")]
    use std::time::Duration;
    use std::time::Instant;

    #[derive(Default, Serialize)]
    pub struct Sample {
        calls: u64,
        wall_us: u64,
        #[cfg(target_os = "linux")]
        cpu_us: u64,
        #[cfg(target_os = "linux")]
        major_faults: u64,
        #[cfg(target_os = "linux")]
        read_blocks: u64,
        #[cfg(target_os = "linux")]
        written_blocks: u64,
    }

    static TOTALS: Mutex<BTreeMap<&'static str, Sample>> = Mutex::new(BTreeMap::new());

    pub fn take() -> BTreeMap<&'static str, Sample> {
        std::mem::take(&mut *TOTALS.lock().unwrap())
    }

    pub(crate) struct Timer {
        start: Instant,
        #[cfg(target_os = "linux")]
        usage: libc::rusage,
    }

    impl Timer {
        pub(crate) fn start() -> Self {
            Self {
                start: Instant::now(),
                #[cfg(target_os = "linux")]
                usage: {
                    let mut out = std::mem::MaybeUninit::uninit();
                    // SAFETY: getrusage initializes the provided struct on success.
                    unsafe {
                        assert_eq!(libc::getrusage(libc::RUSAGE_SELF, out.as_mut_ptr()), 0);
                        out.assume_init()
                    }
                },
            }
        }

        /// Call at batch boundaries, never in a per-face or per-point loop.
        pub(crate) fn lap(&mut self, name: &'static str) {
            let end = Self::start();
            let mut totals = TOTALS.lock().unwrap();
            let sample = totals.entry(name).or_default();
            sample.calls += 1;
            sample.wall_us += end.start.duration_since(self.start).as_micros() as u64;
            #[cfg(target_os = "linux")]
            {
                let cpu = |u: &libc::rusage| {
                    let time = |t: libc::timeval| {
                        Duration::from_secs(t.tv_sec as u64)
                            + Duration::from_micros(t.tv_usec as u64)
                    };
                    time(u.ru_utime) + time(u.ru_stime)
                };
                let (a, b) = (&self.usage, &end.usage);
                sample.cpu_us += cpu(b).saturating_sub(cpu(a)).as_micros() as u64;
                sample.major_faults += (b.ru_majflt - a.ru_majflt) as u64;
                sample.read_blocks += (b.ru_inblock - a.ru_inblock) as u64;
                sample.written_blocks += (b.ru_oublock - a.ru_oublock) as u64;
            }
            *self = end;
        }
    }
}
