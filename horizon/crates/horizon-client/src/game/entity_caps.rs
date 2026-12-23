//! Leaf L24: per-chunk caps on non-player entities, against lag machines (a
//! mob farm with no kill chamber, a redstone item stream, a wall of armor
//! stands). Vanilla has none; a chunk with thousands of entities stalls the
//! tick and every viewer's connection.
//!
//! Every [`SWEEP_TICKS`] ticks each kind is grouped by chunk and what is
//! past the cap goes, newest first (the Vec order is spawn order).
use super::Game;

/// Ticks between sweeps (one second).
const SWEEP_TICKS: u32 = 20;
/// Mobs in one chunk (vanilla farms stay under ~100). The default of `[leaf] mob_cap_per_chunk`.
pub const MOBS_PER_CHUNK: usize = 200;
/// Mobs with `PersistenceRequired` in one chunk, counted apart from the rest. Such mobs never
/// despawn and are placed on purpose (a name tag, a schematic or `/summon`): an Orbital Skybender
/// keeps 256 breezes in a single chunk. Farms make mobs that are not persistent, so the lag cap
/// above still holds. The default of `[leaf] persistent_mob_cap_per_chunk`.
pub const PERSISTENT_MOBS_PER_CHUNK: usize = 512;
/// Dropped item entities in one chunk. The default of `[leaf] item_cap_per_chunk`.
pub const ITEMS_PER_CHUNK: usize = 200;
/// Armor stands in one chunk.
pub const ARMOR_STANDS_PER_CHUNK: usize = 64;
/// Item frames in one chunk (a 16x16 wall of frames is 256 in four chunks).
pub const ITEM_FRAMES_PER_CHUNK: usize = 128;

/// The chunk a position is in; a non-finite one counts as chunk (0, 0), so it
/// is capped with the rest rather than skipped.
pub fn chunk_of(x: f64, z: f64) -> (i32, i32) {
    let cell = |v: f64| if v.is_finite() { (v.clamp(-3.0e7, 3.0e7).floor() as i64 >> 4) as i32 } else { 0 };
    (cell(x), cell(z))
}

/// The indices, in iteration order, of the entities past `cap` in their
/// chunk: the first `cap` of every chunk stay.
pub fn excess(chunks: impl IntoIterator<Item = (i32, i32)>, cap: usize) -> Vec<usize> {
    let mut seen: std::collections::HashMap<(i32, i32), usize> = Default::default();
    let mut out = Vec::new();
    for (i, chunk) in chunks.into_iter().enumerate() {
        let n = seen.entry(chunk).or_default();
        *n += 1;
        if *n > cap {
            out.push(i);
        }
    }
    out
}

/// [`excess`] with two classes per chunk: entries flagged `true` are counted apart and kept up to
/// `persistent_cap`, the rest up to `cap`.
pub fn excess_split(
    chunks: impl IntoIterator<Item = ((i32, i32), bool)>,
    cap: usize,
    persistent_cap: usize,
) -> Vec<usize> {
    let mut seen: std::collections::HashMap<((i32, i32), bool), usize> = Default::default();
    let mut out = Vec::new();
    for (i, key) in chunks.into_iter().enumerate() {
        let n = seen.entry(key).or_default();
        *n += 1;
        if *n > if key.1 { persistent_cap } else { cap } {
            out.push(i);
        }
    }
    out
}

/// `retain` for the entries at `drop` (ascending indices).
fn drop_at<T>(v: &mut Vec<T>, drop: &[usize]) {
    let mut at = drop.iter().copied().peekable();
    let mut i = 0;
    v.retain(|_| {
        let gone = at.peek() == Some(&i);
        if gone {
            at.next();
        }
        i += 1;
        !gone
    });
}

impl Game<'_> {
    /// Enforce the caps, once a second.
    pub(super) fn enforce_entity_caps(&mut self) {
        static TICKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if !TICKS
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
            .is_multiple_of(SWEEP_TICKS)
        {
            return;
        }
        let caps = horizon_world::leaf_rules::entity_caps();
        let mobs = excess_split(
            self.mobs
                .iter()
                .map(|m| (chunk_of(m.position.x, m.position.z), m.persistent)),
            caps.mobs,
            caps.persistent_mobs,
        );
        let items = excess(
            self.dropped.iter().map(|e| chunk_of(e.position.x, e.position.z)),
            caps.items,
        );
        let stands = excess(
            self.armor_stands
                .iter()
                .map(|a| chunk_of(a.position.x, a.position.z)),
            ARMOR_STANDS_PER_CHUNK,
        );
        let frames = excess(
            self.item_frames
                .iter()
                .map(|f| (f.pos[0] >> 4, f.pos[2] >> 4)),
            ITEM_FRAMES_PER_CHUNK,
        );
        if mobs.is_empty() && items.is_empty() && stands.is_empty() && frames.is_empty() {
            return;
        }
        log::warn!(
            "[entity-cap] removed {} mobs, {} items, {} armor stands, {} item frames past the per-chunk caps",
            mobs.len(),
            items.len(),
            stands.len(),
            frames.len()
        );
        drop_at(&mut self.mobs, &mobs);
        drop_at(&mut self.dropped, &items);
        drop_at(&mut self.armor_stands, &stands);
        drop_at(&mut self.item_frames, &frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chunks_floor_and_survive_garbage() {
        assert_eq!(chunk_of(0.0, 15.9), (0, 0));
        assert_eq!(chunk_of(-0.1, 16.0), (-1, 1));
        assert_eq!(chunk_of(f64::NAN, f64::INFINITY), (0, 0));
        assert_eq!(chunk_of(1.0e300, -1.0e300), chunk_of(3.0e7, -3.0e7));
    }

    #[test]
    fn the_first_of_each_chunk_stay() {
        let at = |n: usize, c: (i32, i32)| std::iter::repeat_n(c, n);
        let all: Vec<_> = at(250, (0, 0)).chain(at(10, (1, 0))).collect();
        let out = excess(all, 200);
        assert_eq!(out.len(), 50);
        assert_eq!(out[0], 200);
        assert_eq!(*out.last().unwrap(), 249);
        // Another chunk is not charged for them.
        assert!(excess(at(200, (3, 3)), 200).is_empty());
    }

    #[test]
    fn interleaved_chunks_count_apart() {
        let all = (0..12).map(|i| (i % 2, 0));
        assert_eq!(excess(all, 3), vec![6, 7, 8, 9, 10, 11]);
    }

    #[test]
    fn dropping_keeps_the_rest_in_order() {
        let mut v: Vec<u32> = (0..10).collect();
        drop_at(&mut v, &[0, 3, 4, 9]);
        assert_eq!(v, [1, 2, 5, 6, 7, 8]);
        drop_at(&mut v, &[]);
        assert_eq!(v.len(), 6);
    }

    /// An Orbital Skybender's 256 persistent breezes in one chunk survive, while a farm's
    /// despawnable mobs there are still capped.
    #[test]
    fn persistent_mobs_have_their_own_cap() {
        let breezes = std::iter::repeat_n(((53, 52), true), 256);
        let farm = std::iter::repeat_n(((53, 52), false), 250);
        let out = excess_split(breezes.chain(farm), MOBS_PER_CHUNK, PERSISTENT_MOBS_PER_CHUNK);
        assert_eq!(out.len(), 50, "only the farm mobs past 200 go");
        assert_eq!(out[0], 256 + 200);
        let flood = std::iter::repeat_n(((0, 0), true), PERSISTENT_MOBS_PER_CHUNK + 3);
        assert_eq!(excess_split(flood, MOBS_PER_CHUNK, PERSISTENT_MOBS_PER_CHUNK).len(), 3);
    }

    /// A lowered farm cap (the Leaf SMP value) trims a 100-mob farm but spares the breezes.
    #[test]
    fn a_lower_farm_cap_spares_persistent_mobs() {
        let breezes = std::iter::repeat_n(((0, 0), true), 260);
        let farm = std::iter::repeat_n(((0, 0), false), 100);
        let out = excess_split(breezes.chain(farm), 48, PERSISTENT_MOBS_PER_CHUNK);
        assert_eq!(out.len(), 52);
        assert!(out.iter().all(|&i| i >= 260));
    }

    #[test]
    fn the_caps_are_sane() {
        assert!(PERSISTENT_MOBS_PER_CHUNK >= 260 && PERSISTENT_MOBS_PER_CHUNK > MOBS_PER_CHUNK);
        assert!(MOBS_PER_CHUNK >= 100 && ITEMS_PER_CHUNK >= 100);
        assert!(ITEM_FRAMES_PER_CHUNK >= 64 && ARMOR_STANDS_PER_CHUNK >= 16);
    }
}
