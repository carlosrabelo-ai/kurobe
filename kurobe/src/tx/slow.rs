use crate::sensors::{Snapshot, SystemMetrics};
use crate::tx::scheduler::{SlowConfig, TxMode};

pub fn effective_rotate_s(configured: Option<u32>, mode: TxMode, slow: &SlowConfig) -> u32 {
    match configured {
        Some(value) => value,
        None => match mode {
            TxMode::Slow => slow.rotate_s,
            TxMode::Normal => 0,
        },
    }
}

pub fn hold_noncritical(
    prev: &Snapshot,
    cur: Snapshot,
    now_ms: u64,
    last_noncritical_ms: Option<u64>,
    cfg: &SlowConfig,
) -> (Snapshot, Option<u64>) {
    let due = match last_noncritical_ms {
        None => true,
        Some(last) => {
            cfg.noncritical_s <= 0.0
                || now_ms.saturating_sub(last) >= (cfg.noncritical_s * 1000.0).round() as u64
        }
    };
    if due {
        return (cur, Some(now_ms));
    }
    let Snapshot {
        captured_at_ms,
        cpu: cur_cpu,
        gpu,
        memory: cur_memory,
        disks: _,
        network: _,
        system: cur_system,
    } = cur;
    let mut cpu = cur_cpu;
    cpu.threads = prev.cpu.threads.clone();
    let memory = crate::sensors::MemoryMetrics {
        swap_total_bytes: prev.memory.swap_total_bytes,
        swap_used_bytes: prev.memory.swap_used_bytes,
        swap_pct: prev.memory.swap_pct,
        ..cur_memory
    };
    let system = SystemMetrics {
        uptime_s: prev.system.uptime_s,
        procs: prev.system.procs,
        load_avg: prev.system.load_avg,
        now_unix: cur_system.now_unix,
        proc_cpu: prev.system.proc_cpu.clone(),
        proc_mem: prev.system.proc_mem.clone(),
    };
    let merged = Snapshot {
        captured_at_ms,
        cpu,
        gpu,
        memory,
        disks: prev.disks.clone(),
        network: prev.network.clone(),
        system,
    };
    (merged, last_noncritical_ms)
}
