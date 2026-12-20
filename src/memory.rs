//! Memory use of the browser: Sturm plus every process it started (the web engine's
//! web, network and GPU processes), so the number matches what the user would see in a task manager.

/// One row of the process table.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub parent: Option<u32>,
    pub bytes: u64,
}

/// Resident memory of `root` and all of its descendants.
pub fn tree_total(procs: &[Proc], root: u32) -> u64 {
    let mut included = vec![root];
    let mut total = 0u64;
    let mut i = 0;
    while i < included.len() {
        let pid = included[i];
        i += 1;
        for p in procs {
            if p.pid == pid {
                total += p.bytes;
            } else if p.parent == Some(pid) && !included.contains(&p.pid) {
                included.push(p.pid);
            }
        }
    }
    total
}

/// `523 MB`, `1.4 GB`, `812 KB`.
pub fn format_bytes(b: u64) -> String {
    const KB: f64 = 1024.0;
    let f = b as f64;
    if f >= KB * KB * KB {
        format!("{:.1} GB", f / (KB * KB * KB))
    } else if f >= KB * KB {
        format!("{:.0} MB", f / (KB * KB))
    } else {
        format!("{:.0} KB", f / KB)
    }
}

/// Sample the current process tree. Returns the total for this process and its children.
pub struct Sampler {
    sys: sysinfo::System,
    me: u32,
}

impl Default for Sampler {
    fn default() -> Self {
        Self::new()
    }
}

impl Sampler {
    pub fn new() -> Self {
        Self {
            sys: sysinfo::System::new(),
            me: std::process::id(),
        }
    }

    pub fn sample(&mut self) -> u64 {
        use sysinfo::ProcessesToUpdate;
        self.sys.refresh_processes(ProcessesToUpdate::All, true);
        let procs: Vec<Proc> = self
            .sys
            .processes()
            .iter()
            .map(|(pid, p)| Proc {
                pid: pid.as_u32(),
                parent: p.parent().map(|x| x.as_u32()),
                bytes: p.memory(),
            })
            .collect();
        tree_total(&procs, self.me)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(pid: u32, parent: Option<u32>, bytes: u64) -> Proc {
        Proc { pid, parent, bytes }
    }

    #[test]
    fn sums_descendants_only() {
        let procs = [
            p(1, None, 10),
            p(10, Some(1), 100),
            p(11, Some(10), 1000),
            p(12, Some(1), 5),
            p(20, Some(2), 7),
            p(2, None, 9),
        ];
        assert_eq!(tree_total(&procs, 10), 1100);
        assert_eq!(tree_total(&procs, 1), 10 + 100 + 1000 + 5);
        assert_eq!(tree_total(&procs, 99), 0);
    }

    #[test]
    fn survives_cycles() {
        let procs = [p(1, Some(2), 1), p(2, Some(1), 2)];
        assert_eq!(tree_total(&procs, 1), 3);
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(300 * 1024), "300 KB");
        assert_eq!(format_bytes(523 * 1024 * 1024), "523 MB");
        assert_eq!(format_bytes(1536 * 1024 * 1024), "1.5 GB");
    }

    #[test]
    fn this_process_has_memory() {
        assert!(Sampler::new().sample() > 0);
    }
}
