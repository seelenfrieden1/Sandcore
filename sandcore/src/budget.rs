//! Whether one more instance fits, and the sentence that says why not.
use crate::Result;

/// The machine's memory in MiB.
#[derive(Clone, Copy, Debug)]
pub struct Ram {
    pub total: u64,
    pub available: u64,
    pub reserve: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vram {
    Dedicated {
        total: u64,
        used: u64,
        reserve: u64,
    },
    /// The GPU takes its memory from RAM.
    Shared,
}

/// One running instance: what it may use and what it uses now.
#[derive(Clone, Copy, Debug, Default)]
pub struct Load {
    pub ram_limit: u64,
    pub ram_used: u64,
    pub vram: u64,
}

pub fn check(ram: Ram, vram: Vram, running: &[Load], new: Load) -> Result<()> {
    let shared = vram == Vram::Shared;
    let need = |l: &Load| l.ram_limit + if shared { l.vram } else { 0 };
    let promised: u64 = running.iter().map(need).sum();
    let budget = ram.total.saturating_sub(ram.reserve);
    let wanted = need(&new);
    if promised + wanted > budget {
        return Err(format!(
            "memory budget exceeded: it needs {wanted} MiB, running instances may use {promised} of \
             {budget} MiB ({} MiB RAM less {} MiB reserved{})",
            ram.total,
            ram.reserve,
            if shared { "; this GPU shares system memory" } else { "" }
        ));
    }
    // Running instances may still grow to their limits, so that part of the free memory is taken.
    let growth: u64 = running
        .iter()
        .map(|l| l.ram_limit.saturating_sub(l.ram_used))
        .sum();
    let free = ram.available.saturating_sub(growth);
    if new.ram_limit > free {
        return Err(format!(
            "not enough free memory: it may use {} MiB, but {} MiB are available and running \
             instances may still grow by {growth} MiB",
            new.ram_limit, ram.available
        ));
    }
    if let Vram::Dedicated {
        total,
        used,
        reserve,
    } = vram
    {
        let promised: u64 = running.iter().map(|l| l.vram).sum();
        let budget = total.saturating_sub(reserve);
        if new.vram > 0 && promised + new.vram > budget {
            return Err(format!(
                "VRAM budget exceeded: it needs {} MiB, running clients hold {promised} of {budget} \
                 MiB ({total} MiB less {reserve} MiB reserved)",
                new.vram
            ));
        }
        let free = total.saturating_sub(used);
        if new.vram > free {
            return Err(format!(
                "not enough free VRAM: it needs {} MiB, but only {free} of {total} MiB are free",
                new.vram
            ));
        }
    }
    Ok(())
}

/// Reads `MemTotal` and `MemAvailable` from `/proc/meminfo`, in MiB.
pub fn parse_meminfo(text: &str) -> Result<(u64, u64)> {
    let field = |name: &str| {
        text.lines()
            .find_map(|l| l.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|v| v.split_whitespace().next()?.parse::<u64>().ok())
            .map(|kib| kib / 1024)
            .ok_or_else(|| format!("/proc/meminfo has no {name}"))
    };
    Ok((field("MemTotal")?, field("MemAvailable")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RAM: Ram = Ram {
        total: 16_000,
        available: 14_000,
        reserve: 2_000,
    };
    const GPU: Vram = Vram::Dedicated {
        total: 8_000,
        used: 500,
        reserve: 500,
    };
    fn load(ram_limit: u64, ram_used: u64, vram: u64) -> Load {
        Load {
            ram_limit,
            ram_used,
            vram,
        }
    }

    #[test]
    fn fits_up_to_the_exact_budget() {
        let running = [load(4_000, 4_000, 1_000); 2];
        assert!(check(RAM, GPU, &running, load(6_000, 0, 1_000)).is_ok());
        let e = check(RAM, GPU, &running, load(6_001, 0, 1_000)).unwrap_err();
        assert!(
            e.contains("memory budget exceeded") && e.contains("6001"),
            "{e}"
        );
    }

    #[test]
    fn counts_growth_of_running_instances() {
        let ram = Ram {
            available: 5_000,
            ..RAM
        };
        let e = check(ram, GPU, &[load(4_000, 1_000, 0)], load(2_500, 0, 0)).unwrap_err();
        assert!(e.contains("grow by 3000"), "{e}");
    }

    #[test]
    fn vram_budget_and_free_vram() {
        let e = check(RAM, GPU, &[load(1, 1, 7_000)], load(1_000, 0, 1_000)).unwrap_err();
        assert!(e.contains("VRAM budget exceeded"), "{e}");
        let busy = Vram::Dedicated {
            total: 8_000,
            used: 7_800,
            reserve: 500,
        };
        let e = check(RAM, busy, &[], load(1_000, 0, 1_000)).unwrap_err();
        assert!(e.contains("not enough free VRAM"), "{e}");
        // A server needs none, however full the card is.
        assert!(check(RAM, busy, &[load(1, 1, 7_800)], load(1_000, 0, 0)).is_ok());
    }

    #[test]
    fn shared_gpu_counts_against_ram() {
        assert!(check(RAM, Vram::Shared, &[], load(13_000, 0, 1_000)).is_ok());
        let e = check(RAM, Vram::Shared, &[], load(13_000, 0, 1_001)).unwrap_err();
        assert!(e.contains("shares system memory"), "{e}");
    }

    #[test]
    fn meminfo() {
        let text = "MemTotal:       2048000 kB\nMemFree: 1 kB\nMemAvailable:   1024000 kB\n";
        assert_eq!(parse_meminfo(text).unwrap(), (2000, 1000));
        assert!(parse_meminfo("").is_err());
    }
}
