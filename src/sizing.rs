//! Sizing servers to the computer: how much heap a new server gets by default, and a warning when the
//! servers' heaps together ask for more memory than the machine has.
//!
//! The JVM already sizes its own thread pools (GC, JIT, common pool) from the cores it sees, so Hyve
//! doesn't override thread counts; it only picks the heap, which the JVM can't guess for a server.

use crate::state::{Game, Shared};

/// The heap sizes the create forms offer (MB).
pub const HEAP_CHOICES: [u32; 7] = [2048, 3072, 4096, 6144, 8192, 12288, 16384];

/// Memory left for the operating system and everything else: a quarter of the RAM, at least 2 GB.
pub fn os_reserve_mb(total_mb: u64) -> u64 {
    (total_mb / 4).max(2048)
}

/// Default max heap for a new server on a machine with `total_mb` of RAM, where other servers already
/// claim `committed_mb` of heap.
///
/// * Hytale's manual asks for at least 4 GB; more helps with many players and big view distances.
/// * Minecraft runs fine on 3-4 GB for a handful of players; modded packs want more (user's call).
///
/// It takes half of what's left after the OS reserve and the other servers, then the nearest offered
/// size at or below that, between the game's floor and cap. A tight machine still gets the floor (the
/// server wouldn't start well with less; the form shows a warning instead).
pub fn recommended_heap_mb(game: Game, total_mb: u64, committed_mb: u64) -> u32 {
    let (floor, cap) = match game {
        Game::Hytale => (4096u32, 8192u32),
        Game::Minecraft => (2048u32, 6144u32),
    };
    if total_mb == 0 {
        return floor.max(4096).min(cap); // unknown machine: the old default
    }
    let budget = total_mb.saturating_sub(os_reserve_mb(total_mb)).saturating_sub(committed_mb);
    let want = (budget / 2).min(cap as u64) as u32;
    HEAP_CHOICES.iter().copied().filter(|&m| m <= want && m >= floor).max().unwrap_or(floor)
}

/// Total RAM in MB (from the telemetry sampler, or measured now before its first sample).
pub fn total_ram_mb(state: &Shared) -> u64 {
    let sampled = state.host.read().ram_total_mb;
    if sampled > 0 {
        return sampled;
    }
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.total_memory() / (1024 * 1024)
}

/// Max heap of the servers that are running now, other than `except`.
pub fn committed_heap_mb(state: &Shared, except: Option<&str>) -> u64 {
    let running: Vec<String> = state.runtimes.read().iter().filter(|(_, r)| r.status.is_active()).map(|(id, _)| id.clone()).collect();
    state.instances.read().iter().filter(|i| running.contains(&i.id) && Some(i.id.as_str()) != except).map(|i| i.max_memory_mb as u64).sum()
}

/// A sentence for the server's log when starting it would make the servers' heaps exceed the RAM left
/// after the OS reserve (the machine would start swapping, and every server slows down).
pub fn overcommit_warning(total_mb: u64, committed_mb: u64, this_mb: u64) -> Option<String> {
    if total_mb == 0 {
        return None;
    }
    let usable = total_mb.saturating_sub(os_reserve_mb(total_mb) / 2);
    let wanted = committed_mb + this_mb;
    (wanted > usable).then(|| {
        format!(
            "Memory warning: the running servers may use up to {:.1} GB of heap, but this computer has {:.1} GB of RAM. \
             If it starts swapping, lower \"Max RAM\" in the server's settings.",
            wanted as f64 / 1024.0,
            total_mb as f64 / 1024.0
        )
    })
}

/// "This computer has 32 GB of RAM; about 22 GB can go to servers." for the create forms.
pub fn ram_hint(total_mb: u64, committed_mb: u64) -> String {
    if total_mb == 0 {
        return String::new();
    }
    let spare = total_mb.saturating_sub(os_reserve_mb(total_mb)).saturating_sub(committed_mb);
    format!("This computer has {:.0} GB of RAM; about {:.0} GB can go to servers.", total_mb as f64 / 1024.0, spare as f64 / 1024.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn heap_follows_the_machine() {
        // 8 GB laptop: 2 GB reserved, half of the remaining 6 GB -> 3 GB Minecraft, Hytale stays at its 4 GB floor
        assert_eq!(recommended_heap_mb(Game::Minecraft, 8192, 0), 3072);
        assert_eq!(recommended_heap_mb(Game::Hytale, 8192, 0), 4096);
        // 32 GB desktop: 8 GB reserved, half of 24 -> 12, capped
        assert_eq!(recommended_heap_mb(Game::Minecraft, 32768, 0), 6144);
        assert_eq!(recommended_heap_mb(Game::Hytale, 32768, 0), 8192);
        // 16 GB with a 6 GB server running: (16-4-6)/2 = 3 GB
        assert_eq!(recommended_heap_mb(Game::Minecraft, 16384, 6144), 3072);
        // tiny or unknown machines get the floor / the old default
        assert_eq!(recommended_heap_mb(Game::Minecraft, 2048, 0), 2048);
        assert_eq!(recommended_heap_mb(Game::Hytale, 0, 0), 4096);
        assert!(HEAP_CHOICES.contains(&recommended_heap_mb(Game::Minecraft, 65536, 0)));
    }

    #[test]
    fn warns_only_when_heaps_exceed_the_ram() {
        assert!(overcommit_warning(16384, 4096, 4096).is_none());
        assert!(overcommit_warning(16384, 8192, 8192).is_some());
        assert!(overcommit_warning(0, 99999, 99999).is_none());
        assert!(ram_hint(32768, 0).contains("32 GB"));
    }
}
