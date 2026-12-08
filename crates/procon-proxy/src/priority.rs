//! Process priority and CPU affinity management for real-time performance
//!
//! Real-time scheduling goes through `pthread_setschedparam`, never
//! `sched_setscheduler`: musl, which the Pi's static binary is built with,
//! makes the latter a stub that always fails with `ENOSYS` (POSIX means it
//! for a whole process, Linux applies it to one thread). From the switch to
//! musl on 2026-09-25 until this was found, the proxy ran without it.

/// `SCHED_FIFO` priority of the proxy's threads (1–99)
#[cfg(target_os = "linux")]
const REALTIME_PRIORITY: i32 = 50;

/// Set high priority and optionally CPU affinity for the current thread;
/// threads it starts afterwards inherit both
pub fn set_high_priority(enable_cpu_affinity: bool) {
    #[cfg(target_os = "linux")]
    {
        use libc::{
            CPU_SET, CPU_ZERO, PRIO_PROCESS, SCHED_FIFO, cpu_set_t, getpid, pthread_self,
            pthread_setaffinity_np, pthread_setschedparam, sched_setaffinity, setpriority,
        };
        use std::mem;

        unsafe {
            // Optionally set CPU affinity to a random core
            if enable_cpu_affinity {
                let num_cpus = num_cpus::get();

                // Randomly pick a CPU core
                use std::time::{SystemTime, UNIX_EPOCH};
                let seed = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos() as u64;
                let target_cpu = (seed % num_cpus as u64) as usize;

                let mut cpuset: cpu_set_t = mem::zeroed();
                CPU_ZERO(&mut cpuset);
                CPU_SET(target_cpu, &mut cpuset);

                // Try pthread_setaffinity_np first (thread-specific)
                let result =
                    pthread_setaffinity_np(pthread_self(), mem::size_of::<cpu_set_t>(), &cpuset);
                if result == 0 {
                    log::info!("Set CPU affinity to randomly selected core {}", target_cpu);
                } else {
                    // Fallback to sched_setaffinity (process-wide)
                    let result = sched_setaffinity(0, mem::size_of::<cpu_set_t>(), &cpuset);
                    if result == 0 {
                        log::info!(
                            "Set CPU affinity to randomly selected core {} (process-wide)",
                            target_cpu
                        );
                    } else {
                        log::warn!("Failed to set CPU affinity");
                    }
                }
            } else {
                log::debug!("CPU affinity disabled - letting OS handle CPU scheduling");
            }

            // Set high process priority (nice value)
            let result = setpriority(PRIO_PROCESS, getpid() as u32, -10);
            if result == 0 {
                log::info!("Set high process priority (nice -10)");
            } else {
                log::warn!("Failed to set high process priority");
            }

            // Real-time scheduling (requires root); see the module docs.
            // musl's sched_param has extra fields; start from zero on both libcs
            let mut param: libc::sched_param = core::mem::zeroed();
            param.sched_priority = REALTIME_PRIORITY;
            match pthread_setschedparam(pthread_self(), SCHED_FIFO, &param) {
                0 => log::info!(
                    "Set real-time scheduling (SCHED_FIFO, priority {REALTIME_PRIORITY})"
                ),
                // An error number, not -1 with errno
                error => log::warn!(
                    "Could not set real-time scheduling (SCHED_FIFO needs root): {}",
                    std::io::Error::from_raw_os_error(error)
                ),
            }
        }
    }

    #[cfg(not(target_os = "linux"))]
    {
        log::warn!("Priority setting is only supported on Linux");
        let _ = enable_cpu_affinity; // Suppress unused parameter warning
    }
}
