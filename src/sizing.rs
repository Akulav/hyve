//! Sizing servers to the computer: how much heap a new server gets by default, and a warning when the
//! servers' heaps together ask for more memory than the machine has.
//!
//! It also tunes the garbage collector to the machine (`tuned_jvm_flags`): a game server allocates
//! constantly, and the JVM's defaults trade pause times for throughput, which players feel as stutter.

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

/// RAM in MB the servers can use: the machine's, or the service's / container's memory limit when that
/// is lower (from the telemetry sampler, or measured now before its first sample).
pub fn total_ram_mb(state: &Shared) -> u64 {
    let mut machine = state.host.read().ram_total_mb;
    if machine == 0 {
        let mut sys = sysinfo::System::new();
        sys.refresh_memory();
        machine = sys.total_memory() / (1024 * 1024);
    }
    crate::memory::usable_ram_mb(machine)
}

/// Whether a server's heap can be committed up front (`-Xms` = `-Xmx` + AlwaysPreTouch): the heap plus
/// the JVM's own memory beside it (about an eighth of the heap + 512 MB: code, threads, GC tables) must
/// fit in the RAM left after the OS reserve and the other running servers. Otherwise the heap grows
/// as needed, so a tight machine or container doesn't start swapping.
pub fn heap_fits(total_mb: u64, committed_mb: u64, heap_mb: u64) -> bool {
    total_mb > 0 && committed_mb + heap_mb + heap_mb / 8 + 512 <= total_mb.saturating_sub(os_reserve_mb(total_mb))
}

/// Java uses memory beside the heap: class metadata, compiled code, threads, the collector's tables and
/// network buffers - easily 15-20 % more, so an "8 GB" server used to take 9-10 GB. With tuning on,
/// "Max RAM" is the whole server's budget: this much of it is kept for Java itself (an eighth, between
/// 512 MB and 1.5 GB) and the heap gets the rest.
pub fn java_overhead_mb(budget_mb: u32) -> u32 {
    (budget_mb / 8).clamp(512, 1536)
}

/// (heap, cap for direct / network buffers) in MB for a server whose whole budget is `budget_mb`.
/// Without a cap, Java lets direct buffers grow as large as the heap.
pub fn heap_in_budget(budget_mb: u32) -> (u32, u32) {
    let overhead = java_overhead_mb(budget_mb);
    let heap = budget_mb.saturating_sub(overhead).max(budget_mb / 2).max(256);
    (heap, (overhead / 2).max(256))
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

// ---------------------------------------------------------------------------------------------
// Garbage collector tuning
// ---------------------------------------------------------------------------------------------

/// Which collector Hyve picks for a server, and why (shown under the setting).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Collector {
    /// G1 with short, frequent young collections and an early, gentle old-generation cycle: the
    /// well-known server tuning that turns long pauses into short ones. Best when CPU time is scarce.
    G1,
    /// Generational ZGC: pauses below a millisecond, paid for with background GC threads. Only on
    /// machines with cores to spare (Java 21+).
    Zgc,
}

impl Collector {
    pub fn describe(self) -> &'static str {
        match self {
            Collector::G1 => "G1, tuned for short pauses (suits fewer cores)",
            Collector::Zgc => "generational ZGC (sub-millisecond pauses, uses spare cores)",
        }
    }
}

/// The collector for a server: ZGC needs Java 21+, 8+ cores and a heap of 6 GB or more to beat a tuned
/// G1; Hytale stays on G1 so its shipped AOT cache (made with the default collector) keeps working.
pub fn collector(game: Game, cores: usize, heap_mb: u32, java_major: u32) -> Collector {
    if game == Game::Minecraft && java_major >= 21 && cores >= 8 && heap_mb >= 6144 { Collector::Zgc } else { Collector::G1 }
}

/// The name a JVM option sets (`-XX:+UseG1GC` → `UseG1GC`, `-XX:G1NewSizePercent=30` → `G1NewSizePercent`),
/// so the user's own options replace Hyve's instead of fighting them.
fn option_key(arg: &str) -> &str {
    let a = arg.strip_prefix("-XX:").map(|a| a.trim_start_matches(['+', '-'])).unwrap_or(arg);
    a.split('=').next().unwrap_or(a)
}

/// JVM options for a server on this machine. `user` are the server's own extra JVM arguments: any
/// option there wins, and naming a collector (`-XX:+UseXxxGC`) turns Hyve's collector tuning off.
/// The heap itself (`-Xms` = `-Xmx`, so it never resizes mid-game) is set by the launch code.
pub fn tuned_jvm_flags(game: Game, cores: usize, heap_mb: u32, java_major: u32, user: &[String]) -> Vec<String> {
    let user_keys: Vec<&str> = user.iter().map(|a| option_key(a)).collect();
    let own_gc = user_keys.iter().any(|k| k.starts_with("Use") && k.ends_with("GC"));
    let mut f: Vec<String> = Vec::new();
    if !own_gc {
        match collector(game, cores, heap_mb, java_major) {
            Collector::Zgc => {
                f.push("-XX:+UseZGC".into());
                if java_major < 23 {
                    f.push("-XX:+ZGenerational".into()); // the default from Java 23 on
                }
            }
            Collector::G1 => {
                let big = heap_mb >= 12 * 1024;
                f.extend(
                    [
                        "-XX:+UseG1GC",
                        "-XX:+ParallelRefProcEnabled",
                        "-XX:MaxGCPauseMillis=200",
                        "-XX:+UnlockExperimentalVMOptions",
                        if big { "-XX:G1NewSizePercent=40" } else { "-XX:G1NewSizePercent=30" },
                        if big { "-XX:G1MaxNewSizePercent=50" } else { "-XX:G1MaxNewSizePercent=40" },
                        if big { "-XX:G1HeapRegionSize=16M" } else { "-XX:G1HeapRegionSize=8M" },
                        if big { "-XX:G1ReservePercent=15" } else { "-XX:G1ReservePercent=20" },
                        "-XX:G1HeapWastePercent=5",
                        "-XX:G1MixedGCCountTarget=4",
                        if big { "-XX:InitiatingHeapOccupancyPercent=20" } else { "-XX:InitiatingHeapOccupancyPercent=15" },
                        "-XX:G1MixedGCLiveThresholdPercent=90",
                        "-XX:G1RSetUpdatingPauseTimePercent=5",
                        "-XX:SurvivorRatio=32",
                        "-XX:MaxTenuringThreshold=1",
                    ]
                    .map(String::from),
                );
                // the JVM already sizes GC threads from the cores; on 1-2 cores keep the background
                // marking to one thread so it never takes the game's only other core
                if cores <= 2 {
                    f.push("-XX:ConcGCThreads=1".into());
                }
            }
        }
        // the whole heap is committed and touched at start, so the game never waits for the OS to hand over
        // memory mid-session (`-Xms` equals `-Xmx` with tuning on)
        f.push("-XX:+AlwaysPreTouch".into());
    }
    // mods / plugins calling System.gc() would cause full pauses; the per-JVM stats file in /tmp causes
    // stalls on busy disks (it's only for jstat-style tools)
    f.push("-XX:+DisableExplicitGC".into());
    f.push("-XX:+PerfDisableSharedMem".into());
    f.retain(|a| !user_keys.contains(&option_key(a)));
    f
}

/// The CPU cores this machine has (logical).
pub fn cores() -> usize {
    std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_java_inside_its_budget() {
        assert_eq!(heap_in_budget(8192), (7168, 512));
        assert_eq!(heap_in_budget(4096), (3584, 256));
        assert_eq!(heap_in_budget(16384), (14848, 768));
        assert_eq!(heap_in_budget(1024), (512, 256));
    }

    #[test]
    fn commits_the_heap_only_when_it_fits() {
        // 16 GB container: 12 GB used to be committed up front and pushed it into swap
        assert!(!heap_fits(16 * 1024, 0, 12 * 1024));
        assert!(heap_fits(16 * 1024, 0, 8 * 1024));
        assert!(heap_fits(32 * 1024, 0, 12 * 1024));
        assert!(!heap_fits(32 * 1024, 12 * 1024, 12 * 1024));
        assert!(!heap_fits(0, 0, 4096));
    }

    #[test]
    fn picks_the_collector_for_the_machine() {
        // weak CPU: tuned G1, one background GC thread on 2 cores
        let weak = tuned_jvm_flags(Game::Minecraft, 2, 4096, 21, &[]);
        assert!(weak.contains(&"-XX:+UseG1GC".to_string()) && weak.contains(&"-XX:ConcGCThreads=1".to_string()));
        assert!(weak.contains(&"-XX:G1HeapRegionSize=8M".to_string()));
        // strong CPU, big heap, modern Java: ZGC (generational flag only before Java 23)
        assert_eq!(collector(Game::Minecraft, 16, 8192, 21), Collector::Zgc);
        assert!(tuned_jvm_flags(Game::Minecraft, 16, 8192, 21, &[]).contains(&"-XX:+ZGenerational".to_string()));
        assert!(!tuned_jvm_flags(Game::Minecraft, 16, 8192, 25, &[]).contains(&"-XX:+ZGenerational".to_string()));
        // old Java or Hytale (AOT cache): G1
        assert_eq!(collector(Game::Minecraft, 16, 8192, 17), Collector::G1);
        assert_eq!(collector(Game::Hytale, 32, 16384, 25), Collector::G1);
        assert!(tuned_jvm_flags(Game::Hytale, 4, 16384, 25, &[]).contains(&"-XX:G1HeapRegionSize=16M".to_string()));
    }

    #[test]
    fn the_users_own_options_win() {
        let user = vec!["-XX:+UseShenandoahGC".to_string(), "-XX:-DisableExplicitGC".to_string()];
        let f = tuned_jvm_flags(Game::Minecraft, 4, 4096, 21, &user);
        assert!(!f.iter().any(|a| a.contains("G1") || a.contains("ZGC") || a.contains("AlwaysPreTouch") || a.contains("DisableExplicitGC")), "{f:?}");
        assert!(f.contains(&"-XX:+PerfDisableSharedMem".to_string()));
        let f = tuned_jvm_flags(Game::Minecraft, 4, 4096, 21, &["-XX:MaxGCPauseMillis=50".to_string()]);
        assert!(f.contains(&"-XX:+UseG1GC".to_string()) && !f.iter().any(|a| a.starts_with("-XX:MaxGCPauseMillis")));
    }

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
