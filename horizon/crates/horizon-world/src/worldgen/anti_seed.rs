//! Leaf SMP `[anti_seed]`: secret seeds for what a client can read back to
//! recover the world seed (SeedCrackerX and tools like it), after Paper's
//! `feature-seeds` and Spigot's `seed-*`. Terrain, biomes and carvers keep the
//! real seed, so chunks stay continuous; only new generation reads these.
use horizon_core::biome::obfuscate_seed;
use sha2::{Digest, Sha256};
use std::sync::Mutex;

/// The options, each off by default. Off leaves that part vanilla exactly.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AntiSeedFlags {
    /// Send a per-world random value as the hashed seed.
    pub hashed_seed: bool,
    /// Per-set secret placement seeds, and a secret seed for start rolls.
    pub structures: bool,
    /// Secret stronghold rings. Separate from `structures`: eyes of ender
    /// follow the rings, so an existing world keeps this off.
    pub strongholds: bool,
    /// Secret End pillars and gateway order, for an End not generated yet.
    pub end_pillars: bool,
    /// A secret seed for each decoration feature.
    pub features: bool,
    /// Secret bedrock floor and roof patterns.
    pub bedrock: bool,
}
impl AntiSeedFlags {
    pub const OFF: Self = Self {
        hashed_seed: false,
        structures: false,
        strongholds: false,
        end_pillars: false,
        features: false,
        bedrock: false,
    };
    pub fn any(self) -> bool {
        self != Self::OFF
    }
}

static FLAGS: Mutex<AntiSeedFlags> = Mutex::new(AntiSeedFlags::OFF);
/// The server's `[anti_seed]` options, set once before the world opens.
pub fn set_flags(flags: AntiSeedFlags) {
    *FLAGS.lock().unwrap() = flags;
}
pub fn flags() -> AntiSeedFlags {
    *FLAGS.lock().unwrap()
}

/// A world's secret with the options in force. `Default` is every option off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AntiSeed {
    secret: [u8; 32],
    flags: AntiSeedFlags,
}
impl AntiSeed {
    pub fn new(secret: [u8; 32], flags: AntiSeedFlags) -> Self {
        Self { secret, flags }
    }
    fn derive(&self, label: &str) -> i64 {
        let digest = Sha256::new()
            .chain_update(self.secret)
            .chain_update(label.as_bytes())
            .finalize();
        i64::from_le_bytes(digest[..8].try_into().expect("eight bytes"))
    }
    /// The hashed seed for login and respawn packets, never the real hash.
    pub fn hashed_seed(&self, seed: i64) -> i64 {
        let real = obfuscate_seed(seed);
        if !self.flags.hashed_seed {
            return real;
        }
        match self.derive("hashed_seed") {
            fake if fake == real => fake.wrapping_add(1),
            fake => fake,
        }
    }
    /// The seed structure starts roll with and placement builds on.
    pub fn structure_seed(&self, seed: i64) -> i64 {
        if self.flags.structures {
            self.derive("structures")
        } else {
            seed
        }
    }
    /// Added to [`Self::structure_seed`] for one structure set's placement,
    /// so that cracking one set says nothing of the others. All 48 bits of
    /// the legacy random's state are secret, wider than Spigot's 32-bit salts.
    pub fn set_shift(&self, set: &str) -> i64 {
        if self.flags.structures {
            self.derive(&format!("structure_set:{set}"))
        } else {
            0
        }
    }
    /// The seed of the concentric ring positions.
    pub fn ring_seed(&self, seed: i64) -> i64 {
        if self.flags.strongholds {
            self.derive("strongholds")
        } else {
            seed
        }
    }
    /// The seed of the End pillars and the gateway order.
    pub fn pillar_seed(&self, seed: i64) -> i64 {
        if self.flags.end_pillars {
            self.derive("end_pillars")
        } else {
            seed
        }
    }
    /// The seed `decorate` sees, and that features read as the world seed.
    pub fn feature_seed(&self, seed: i64) -> i64 {
        if self.flags.features {
            self.derive("features")
        } else {
            seed
        }
    }
    /// The root of the per-feature seeds; `None` seeds features as vanilla.
    pub fn feature_root(&self) -> Option<i64> {
        self.flags.features.then(|| self.derive("feature_root"))
    }
    /// The seed of the bedrock pattern, when it has its own.
    pub fn bedrock_seed(&self) -> Option<i64> {
        self.flags.bedrock.then(|| self.derive("bedrock"))
    }
}

/// The world seed feature `index` of `step` seeds its decoration from, so
/// that cracking one feature says nothing of the others (Paper's
/// `feature-seeds`). SplitMix64's finaliser of the secret root.
pub fn feature_world_seed(root: i64, step: i32, index: i32) -> i64 {
    let id = (i64::from(step) << 32) | i64::from(index as u32);
    let mut z = root.wrapping_add(id.wrapping_mul(0x9E37_79B9_7F4A_7C15_u64 as i64)) as u64;
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as i64
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECRET: [u8; 32] = [7; 32];
    const ALL: AntiSeedFlags = AntiSeedFlags {
        hashed_seed: true,
        structures: true,
        strongholds: true,
        end_pillars: true,
        features: true,
        bedrock: true,
    };

    #[test]
    fn off_passes_the_real_seed_through() {
        let anti = AntiSeed::new(SECRET, AntiSeedFlags::OFF);
        for seed in [0, 1234, -77, i64::MIN] {
            assert_eq!(anti.hashed_seed(seed), obfuscate_seed(seed));
            assert_eq!(anti.structure_seed(seed), seed);
            assert_eq!(anti.ring_seed(seed), seed);
            assert_eq!(anti.pillar_seed(seed), seed);
            assert_eq!(anti.feature_seed(seed), seed);
        }
        assert_eq!(anti.set_shift("minecraft:villages"), 0);
        assert_eq!(anti.feature_root(), None);
        assert_eq!(anti.bedrock_seed(), None);
    }

    #[test]
    fn the_hashed_seed_sent_is_not_the_real_one() {
        let anti = AntiSeed::new(SECRET, ALL);
        for seed in [0, 1234, -77, i64::MIN] {
            assert_ne!(anti.hashed_seed(seed), obfuscate_seed(seed));
            assert_eq!(anti.hashed_seed(seed), anti.hashed_seed(seed));
        }
    }

    #[test]
    fn each_use_has_its_own_secret() {
        let anti = AntiSeed::new(SECRET, ALL);
        let other = AntiSeed::new([8; 32], ALL);
        let seeds = [
            anti.structure_seed(1),
            anti.ring_seed(1),
            anti.pillar_seed(1),
            anti.feature_seed(1),
            anti.feature_root().unwrap(),
            anti.bedrock_seed().unwrap(),
            anti.set_shift("minecraft:villages"),
            anti.set_shift("minecraft:shipwrecks"),
        ];
        for (i, a) in seeds.iter().enumerate() {
            assert!(seeds[i + 1..].iter().all(|b| a != b));
        }
        assert_ne!(anti.structure_seed(1), other.structure_seed(1));
    }

    #[test]
    fn features_of_a_chunk_have_unrelated_seeds() {
        let root = 99;
        let a = feature_world_seed(root, 3, 4);
        assert_eq!(a, feature_world_seed(root, 3, 4));
        assert_ne!(a, feature_world_seed(root, 3, 5));
        assert_ne!(a, feature_world_seed(root, 4, 4));
        assert_ne!(a, feature_world_seed(root + 1, 3, 4));
    }
}
