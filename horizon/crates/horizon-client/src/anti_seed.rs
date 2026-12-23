//! Leaf SMP `[anti_seed]`: the world's secret, kept in its `data` folder.
use horizon_world::worldgen::anti_seed::{self, AntiSeed};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Deserialize, Serialize)]
struct Stored {
    /// 32 bytes in hex.
    secret: String,
    /// Whether this world's End pillars and gateway order came from the
    /// secret, decided once; absent until the option is first on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    end_pillars: Option<bool>,
}

fn path(world: &Path) -> PathBuf {
    world.join("data").join("horizon_anti_seed.json")
}

fn parse_secret(hex: &str) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    if hex.len() != 64 || !hex.is_ascii() {
        return None;
    }
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

fn write(world: &Path, stored: &Stored) -> crate::Result<()> {
    let target = path(world);
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let temp = target.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(stored)?)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&temp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(temp, target)?;
    Ok(())
}

/// Whether the End has generated chunks already.
fn end_generated(world: &Path) -> bool {
    let region = crate::save::dimension_dir(world, "minecraft:the_end").join("region");
    std::fs::read_dir(region).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            e.path().extension().is_some_and(|x| x == "mca")
                && e.metadata().is_ok_and(|m| m.len() > 0)
        })
    })
}

/// The world's secrets under the server's options. Every option off and no
/// file: the default, and nothing is written. A file that cannot be read is
/// an error, as a fresh secret would quietly move later generation.
pub fn load(world: &Path) -> crate::Result<AntiSeed> {
    let mut flags = anti_seed::flags();
    let mut stored: Option<Stored> = match std::fs::read_to_string(path(world)) {
        Ok(text) => Some(serde_json::from_str(&text)?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    if stored.is_none() && !flags.any() {
        return Ok(AntiSeed::default());
    }
    let mut changed = stored.is_none();
    let stored = stored.get_or_insert_with(|| {
        let mut secret = [0u8; 32];
        getrandom::fill(&mut secret).expect("the system's random source");
        Stored {
            secret: secret.iter().map(|b| format!("{b:02x}")).collect(),
            end_pillars: None,
        }
    });
    // An End already there keeps its vanilla pillars, and the dragon fight
    // keeps rebuilding those; an End made from the secret keeps it for good.
    if flags.end_pillars && stored.end_pillars.is_none() {
        stored.end_pillars = Some(!end_generated(world));
        changed = true;
    }
    flags.end_pillars = stored.end_pillars == Some(true);
    if changed {
        write(world, stored)?;
    }
    let secret = parse_secret(&stored.secret).ok_or("data/horizon_anti_seed.json: bad secret")?;
    Ok(AntiSeed::new(secret, flags))
}

#[cfg(test)]
mod tests {
    use super::*;
    use horizon_core::biome::obfuscate_seed;
    use horizon_world::worldgen::anti_seed::AntiSeedFlags;
    use std::sync::{Mutex, MutexGuard};

    static LOCK: Mutex<()> = Mutex::new(());
    struct Flags<'a>(#[allow(dead_code)] MutexGuard<'a, ()>);
    impl Drop for Flags<'_> {
        fn drop(&mut self) {
            anti_seed::set_flags(AntiSeedFlags::OFF);
        }
    }
    fn with(flags: AntiSeedFlags) -> Flags<'static> {
        let guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        anti_seed::set_flags(flags);
        Flags(guard)
    }
    fn world(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("anti-seed-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }
    const PILLARS: AntiSeedFlags = AntiSeedFlags {
        end_pillars: true,
        ..AntiSeedFlags::OFF
    };
    const HASH: AntiSeedFlags = AntiSeedFlags {
        hashed_seed: true,
        ..AntiSeedFlags::OFF
    };

    #[test]
    fn all_off_writes_nothing() {
        let _flags = with(AntiSeedFlags::OFF);
        let dir = world("off");
        assert_eq!(load(&dir).unwrap(), AntiSeed::default());
        assert!(!path(&dir).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_secret_is_random_per_world_and_stays() {
        let _flags = with(HASH);
        let (a, b) = (world("a"), world("b"));
        let first = load(&a).unwrap();
        assert_eq!(first, load(&a).unwrap());
        assert_ne!(first, load(&b).unwrap());
        assert_ne!(first.hashed_seed(5), obfuscate_seed(5));
        let _ = std::fs::remove_dir_all(a);
        let _ = std::fs::remove_dir_all(b);
    }

    #[test]
    fn a_damaged_secret_is_an_error_not_a_new_one() {
        let _flags = with(HASH);
        let dir = world("bad");
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(path(&dir), "{").unwrap();
        assert!(load(&dir).is_err());
        assert_eq!(std::fs::read_to_string(path(&dir)).unwrap(), "{");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_end_already_generated_keeps_vanilla_pillars() {
        let guard = with(PILLARS);
        let dir = world("old-end");
        let region = crate::save::dimension_dir(&dir, "minecraft:the_end").join("region");
        std::fs::create_dir_all(&region).unwrap();
        std::fs::write(region.join("r.0.0.mca"), [0; 8192]).unwrap();
        assert_eq!(load(&dir).unwrap().pillar_seed(9), 9);
        // Removing the option or the region later changes nothing.
        std::fs::remove_file(region.join("r.0.0.mca")).unwrap();
        assert_eq!(load(&dir).unwrap().pillar_seed(9), 9);
        drop(guard);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_secret_end_stays_secret_with_the_option_off() {
        let guard = with(PILLARS);
        let dir = world("new-end");
        let secret = load(&dir).unwrap().pillar_seed(9);
        assert_ne!(secret, 9);
        anti_seed::set_flags(AntiSeedFlags::OFF);
        assert_eq!(load(&dir).unwrap().pillar_seed(9), secret);
        drop(guard);
        let _ = std::fs::remove_dir_all(dir);
    }
}
