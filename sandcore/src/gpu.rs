//! Video memory as the driver reports it.
use crate::budget::Vram;
use crate::config::{Global, VramMode};
use std::path::Path;
use std::process::Command;

const MIB: u64 = 1024 * 1024;

fn number(path: &Path) -> Option<u64> {
    std::fs::read_to_string(path).ok()?.trim().parse().ok()
}

/// amdgpu's figures of the card with the most memory, in MiB: (total, used).
fn amdgpu(drm: &Path) -> Option<(u64, u64)> {
    std::fs::read_dir(drm)
        .ok()?
        .flatten()
        .filter(|e| {
            // card0, not its connectors (card0-DP-1).
            e.file_name()
                .to_str()
                .and_then(|n| n.strip_prefix("card"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .filter_map(|e| {
            let device = e.path().join("device");
            let total = number(&device.join("mem_info_vram_total"))?;
            let used = number(&device.join("mem_info_vram_used"))?;
            Some((total / MIB, used / MIB))
        })
        .max()
}

fn parse_nvidia(text: &str) -> Option<(u64, u64)> {
    text.lines()
        .filter_map(|l| {
            let (total, used) = l.split_once(',')?;
            Some((total.trim().parse().ok()?, used.trim().parse().ok()?))
        })
        .max()
}

fn nvidia() -> Option<(u64, u64)> {
    let out = Command::new("nvidia-smi")
        .args([
            "--query-gpu=memory.total,memory.used",
            "--format=csv,noheader,nounits",
        ])
        .output()
        .ok()?;
    parse_nvidia(&String::from_utf8_lossy(&out.stdout))
}

/// Dedicated memory where a driver reports it. Intel's integrated GPUs, virtual GPUs and software
/// rendering report none and use system memory, so they count as shared.
pub fn vram(global: &Global) -> Vram {
    decide(global, amdgpu(Path::new("/sys/class/drm")).or_else(nvidia))
}

fn decide(global: &Global, found: Option<(u64, u64)>) -> Vram {
    if global.vram_mode == VramMode::Shared {
        return Vram::Shared;
    }
    let used = found.map_or(0, |(_, used)| used);
    match global.vram_total_mb.or(found.map(|(total, _)| total)) {
        Some(total) => Vram::Dedicated {
            total,
            used,
            reserve: global.reserve_vram_mb,
        },
        None => Vram::Shared,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_biggest_card_and_skips_connectors() {
        let dir = tempfile::tempdir().unwrap();
        for (card, total) in [("card0", 512), ("card1", 16_384), ("card1-DP-1", 99_999)] {
            let device = dir.path().join(card).join("device");
            std::fs::create_dir_all(&device).unwrap();
            std::fs::write(
                device.join("mem_info_vram_total"),
                format!("{}\n", total * MIB),
            )
            .unwrap();
            std::fs::write(
                device.join("mem_info_vram_used"),
                format!("{}\n", 100 * MIB),
            )
            .unwrap();
        }
        assert_eq!(amdgpu(dir.path()), Some((16_384, 100)));
    }

    #[test]
    fn nvidia_output() {
        assert_eq!(
            parse_nvidia("8192, 300\n24576, 1000\n"),
            Some((24_576, 1000))
        );
        assert_eq!(parse_nvidia("No devices were found\n"), None);
    }

    #[test]
    fn configuration_wins_over_the_driver() {
        let mut g = Global::default();
        assert_eq!(decide(&g, None), Vram::Shared);
        g.vram_total_mb = Some(4096);
        assert_eq!(
            decide(&g, Some((8192, 7))),
            Vram::Dedicated {
                total: 4096,
                used: 7,
                reserve: 512
            }
        );
        g.vram_mode = VramMode::Shared;
        assert_eq!(decide(&g, Some((8192, 7))), Vram::Shared);
    }
}
