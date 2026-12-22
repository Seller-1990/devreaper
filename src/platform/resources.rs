//! Read-only, demand-driven metrics. Keep just the previous counters, never
//! command lines, file contents, or a log of foreground application use.
use super::normalize_for_match;
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use sysinfo::System;

#[derive(Debug, Serialize)]
pub(crate) struct ResourceReport {
    memory_used_bytes: u64,
    memory_total_bytes: u64,
    uptime_seconds: u64,
    cpu_percent: Option<f32>,
    sample_seconds: Option<f64>,
    energy_available: bool,
    cpu_power_watts: Option<f64>,
    projects: BTreeMap<String, Vec<ProcessUsage>>,
    last_session_at: BTreeMap<String, DateTime<Utc>>,
}

#[derive(Debug, Serialize)]
struct ProcessUsage {
    pid: u32,
    name: String,
    rss_bytes: Option<u64>,
    runtime_seconds: Option<u64>,
    cpu_power_watts: Option<f64>,
    cpu_energy_joules: Option<f64>,
}

#[derive(Clone, Copy)]
struct Energy {
    // High-resolution process birth timestamp, not just a potentially reused PID.
    started: u64,
    nanojoules: u64,
}

#[cfg(target_os = "macos")]
fn process_energy(pid: u32) -> Option<Energy> {
    // Darwin <sys/resource.h>, struct rusage_info_v6. libc currently exposes
    // only the prefix through v4. V5 adds flags, V6 adds P-core counters,
    // total CPU energy, then 14 more u64 fields (including reserved space).
    #[repr(C)]
    struct UsageV6 {
        v4: libc::rusage_info_v4,
        flags: u64,
        performance_counters: [u64; 4],
        energy_nj: u64,
        tail: [u64; 14],
    }
    const RUSAGE_INFO_V6: libc::c_int = 6;
    const _: () = assert!(std::mem::size_of::<UsageV6>() == 456);
    let mut usage = std::mem::MaybeUninit::<UsageV6>::zeroed();
    // SAFETY: proc_pid_rusage writes the requested, fixed-size V6 structure to
    // the caller-provided aligned buffer. All fields are integer types.
    let status = unsafe {
        libc::proc_pid_rusage(
            pid as libc::c_int,
            RUSAGE_INFO_V6,
            usage.as_mut_ptr().cast(),
        )
    };
    if status != 0 {
        return None;
    }
    // SAFETY: the buffer was zero-initialized and the call succeeded.
    let usage = unsafe { usage.assume_init() };
    (usage.energy_nj != 0 && usage.v4.ri_proc_start_abstime != 0).then_some(Energy {
        started: usage.v4.ri_proc_start_abstime,
        nanojoules: usage.energy_nj,
    })
}

#[cfg(not(target_os = "macos"))]
fn process_energy(_: u32) -> Option<Energy> {
    None
}

fn match_key(path: &Path) -> PathBuf {
    let p = normalize_for_match(path);
    #[cfg(windows)]
    let p = PathBuf::from(p.to_string_lossy().to_ascii_lowercase());
    p
}

pub(crate) struct ProjectRoots<'a>(HashMap<PathBuf, &'a Path>);

impl<'a> ProjectRoots<'a> {
    pub(crate) fn new(projects: &'a HashSet<PathBuf>, home: &Path) -> Self {
        let mut roots = HashMap::new();
        let home = match_key(home);
        let temp = match_key(&super::system_tmp_path());
        for project in projects {
            let key = match_key(project);
            // A shell started in / or the home directory must not claim every app.
            if key.is_absolute() && key.parent().is_some() && !home.starts_with(&key) && key != temp
            {
                roots.insert(key, project.as_path());
            }
        }
        Self(roots)
    }

    fn find(&self, path: &Path) -> Option<&'a Path> {
        match_key(path)
            .ancestors()
            .find_map(|p| self.0.get(p).copied())
    }

    pub(crate) fn last_activity<'b>(
        &self,
        activity: impl Iterator<Item = (&'b Path, DateTime<Utc>)>,
    ) -> BTreeMap<String, DateTime<Utc>> {
        let mut times = BTreeMap::new();
        for (path, at) in activity {
            if let Some(project) = self.find(path) {
                times
                    .entry(project.to_string_lossy().into_owned())
                    .and_modify(|old: &mut DateTime<Utc>| *old = (*old).max(at))
                    .or_insert(at);
            }
        }
        times
    }

    fn owner(&self, cwd: Option<&Path>, exe: Option<&Path>) -> Option<&'a Path> {
        match (
            cwd.and_then(|p| self.find(p)),
            exe.and_then(|p| self.find(p)),
        ) {
            (Some(a), Some(b)) if a != b => None,
            (a, b) => a.or(b),
        }
    }
}

#[derive(Default)]
pub(crate) struct ResourceMonitor {
    host: System,
    previous_at: Option<Instant>,
    previous: HashMap<u32, Reading>,
    last_cpu: Option<f32>,
    last_power: Option<f64>,
    last_interval: Option<f64>,
}

struct Reading {
    counter: Energy,
    project: Option<PathBuf>,
    watts: Option<f64>,
}

fn interval(previous: Option<Instant>, now: Instant) -> Option<f64> {
    let elapsed = now.checked_duration_since(previous?)?;
    // New baseline on resume or after a long pause. Don't treat the time
    // outside the monitor as the current sampling window.
    (Duration::from_millis(500)..=Duration::from_secs(15))
        .contains(&elapsed)
        .then_some(elapsed.as_secs_f64())
}

fn watts(previous: Energy, now: Energy, seconds: f64) -> Option<f64> {
    if previous.started != now.started {
        return None;
    }
    Some(now.nanojoules.checked_sub(previous.nanojoules)? as f64 / 1e9 / seconds)
}

impl ResourceMonitor {
    pub(crate) fn sample<'a>(
        &mut self,
        system: &System,
        projects: &HashSet<PathBuf>,
        home: &Path,
        activity: Option<impl Iterator<Item = (&'a Path, DateTime<Utc>)>>,
    ) -> ResourceReport {
        let now = Instant::now();
        let elapsed = interval(self.previous_at, now);
        let too_soon = self
            .previous_at
            .is_some_and(|at| now.duration_since(at) < Duration::from_millis(500));
        self.host.refresh_memory();
        if !too_soon {
            self.host.refresh_cpu_usage();
            self.last_cpu = elapsed.and_then(|_| {
                let cpu = self.host.global_cpu_usage();
                (cpu.is_finite() && !self.host.cpus().is_empty()).then_some(cpu.clamp(0., 100.))
            });
        }
        let roots = ProjectRoots::new(projects, home);
        let details = activity.is_some();
        let last_session_at = roots.last_activity(activity.into_iter().flatten());
        let mut next = HashMap::new();
        let mut rows = BTreeMap::<String, Vec<ProcessUsage>>::new();
        let mut total = None;
        for (pid, process) in system.processes() {
            let pid = pid.as_u32();
            let energy = process_energy(pid);
            let project = if pid != std::process::id() {
                roots.owner(process.cwd(), process.exe())
            } else {
                None
            };
            let power = energy.and_then(|current| {
                let before = self.previous.get(&pid)?;
                let same_project = before.project.as_deref() == project;
                if too_soon {
                    return before
                        .watts
                        .filter(|_| same_project && before.counter.started == current.started);
                }
                let rate = watts(before.counter, current, elapsed?)?;
                *total.get_or_insert(0.) += rate;
                // A shell may have changed projects during the sample.
                same_project.then_some(rate)
            });
            if !too_soon && let Some(counter) = energy {
                next.insert(
                    pid,
                    Reading {
                        counter,
                        project: project.map(Path::to_owned),
                        watts: power,
                    },
                );
            }
            if details && let Some(project) = project {
                rows.entry(project.to_string_lossy().into_owned())
                    .or_default()
                    .push(ProcessUsage {
                        pid,
                        name: process.name().to_string_lossy().into_owned(),
                        rss_bytes: (process.memory() > 0).then(|| process.memory()),
                        runtime_seconds: (process.start_time() != 0).then(|| process.run_time()),
                        cpu_power_watts: power,
                        cpu_energy_joules: energy.map(|v| v.nanojoules as f64 / 1e9),
                    });
            }
        }
        // Stable ordering keeps a row under the pointer as counters change.
        for processes in rows.values_mut() {
            processes.sort_unstable_by_key(|p| p.pid);
        }
        if !too_soon {
            self.previous = next;
            self.previous_at = Some(now);
            self.last_interval = elapsed;
            self.last_power = total;
        }
        ResourceReport {
            memory_used_bytes: self.host.used_memory(),
            memory_total_bytes: self.host.total_memory(),
            uptime_seconds: System::uptime(),
            cpu_percent: self.last_cpu,
            sample_seconds: self.last_interval,
            energy_available: !self.previous.is_empty(),
            cpu_power_watts: self.last_power,
            projects: rows,
            last_session_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn energy_uses_elapsed_time_and_rejects_pid_reuse_and_counter_reset() {
        let first = Energy {
            started: 4,
            nanojoules: 1_000_000_000,
        };
        let second = Energy {
            started: 4,
            nanojoules: 7_000_000_000,
        };
        assert_eq!(watts(first, second, 3.), Some(2.));
        assert_eq!(watts(first, first, 3.), Some(0.));
        assert_eq!(watts(second, first, 3.), None);
        assert_eq!(
            watts(
                first,
                Energy {
                    started: 5,
                    ..second
                },
                3.
            ),
            None
        );
        let now = Instant::now();
        assert_eq!(interval(None, now), None);
        assert_eq!(interval(Some(now), now + Duration::from_millis(50)), None);
        assert_eq!(interval(Some(now), now + Duration::from_secs(3)), Some(3.));
        assert_eq!(interval(Some(now), now + Duration::from_secs(120)), None);
    }

    #[test]
    fn one_project_per_process_with_unambiguous_paths_only() {
        let home = std::env::temp_dir().join("monitor-home");
        let app = home.join("app");
        let child = app.join("child");
        let other = home.join("other");
        let projects = HashSet::from([app.clone(), child.clone(), other.clone(), home.clone()]);
        let roots = ProjectRoots::new(&projects, &home);
        assert_eq!(
            roots.owner(Some(&child.join("src")), None),
            Some(child.as_path())
        );
        assert_eq!(
            roots.owner(None, Some(&app.join("target/app"))),
            Some(app.as_path())
        );
        assert_eq!(
            roots.owner(Some(&app), Some(&app.join("bin/tool"))),
            Some(app.as_path())
        );
        assert_eq!(
            roots.owner(Some(&child), Some(&other.join("bin/tool"))),
            None
        );
        assert_eq!(roots.owner(Some(&home.join("apple")), None), None);
        assert_eq!(roots.owner(None, None), None);
    }
}
