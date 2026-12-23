//! Death policy (Leaf temples, mod API level 13): a server mod can say that a
//! player keeps everything when they die or log out in combat except the stacks
//! carrying one `minecraft:custom_data` key (temple loot). Per player UUID,
//! session only. Plain data, unit tested without a server.
use std::collections::HashMap;
use std::sync::Mutex;

static POLICY: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut HashMap<String, String>) -> R) -> R {
    let mut guard = POLICY.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}

/// Set (`Some(key)`) or clear (`None`) a player's policy.
pub fn set(player: &str, drop_key: Option<String>) {
    with(|m| match drop_key {
        Some(key) => {
            m.insert(player.to_owned(), key);
        }
        None => {
            m.remove(player);
        }
    });
}

/// The custom-data key whose stacks still drop for `player`, when a policy is set.
pub fn get(player: &str) -> Option<String> {
    with(|m| m.get(player).cloned())
}

/// `get` for a guest's UUID as the game holds it (`UUID.toString()` form).
pub fn get_guest(uuid: u128) -> Option<String> {
    let h = format!("{uuid:032x}");
    get(&format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

/// What a combat-logged player was carrying, held for the mod's death hook (the player is gone from
/// the hub by then): item stacks as `ItemStack.CODEC` SNBT and the experience points a death drops.
#[derive(Clone, Debug, Default)]
pub struct Stash {
    pub stacks: Vec<String>,
    pub xp: u32,
}
static STASH: Mutex<Option<HashMap<String, Stash>>> = Mutex::new(None);
fn stash_with<R>(f: impl FnOnce(&mut HashMap<String, Stash>) -> R) -> R {
    let mut guard = STASH.lock().unwrap_or_else(|e| e.into_inner());
    f(guard.get_or_insert_with(HashMap::new))
}
/// Hold a combat-logged player's items for the mod.
pub fn stash_put(player: &str, stash: Stash) {
    stash_with(|m| {
        m.insert(player.to_owned(), stash);
    });
}
/// Whether items are held for `player`.
pub fn stash_has(player: &str) -> bool {
    stash_with(|m| m.contains_key(player))
}
/// The held items, leaving the experience for `stash_take_xp`.
pub fn stash_take_stacks(player: &str) -> Vec<String> {
    stash_with(|m| m.get_mut(player).map(|s| std::mem::take(&mut s.stacks)).unwrap_or_default())
}
/// The held experience points; the entry ends when both parts are taken.
pub fn stash_take_xp(player: &str) -> u32 {
    stash_with(|m| {
        let xp = m.get_mut(player).map(|s| std::mem::take(&mut s.xp)).unwrap_or(0);
        if m.get(player).is_some_and(|s| s.stacks.is_empty() && s.xp == 0) {
            m.remove(player);
        }
        xp
    })
}

/// Split `items` into the ones that drop and the ones that stay: with no key
/// everything drops (the caller does not use the policy), with a key only the
/// stacks `marked` says carry it.
pub fn split<T>(items: Vec<T>, key: Option<&str>, marked: impl Fn(&T, &str) -> bool) -> (Vec<T>, Vec<T>) {
    match key {
        None => (items, Vec::new()),
        Some(key) => items.into_iter().partition(|s| marked(s, key)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policy_is_per_player_and_clearable() {
        set("a", Some("leaf_temple".into()));
        assert_eq!(get("a").as_deref(), Some("leaf_temple"));
        assert_eq!(get("b"), None);
        set("a", None);
        assert_eq!(get("a"), None);
    }

    #[test]
    fn a_stash_is_taken_once_in_two_parts() {
        stash_put("s", Stash { stacks: vec!["{id:\"minecraft:stone\",count:1}".into()], xp: 7 });
        assert!(stash_has("s"));
        assert_eq!(stash_take_stacks("s").len(), 1);
        assert!(stash_take_stacks("s").is_empty());
        assert_eq!(stash_take_xp("s"), 7);
        assert!(!stash_has("s") && stash_take_xp("s") == 0);
    }

    #[test]
    fn guest_uuid_uses_the_dashed_form() {
        set("00000000-0000-0000-0000-00000000002a", Some("k".into()));
        assert_eq!(get_guest(0x2a).as_deref(), Some("k"));
        set("00000000-0000-0000-0000-00000000002a", None);
    }

    #[test]
    fn only_marked_stacks_drop_under_a_policy() {
        let items = vec!["sword:", "shard:leaf_temple", "bow:", "fragment:leaf_temple"];
        let marked = |s: &&str, key: &str| s.ends_with(key);
        let (drop, keep) = split(items.clone(), Some("leaf_temple"), marked);
        assert_eq!(drop, vec!["shard:leaf_temple", "fragment:leaf_temple"]);
        assert_eq!(keep, vec!["sword:", "bow:"]);
        let (drop, keep) = split(items.clone(), None, marked);
        assert_eq!(drop.len(), 4);
        assert!(keep.is_empty());
    }
}
